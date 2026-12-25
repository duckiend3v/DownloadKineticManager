use super::{Body, Error, Metadata, Transport};
use reqwest::{Response, StatusCode, header::*};
use shared_types::DownloadSegment;
use tokio_util::sync::CancellationToken;
use url::Url;

/// Only a successful one-byte probe can create this binding.
#[derive(Clone)]
pub struct Verified {
    url: Url,
    etag: String,
    modified: Option<String>,
    length: u64,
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

fn identity(response: &Response) -> bool {
    response
        .headers()
        .get(CONTENT_ENCODING)
        .is_none_or(|v| v.as_bytes().eq_ignore_ascii_case(b"identity"))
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
    pub(super) fn from_probe(meta: &Metadata, response: &Response) -> Option<Self> {
        let length = meta.length?;
        let tag = meta.etag.as_ref()?;
        let inner = tag.strip_prefix('"')?.strip_suffix('"')?;
        if length < 2
            || !identity(response)
            || !inner
                .bytes()
                .all(|b| b == 0x21 || (0x23..=0x7e).contains(&b))
        {
            return None;
        }
        Some(Self {
            url: meta.final_url.clone(),
            etag: tag.clone(),
            modified: meta.last_modified.clone(),
            length,
        })
    }
    pub fn url(&self) -> &Url {
        &self.url
    }
    pub fn length(&self) -> u64 {
        self.length
    }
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
        let mut request = self
            .client
            .get(pin.url.clone())
            .header(ACCEPT_ENCODING, "identity")
            .header(IF_MATCH, &pin.etag);
        if let Some(s) = segment {
            if s.end() > pin.length {
                return Err(Error::InvalidSegment);
            }
            request = request
                .header(RANGE, format!("bytes={}-{}", s.start(), s.end() - 1))
                .header(IF_RANGE, &pin.etag);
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
        if !identity(&response)
            || meta.etag.as_ref().is_some_and(|v| v != &pin.etag)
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
            if meta.etag.as_ref() != Some(&pin.etag) {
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
