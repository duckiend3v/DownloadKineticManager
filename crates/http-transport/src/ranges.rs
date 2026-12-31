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
}

/// Only a successful one-byte probe can create this binding.
#[derive(Clone)]
pub struct Verified {
    url: Url,
    validator: Validator,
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
    pub(super) fn from_probe(meta: &Metadata) -> Option<Self> {
        let length = meta.length?;
        if length < 2 {
            return None;
        }
        let validator = match &meta.etag {
            Some(tag) => {
                let inner = tag.strip_prefix('"')?.strip_suffix('"')?;
                if !inner
                    .bytes()
                    .all(|b| b == 0x21 || (0x23..=0x7e).contains(&b))
                {
                    return None;
                }
                Validator::Tag(tag.clone())
            }
            None => Validator::Modified(strong_date(meta)?),
        };
        Some(Self {
            url: meta.final_url.clone(),
            validator,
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
        let (guard, value) = match &pin.validator {
            Validator::Tag(t) => (IF_MATCH, t),
            Validator::Modified(d) => (IF_UNMODIFIED_SINCE, d),
        };
        let mut request = self
            .client
            .get(pin.url.clone())
            .header(ACCEPT_ENCODING, "identity")
            .header(guard, value);
        if let Some(s) = segment {
            if s.end() > pin.length {
                return Err(Error::InvalidSegment);
            }
            request = request
                .header(RANGE, format!("bytes={}-{}", s.start(), s.end() - 1))
                .header(IF_RANGE, value);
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
            Validator::Modified(_) => None,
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
