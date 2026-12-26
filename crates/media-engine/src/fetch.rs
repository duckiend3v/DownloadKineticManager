//! HTTP access for manifests and segments.
//!
//! Every request has connect and read timeouts, honours cancellation, and is
//! retried a bounded number of times for transient failures. `Retry-After`
//! is respected up to a cap. TLS verification uses reqwest's defaults and is
//! never disabled. The only caller headers are a track's [`Auth`]: the site
//! cookie and referrer the browser used. reqwest drops the cookie when a
//! redirect leaves the origin.
use crate::{MANIFEST_LIMIT, MediaError, Result, Segment, check_url};
use reqwest::{StatusCode, header};
use std::{
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;
use url::Url;

const MAX_REDIRECTS: usize = 5;
const MAX_RETRY_AFTER: Duration = Duration::from_secs(60);
const MAX_BACKOFF: Duration = Duration::from_secs(10);
/// A single segment or single-file representation may not exceed this.
const SEGMENT_LIMIT: u64 = 64 * 1024 * 1024 * 1024;

/// Cookie and referrer for one track, as the browser sent them. The cookie
/// is marked sensitive so that it is redacted from any debug output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Auth {
    cookie: Option<header::HeaderValue>,
    referer: Option<header::HeaderValue>,
}
impl Auth {
    pub const COOKIE_LIMIT: usize = 8192;
    pub fn new(cookie: Option<&str>, referer: Option<&str>) -> Result<Self> {
        let cookie = match cookie.filter(|c| !c.is_empty()) {
            Some(c) if c.len() > Self::COOKIE_LIMIT => return Err(MediaError::TooLarge),
            Some(c) => {
                let mut v = header::HeaderValue::from_str(c).map_err(|_| MediaError::Url)?;
                v.set_sensitive(true);
                Some(v)
            }
            None => None,
        };
        let referer = match referer {
            Some(r) => {
                let u = Url::parse(r).map_err(|_| MediaError::Url)?;
                check_url(&u)?;
                if r.len() > 2048 {
                    return Err(MediaError::Url);
                }
                Some(header::HeaderValue::from_str(u.as_str()).map_err(|_| MediaError::Url)?)
            }
            None => None,
        };
        Ok(Self { cookie, referer })
    }
}

#[derive(Clone)]
pub struct Fetcher {
    client: reqwest::Client,
    retries: u32,
    backoff: Duration,
}

pub struct Text {
    pub url: Url,
    pub content_type: Option<String>,
    pub body: String,
}

enum Attempt<T> {
    Done(T),
    Retry(MediaError, Option<Duration>),
    Fail(MediaError),
}

fn retryable(status: StatusCode) -> bool {
    matches!(status.as_u16(), 408 | 425 | 429 | 500 | 502 | 503 | 504)
}
fn retry_after(h: &header::HeaderMap) -> Option<Duration> {
    let v = h.get(header::RETRY_AFTER)?.to_str().ok()?.trim();
    let d = match v.parse::<u64>() {
        Ok(s) => Duration::from_secs(s),
        Err(_) => httpdate::parse_http_date(v)
            .ok()?
            .duration_since(std::time::SystemTime::now())
            .unwrap_or_default(),
    };
    Some(d.min(MAX_RETRY_AFTER))
}
fn network(e: reqwest::Error) -> MediaError {
    let kind = if e.is_timeout() {
        "timeout"
    } else if e.is_connect() {
        "connect"
    } else if e.is_redirect() {
        "redirect"
    } else {
        "transfer"
    };
    MediaError::Network(kind.into())
}

