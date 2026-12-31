use super::{Body, Error, Metadata, Transport};
use reqwest::{Response, StatusCode, header::*};
use shared_types::DownloadSegment;
use tokio_util::sync::CancellationToken;
use url::Url;

/// What ties every range to the probed representation.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Validator {
    /// A strong entity tag (If-Match / If-Range).
    Tag(String),
    /// A Last-Modified date that RFC 9110 lets us treat as strong: at
    /// least 60 seconds before the response's Date (If-Unmodified-Since /
    /// If-Range).
    Modified(String),
    /// Nothing but the length: allowed only when the user enables it for
    /// files of at least the given size (ADR-034). Every part must still
    /// report the probed total in Content-Range.
    Length,
}

/// Only a successful one-byte probe can create this binding.
#[derive(Clone)]
pub struct Verified {
    url: Url,
    validator: Validator,
    /// The probe's own ETag (possibly weak) and Last-Modified: with only a
    /// length to go on, every part must repeat them unchanged.
    weak: Option<String>,
    modified: Option<String>,
    length: u64,
    coding: super::Coding,
}

pub(super) fn validate_headers(response: &Response) -> Result<(), Error> {
    let headers = response.headers();
    for name in [
        CONTENT_RANGE,
        ETAG,
        LAST_MODIFIED,
        CONTENT_ENCODING,
        CONTENT_DISPOSITION,
        CONTENT_TYPE,
    ] {
        if headers.get_all(name).iter().count() > 1 {
            return Err(Error::InvalidResponse("duplicate range metadata"));
        }
    }
    if headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(';')
                .next()
                .unwrap_or("")
                .trim()
                .eq_ignore_ascii_case("multipart/byteranges")
        })
    {
        return Err(Error::InvalidResponse("unexpected multipart range"));
    }
    Ok(())
}

pub(super) fn unsatisfied(response: &Response) -> Result<u64, Error> {
    validate_headers(response)?;
    response
        .headers()
        .get(CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split_once(" */"))
        .filter(|(unit, _)| unit.eq_ignore_ascii_case("bytes"))
        .and_then(|(_, n)| super::decimal(n))
        .ok_or(Error::InvalidResponse("invalid 416 Content-Range"))
}

impl Verified {
    pub(super) fn from_probe(meta: &Metadata, loose: Option<u64>) -> Option<Self> {
        let length = meta.length?;
        if length < 2 {
            return None;
        }
        let strong_tag = meta.etag.as_ref().filter(|tag| {
            tag.strip_prefix('"')
                .and_then(|t| t.strip_suffix('"'))
                .is_some_and(|inner| {
                    inner
                        .bytes()
                        .all(|b| b == 0x21 || (0x23..=0x7e).contains(&b))
                })
        });
        let validator = if let Some(tag) = strong_tag {
            Validator::Tag(tag.clone())
        } else if let Some(date) = meta.etag.is_none().then(|| strong_date(meta)).flatten() {
            Validator::Modified(date)
        } else if loose.is_some_and(|min| length >= min) {
            Validator::Length
        } else {
            return None;
        };
        Some(Self {
            url: meta.final_url.clone(),
            validator,
            weak: meta.etag.clone(),
            modified: meta.last_modified.clone(),
            length,
            coding: meta.coding,
        })
    }
    pub fn url(&self) -> &Url {
        &self.url
    }
    pub fn length(&self) -> u64 {
        self.length
    }
}

/// Last-Modified as a strong validator: both dates parse and the file was
/// last changed at least 60 seconds before the server answered, so two
/// changes within one second cannot share a date (RFC 9110 8.8.2.2).
fn strong_date(meta: &Metadata) -> Option<String> {
    let text = meta.last_modified.as_ref()?;
    let modified = httpdate::parse_http_date(text).ok()?;
    let date = httpdate::parse_http_date(meta.date.as_deref()?).ok()?;
    let age = date.duration_since(modified).ok()?;
    (age >= std::time::Duration::from_secs(60)).then(|| text.clone())
}

impl Transport {
    /// Send directly to the probed final URL. Never forward the validator to a redirect.
    pub async fn pinned(
        &self,
        pin: &Verified,
        segment: Option<DownloadSegment>,
        token: &CancellationToken,
    ) -> Result<Body, Error> {
        self.pinned_worker(pin, segment, token, 0).await
    }
    pub async fn pinned_worker(
        &self,
        pin: &Verified,
        segment: Option<DownloadSegment>,
        token: &CancellationToken,
        worker: usize,
    ) -> Result<Body, Error> {
        if worker >= usize::from(shared_types::DownloadConfig::MAX_WORKERS) {
            return Err(Error::InvalidWorkers);
        }
        let guard = match &pin.validator {
            Validator::Tag(t) => Some((IF_MATCH, t)),
            Validator::Modified(d) => Some((IF_UNMODIFIED_SINCE, d)),
            Validator::Length => None,
        };
        let mut request = self
            .client
            .get(pin.url.clone())
            .header(ACCEPT_ENCODING, "identity");
        if let Some((name, value)) = &guard {
            request = request.header(name, *value);
        }
        if let Some(s) = segment {
            if s.end() > pin.length {
                return Err(Error::InvalidSegment);
            }
            request = request.header(RANGE, format!("bytes={}-{}", s.start(), s.end() - 1));
            if let Some((_, value)) = &guard {
                request = request.header(IF_RANGE, *value);
            }
        }
        let response = self
            .exchange(request, &pin.url, Some(worker), token)
            .await?;
        let status = response.status();
        match status {
            StatusCode::PRECONDITION_FAILED => return Err(Error::RepresentationChanged),
            StatusCode::RANGE_NOT_SATISFIABLE => {
                if unsatisfied(&response)? != pin.length {
                    return Err(Error::RepresentationChanged);
                }
                return Err(Error::Http(416));
            }
            StatusCode::OK | StatusCode::PARTIAL_CONTENT => {}
            _ => return Err(Error::Http(status.as_u16())),
        }
        let meta = Metadata::read(&response)?;
        // Ranges count coded bytes, so every part must share the probe's coding.
        let tag = match &pin.validator {
            Validator::Tag(t) => Some(t),
            _ => None,
        };
        if meta.coding != pin.coding
            || tag.is_some_and(|t| meta.etag.as_ref().is_some_and(|v| v != t))
            || matches!((&pin.modified,&meta.last_modified),(Some(a),Some(b)) if a!=b)
        {
            return Err(Error::RepresentationChanged);
        }
        if status == StatusCode::OK {
            if meta.length.is_some_and(|n| n != pin.length) {
                return Err(Error::InvalidResponse("unexpected full response framing"));
            }
            if segment.is_some() {
                return Err(Error::RangeIgnored);
            }
        } else {
            let s = segment.ok_or(Error::InvalidResponse("partial response on full restart"))?;
            // Every part must carry the probe's validator itself.
            let same = match &pin.validator {
                Validator::Tag(t) => meta.etag.as_ref() == Some(t),
                Validator::Modified(d) => meta.last_modified.as_ref() == Some(d),
                // Whatever the probe sent must come back unchanged; the
                // total length is checked below.
                Validator::Length => meta.etag == pin.weak && meta.last_modified == pin.modified,
            };
            if !same {
                return Err(Error::RepresentationChanged);
            }
            let expected = format!("bytes {}-{}/{}", s.start(), s.end() - 1, pin.length);
            if !response
                .headers()
                .get(CONTENT_RANGE)
                .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(expected.as_bytes()))
                || meta.length.is_some_and(|n| n != s.length().get())
            {
                return Err(Error::InvalidResponse("range interval or size mismatch"));
            }
        }
        Ok(Body::new(response, token.clone()))
    }
}