impl Fetcher {
    pub fn new(retries: u32) -> Result<Self> {
        let policy = reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= MAX_REDIRECTS {
                return attempt.error("too many redirects");
            }
            let downgrade = attempt
                .previous()
                .last()
                .is_some_and(|p| p.scheme() == "https")
                && attempt.url().scheme() != "https";
            if downgrade || check_url(attempt.url()).is_err() {
                return attempt.error("unsafe redirect");
            }
            attempt.follow()
        });
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(30))
            .redirect(policy)
            .user_agent(concat!("DKM/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(network)?;
        Ok(Self {
            client,
            retries: retries.min(20),
            backoff: Duration::from_millis(500),
        })
    }
    /// Shorter waits for tests.
    pub fn with_backoff(mut self, d: Duration) -> Self {
        self.backoff = d;
        self
    }

    async fn retry<T, F, Fut>(&self, cancel: &CancellationToken, mut op: F) -> Result<T>
    where
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = Attempt<T>>,
    {
        let mut attempt = 0u32;
        loop {
            let outcome = tokio::select! {
                _ = cancel.cancelled() => return Err(MediaError::Cancelled),
                o = op() => o,
            };
            match outcome {
                Attempt::Done(v) => return Ok(v),
                Attempt::Fail(e) => return Err(e),
                Attempt::Retry(e, _) if attempt >= self.retries => return Err(e),
                Attempt::Retry(_, wait) => {
                    let backoff = self
                        .backoff
                        .saturating_mul(1 << attempt.min(16))
                        .min(MAX_BACKOFF);
                    attempt += 1;
                    tokio::select! {
                        _ = cancel.cancelled() => return Err(MediaError::Cancelled),
                        _ = tokio::time::sleep(wait.unwrap_or(backoff)) => {}
                    }
                }
            }
        }
    }

    fn request(
        &self,
        url: &Url,
        range: Option<&crate::ByteRange>,
        auth: Option<&Auth>,
    ) -> reqwest::RequestBuilder {
        let mut r = self
            .client
            .get(url.clone())
            .header(header::ACCEPT_ENCODING, "identity");
        if let Some(a) = auth {
            if let Some(c) = &a.cookie {
                r = r.header(header::COOKIE, c.clone());
            }
            if let Some(v) = &a.referer {
                r = r.header(header::REFERER, v.clone());
            }
        }
        if let Some(b) = range {
            r = r.header(
                header::RANGE,
                format!("bytes={}-{}", b.start, b.start + b.len - 1),
            );
        }
        r
    }

    /// Fetch a manifest as text, bounded by [`MANIFEST_LIMIT`].
    pub async fn text(&self, url: &Url, cancel: &CancellationToken) -> Result<Text> {
        check_url(url)?;
        self.retry(cancel, || async {
            let mut res = match self.request(url, None, None).send().await {
                Ok(r) => r,
                Err(e) => return Attempt::Retry(network(e), None),
            };
            let status = res.status();
            if !status.is_success() {
                let e = MediaError::Status(status.as_u16());
                return if retryable(status) {
                    Attempt::Retry(e, retry_after(res.headers()))
                } else {
                    Attempt::Fail(e)
                };
            }
            if res
                .content_length()
                .is_some_and(|n| n > MANIFEST_LIMIT as u64)
            {
                return Attempt::Fail(MediaError::TooLarge);
            }
            if res
                .headers()
                .get(header::CONTENT_ENCODING)
                .is_some_and(|v| v != "identity")
            {
                return Attempt::Fail(MediaError::Mismatch("encoded manifest"));
            }
            let content_type = res
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .map(String::from);
            let final_url = res.url().clone();
            let mut body = vec![];
            loop {
                match res.chunk().await {
                    Ok(Some(c)) => {
                        if body.len() + c.len() > MANIFEST_LIMIT {
                            return Attempt::Fail(MediaError::TooLarge);
                        }
                        body.extend_from_slice(&c);
                    }
                    Ok(None) => break,
                    Err(e) => return Attempt::Retry(network(e), None),
                }
            }
            match String::from_utf8(body) {
                Ok(body) => Attempt::Done(Text {
                    url: final_url,
                    content_type,
                    body,
                }),
                Err(_) => Attempt::Fail(MediaError::Manifest("not UTF-8".into())),
            }
        })
        .await
    }

    /// Read at most `limit` bytes from the start of a file, to identify it.
    pub async fn head(
        &self,
        url: &Url,
        auth: Option<&Auth>,
        limit: u64,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>> {
        check_url(url)?;
        let range = crate::ByteRange {
            start: 0,
            len: limit.max(1),
        };
        self.retry(cancel, || async {
            let mut res = match self.request(url, Some(&range), auth).send().await {
                Ok(r) => r,
                Err(e) => return Attempt::Retry(network(e), None),
            };
            let status = res.status();
            if !status.is_success() {
                let e = MediaError::Status(status.as_u16());
                return if retryable(status) {
                    Attempt::Retry(e, retry_after(res.headers()))
                } else {
                    Attempt::Fail(e)
                };
            }
            let mut body = vec![];
            // A server may ignore Range and send the whole file: stop early.
            while (body.len() as u64) < limit {
                match res.chunk().await {
                    Ok(Some(c)) => body.extend_from_slice(&c),
                    Ok(None) => break,
                    Err(e) => return Attempt::Retry(network(e), None),
                }
            }
            body.truncate(limit as usize);
            Attempt::Done(body)
        })
        .await
    }

    /// Download one segment into `dest`. Data goes to `dest.part` and is
    /// renamed only after the length and range checks pass and the file
    /// is synced. `live` tracks in-flight bytes and is restored on failure.
    pub async fn segment(
        &self,
        seg: &Segment,
        auth: Option<&Auth>,
        dest: &Path,
        live: &AtomicU64,
        cancel: &CancellationToken,
    ) -> Result<u64> {
        let url = Url::parse(&seg.url).map_err(|_| MediaError::Url)?;
        check_url(&url)?;
        let part = dest.with_extension("part");
        let n = self
            .retry(cancel, || async {
                let mut counted = 0u64;
                let r = self
                    .attempt_segment(&url, seg, auth, &part, live, &mut counted)
                    .await;
                if !matches!(r, Attempt::Done(_)) {
                    live.fetch_sub(counted, Ordering::Relaxed);
                }
                r
            })
            .await;
        let n = match n {
            Ok(n) => n,
            Err(e) => {
                let _ = tokio::fs::remove_file(&part).await;
                return Err(e);
            }
        };
        tokio::fs::rename(&part, dest).await.map_err(crate::io)?;
        Ok(n)
    }

    async fn attempt_segment(
        &self,
        url: &Url,
        seg: &Segment,
        auth: Option<&Auth>,
        part: &Path,
        live: &AtomicU64,
        counted: &mut u64,
    ) -> Attempt<u64> {
        let mut res = match self.request(url, seg.range.as_ref(), auth).send().await {
            Ok(r) => r,
            Err(e) => return Attempt::Retry(network(e), None),
        };
        let status = res.status();
        if !status.is_success() {
            let e = MediaError::Status(status.as_u16());
            return if retryable(status) {
                Attempt::Retry(e, retry_after(res.headers()))
            } else {
                Attempt::Fail(e)
            };
        }
        let h = res.headers();
        if h.get(header::CONTENT_ENCODING)
            .is_some_and(|v| v != "identity")
        {
            return Attempt::Fail(MediaError::Mismatch("encoded segment"));
        }
        let expected = match &seg.range {
            Some(r) => {
                let want = format!("bytes {}-{}/", r.start, r.start + r.len - 1);
                let ok = status == StatusCode::PARTIAL_CONTENT
                    && h.get(header::CONTENT_RANGE)
                        .and_then(|v| v.to_str().ok())
                        .is_some_and(|v| v.starts_with(&want));
                if !ok {
                    return Attempt::Fail(MediaError::Mismatch("byte range not honoured"));
                }
                Some(r.len)
            }
            None if status == StatusCode::OK => res.content_length(),
            None => return Attempt::Fail(MediaError::Mismatch("unexpected partial response")),
        };
        if expected.is_some_and(|n| n > SEGMENT_LIMIT) {
            return Attempt::Fail(MediaError::TooLarge);
        }
        let mut file = match tokio::fs::File::create(part).await {
            Ok(f) => f,
            Err(e) => return Attempt::Fail(crate::io(e)),
        };
        loop {
            match res.chunk().await {
                Ok(Some(c)) => {
                    *counted += c.len() as u64;
                    if *counted > expected.unwrap_or(SEGMENT_LIMIT) {
                        return Attempt::Fail(MediaError::Mismatch("segment longer than declared"));
                    }
                    if let Err(e) = file.write_all(&c).await {
                        return Attempt::Fail(crate::io(e));
                    }
                    live.fetch_add(c.len() as u64, Ordering::Relaxed);
                }
                Ok(None) => break,
                Err(e) => return Attempt::Retry(network(e), None),
            }
        }
        if expected.is_some_and(|n| n != *counted) {
            return Attempt::Retry(MediaError::Mismatch("truncated segment"), None);
        }
        if let Err(e) = file.sync_all().await {
            return Attempt::Fail(crate::io(e));
        }
        Attempt::Done(*counted)
    }
}
