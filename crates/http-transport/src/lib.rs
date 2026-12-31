//! Cancellable HTTP exchanges with validated byte ranges. No file system access.
mod filename;
mod manager;
mod metrics;
pub use manager::ConnectionManager;
use manager::Exchange;
pub use metrics::{Metrics, NetworkMonitor};
pub mod diagnose;
mod profile;
mod ranges;
pub use bytes::Bytes;
pub use filename::{safe_component, suggested_name};
pub use profile::{
    MAX_HEADERS, Profile, ProfileError, Proxy, ProxyMode, RetryPolicy, check_header, is_sensitive,
};
pub use ranges::Verified;
use reqwest::{Client, Method, Response, StatusCode, header::*, redirect::Policy};
use shared_types::{DownloadError as Error, NetworkConfig};
use tokio_util::sync::CancellationToken;
use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeSupport {
    Unknown,
    Advertised,
    Confirmed,
    Unsupported,
}
impl Source {
    /// Report evidence on GET itself, before any missing fields were filled from HEAD.
    pub fn has_get_validators(&self) -> bool {
        match self {
            Self::Ranges(_) => true,
            Self::Full(body) => body.response.as_ref().is_some_and(|r| {
                r.headers().get_all(ETAG).iter().count() == 1
                    && r.headers().get_all(CONTENT_LENGTH).iter().count() == 1
            }),
        }
    }
}

/// The content coding a server applied to the file itself. Gzip is the only
/// one DKM decodes (after the download, ADR-031); any other is refused, as
/// saving its bytes would silently produce a different file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Coding {
    #[default]
    Identity,
    Gzip,
}
impl Coding {
    fn read(response: &Response) -> Result<Self, Error> {
        let Some(v) = response.headers().get(CONTENT_ENCODING) else {
            return Ok(Self::Identity);
        };
        let v = v.to_str().unwrap_or("").trim();
        if v.eq_ignore_ascii_case("identity") || v.is_empty() {
            Ok(Self::Identity)
        } else if v.eq_ignore_ascii_case("gzip") || v.eq_ignore_ascii_case("x-gzip") {
            Ok(Self::Gzip)
        } else {
            Err(Error::InvalidResponse("unsupported content coding"))
        }
    }
}

#[derive(Clone)]
pub struct Metadata {
    pub final_url: Url,
    pub length: Option<u64>,
    pub content_type: Option<String>,
    pub disposition: Option<String>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    /// The response's Date, used only to judge whether Last-Modified is a
    /// strong validator (RFC 9110 section 8.8.2.2).
    pub date: Option<String>,
    pub ranges: RangeSupport,
    /// Coding of the bytes on the wire; lengths and ranges count those bytes.
    pub coding: Coding,
}
impl Metadata {
    pub fn filename(&self) -> Option<String> {
        suggested_name(&self.final_url, self.disposition.as_deref())
    }
    fn read(response: &Response) -> Result<Self, Error> {
        let headers = response.headers();
        ranges::validate_headers(response)?;
        if response.status() == StatusCode::OK && headers.contains_key(CONTENT_RANGE) {
            return Err(Error::InvalidResponse("unexpected Content-Range on 200"));
        }
        let text = |key: HeaderName| {
            headers
                .get(key)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned)
        };
        let length = headers
            .get(CONTENT_LENGTH)
            .map(|v| {
                v.to_str()
                    .ok()
                    .and_then(decimal)
                    .ok_or(Error::InvalidResponse("bad Content-Length"))
            })
            .transpose()?;
        if headers.contains_key(TRANSFER_ENCODING)
            && (length.is_some()
                || headers.get_all(TRANSFER_ENCODING).iter().count() != 1
                || !headers[TRANSFER_ENCODING]
                    .as_bytes()
                    .eq_ignore_ascii_case(b"chunked"))
        {
            return Err(Error::InvalidResponse("ambiguous framing"));
        }
        let ranges = match text(ACCEPT_RANGES)
            .map(|s| s.to_ascii_lowercase())
            .as_deref()
        {
            Some("bytes") => RangeSupport::Advertised,
            Some("none") => RangeSupport::Unsupported,
            _ => RangeSupport::Unknown,
        };
        Ok(Self {
            final_url: response.url().clone(),
            length,
            content_type: text(CONTENT_TYPE),
            disposition: text(CONTENT_DISPOSITION),
            etag: text(ETAG),
            last_modified: text(LAST_MODIFIED),
            date: text(DATE),
            ranges,
            coding: Coding::read(response)?,
        })
    }
    fn merge(&mut self, old: Self) -> Result<(), Error> {
        // A HEAD redirect chain may resolve to a different resource from GET.
        // Do not inherit its filename, validators or size.
        if self.final_url != old.final_url {
            return Ok(());
        }
        if matches!((self.length,old.length),(Some(a),Some(b)) if a!=b)
            || matches!((&self.etag,&old.etag),(Some(a),Some(b)) if a!=b)
        {
            return Err(Error::InvalidResponse("representation changed after probe"));
        }
        self.length = self.length.or(old.length);
        self.content_type = self.content_type.take().or(old.content_type);
        self.disposition = self.disposition.take().or(old.disposition);
        self.etag = self.etag.take().or(old.etag);
        self.last_modified = self.last_modified.take().or(old.last_modified);
        if self.ranges == RangeSupport::Unknown || old.ranges == RangeSupport::Confirmed {
            self.ranges = old.ranges;
        }
        Ok(())
    }
}

fn classify(err: reqwest::Error) -> Error {
    use std::error::Error as _;
    let mut cause = err.source();
    while let Some(source) = cause {
        if err.is_connect()
            && !err.is_timeout()
            && let Some(io) = source.downcast_ref::<std::io::Error>()
            && matches!(
                io.kind(),
                std::io::ErrorKind::ConnectionRefused
                    | std::io::ErrorKind::ConnectionReset
                    | std::io::ErrorKind::NetworkUnreachable
                    | std::io::ErrorKind::ConnectionAborted
            )
        {
            return Error::Network("transient connect");
        }
        if let Some(e) = source.downcast_ref::<hyper::Error>() {
            if e.is_incomplete_message() {
                return Error::Interrupted;
            }
            if e.is_parse() {
                return Error::InvalidResponse("malformed HTTP message");
            }
        }
        cause = source.source();
    }
    let stage = if err.is_connect() {
        "connect/TLS"
    } else if err.is_body() || err.is_decode() {
        "body"
    } else {
        "request"
    };
    if err.is_timeout() {
        Error::Timeout(stage)
    } else if err.is_decode() {
        Error::Interrupted
    } else {
        Error::Network(stage)
    }
}

#[derive(Clone)]
pub struct Transport {
    client: Client,
    /// Extra request headers from the task's profile.
    headers: std::sync::Arc<[(HeaderName, HeaderValue)]>,
    retry: RetryPolicy,
    manager: ConnectionManager,
    monitor: NetworkMonitor,
    redirects: u8,
}

pub struct Body {
    response: Option<Exchange>,
    cancel: CancellationToken,
}
pub enum Source {
    Full(Body),
    Ranges(Verified),
}
impl Body {
    pub(crate) fn new(response: Exchange, cancel: CancellationToken) -> Self {
        Self {
            response: Some(response),
            cancel,
        }
    }
    pub async fn next_chunk(&mut self) -> Result<Option<Bytes>, Error> {
        let Some(exchange) = self.response.as_mut() else {
            return Ok(None);
        };
        let result = tokio::select! {biased;
            _=self.cancel.cancelled()=>Err(Error::Cancelled),
            result=exchange.chunk()=>match result{
                Ok(Some(bytes))=>{exchange.guard.data(bytes.len());return Ok(Some(bytes))}
                Ok(None)=>Ok(None),
                Err(e)=>{exchange.guard.failed();Err(classify(e))}
            }
        };
        // Release request capacity at EOF even if a caller retains the empty Body.
        self.response = None;
        result
    }
}

pub fn check_url(url: &Url) -> Result<(), Error> {
    if !matches!(url.scheme(), "http" | "https")
        || !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(Error::InvalidSource);
    }
    Ok(())
}

fn decimal(text: &str) -> Option<u64> {
    if !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

fn range_total(response: &Response) -> Result<Option<u64>, Error> {
    let total = response
        .headers()
        .get(CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split_once(' '))
        .filter(|(unit, _)| unit.eq_ignore_ascii_case("bytes"))
        .and_then(|(_, v)| v.strip_prefix("0-0/"));
    if total == Some("*") {
        return Ok(None);
    }
    total
        .and_then(decimal)
        .filter(|&n| n > 0)
        .map(Some)
        .ok_or(Error::InvalidResponse(
            "expected Content-Range bytes 0-0/size",
        ))
}

impl Transport {
    /// An optional private CA extends the verifier's roots for this client only.
    pub fn new(
        network: NetworkConfig,
        redirects: u8,
        additional_ca: Option<&[u8]>,
    ) -> Result<Self, Error> {
        ConnectionManager::default().transport(
            network,
            redirects,
            additional_ca,
            NetworkMonitor::new(network, network.per_origin().get(), 0),
        )
    }
    fn build(
        network: NetworkConfig,
        additional_ca: Option<&[u8]>,
        profile: &Profile,
    ) -> Result<Client, Error> {
        let mut builder = Client::builder()
            .pool_idle_timeout(network.pool_idle())
            .tcp_keepalive(network.keepalive())
            .redirect(Policy::none())
            .referer(false)
            .retry(reqwest::retry::never())
            .connect_timeout(network.connect_timeout())
            .read_timeout(network.idle_timeout())
            .pool_max_idle_per_host(if network.pool_idle().is_zero() {
                0
            } else {
                network.per_origin().get().into()
            })
            .no_gzip()
            .no_deflate()
            .no_brotli()
            .no_zstd();
        builder = match &profile.proxy {
            ProxyMode::System => builder,
            ProxyMode::Direct => builder.no_proxy(),
            ProxyMode::Manual(p) => builder.proxy(
                p.reqwest()
                    .map_err(|_| Error::Network("proxy configuration"))?,
            ),
        };
        if let Some(ua) = profile.user_agent() {
            builder = builder.user_agent(ua.clone());
        }
        if let Some(pem) = additional_ca {
            builder = builder.add_root_certificate(
                reqwest::Certificate::from_pem(pem)
                    .map_err(|_| Error::Network("CA configuration"))?,
            );
        }
        builder.build().map_err(classify)
    }

    async fn send(
        &self,
        method: Method,
        mut url: Url,
        range: bool,
        token: &CancellationToken,
    ) -> Result<Exchange, Error> {
        let origin = url.origin();
        for hop in 0..=self.redirects {
            check_url(&url)?;
            let mut request = self
                .client
                .request(method.clone(), url.clone())
                .header(ACCEPT_ENCODING, "identity");
            // Credentials never follow a redirect to another origin.
            let same = url.origin() == origin;
            for (name, value) in self.headers.iter() {
                if same || !is_sensitive(name) {
                    request = request.header(name, value.clone());
                }
            }
            if range {
                request = request.header(RANGE, "bytes=0-0")
            }
            let worker = (method == Method::GET && !range).then_some(0);
            let mut response = self.exchange(request, &url, worker, token).await?;
            if range && response.status() == StatusCode::OK {
                response.guard.promote();
            }
            if !matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
                return Ok(response);
            }
            if hop == self.redirects {
                return Err(Error::RedirectLimit);
            }
            let next = response
                .headers()
                .get(LOCATION)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| url.join(v).ok())
                .ok_or(Error::InvalidResponse("invalid redirect Location"))?;
            if url.scheme() == "https" && next.scheme() != "https" {
                return Err(Error::InvalidResponse("HTTPS downgrade"));
            }
            manager::redirect_wait(response, token).await?;
            url = next;
        }
        Err(Error::RedirectLimit)
    }

    /// Return the full GET without reading the payload into memory.
    pub async fn open(
        &self,
        url: &Url,
        token: &CancellationToken,
    ) -> Result<(Metadata, Body), Error> {
        match self.prepare(url, token, false, None).await? {
            (meta, Source::Full(body)) => Ok((meta, body)),
            _ => Err(Error::InvalidResponse("unexpected segmented plan")),
        }
    }

    pub async fn prepare(
        &self,
        url: &Url,
        token: &CancellationToken,
        parallel: bool,
        loose: Option<u64>,
    ) -> Result<(Metadata, Source), Error> {
        let head = self.send(Method::HEAD, url.clone(), false, token).await?;
        let mut hint = match head.status().as_u16() {
            200 => Some(Metadata::read(&head)?),
            405 | 501 => None,
            status => return Err(Error::Http(status)),
        };
        drop(head);
        let needs_range = hint.as_ref().is_none_or(|m| {
            (parallel && m.ranges != RangeSupport::Unsupported && m.length != Some(0))
                || m.ranges == RangeSupport::Unknown
                || (m.length.is_none() && m.ranges != RangeSupport::Unsupported)
        });
        let mut response = self
            .send(Method::GET, url.clone(), needs_range, token)
            .await?;
        let ignored = needs_range && response.status() == StatusCode::OK;
        if needs_range && response.status() == StatusCode::PARTIAL_CONTENT {
            let mut meta = Metadata::read(&response)?;
            if meta.length.is_some_and(|n| n != 1) {
                return Err(Error::InvalidResponse("wrong probe length"));
            }
            meta.length = range_total(&response)?;
            // Require the evidence on GET itself. HEAD alone cannot authorize a split.
            let verified = Verified::from_probe(&meta, loose);
            meta.ranges = RangeSupport::Confirmed;
            if let Some(old) = hint.take() {
                meta.merge(old)?
            }
            let mut probe = Body::new(response, token.clone());
            let mut size = 0;
            while let Some(bytes) = probe.next_chunk().await? {
                size += bytes.len();
                if size > 1 {
                    return Err(Error::InvalidResponse("oversized probe"));
                }
            }
            if size != 1 {
                return Err(Error::InvalidResponse("empty probe"));
            }
            if parallel && let Some(pin) = verified {
                return Ok((meta, Source::Ranges(pin)));
            }
            drop(probe);
            hint = Some(meta);
            response = self.send(Method::GET, url.clone(), false, token).await?;
        } else if needs_range && response.status() == StatusCode::RANGE_NOT_SATISFIABLE {
            let total = ranges::unsatisfied(&response)?;
            if hint
                .as_ref()
                .and_then(|m| m.length)
                .is_some_and(|n| n != total)
            {
                return Err(Error::RepresentationChanged);
            }
            drop(response);
            response = self.send(Method::GET, url.clone(), false, token).await?;
            if response.status() == StatusCode::OK {
                let mut empty = Metadata::read(&response)?;
                if empty.length.is_some_and(|size| size != total) {
                    return Err(Error::RepresentationChanged);
                }
                empty.length = Some(total);
                empty.ranges = RangeSupport::Unsupported;
                if let Some(old) = hint.take() {
                    empty.merge(old)?
                }
                hint = Some(empty);
            }
        }
        if response.status() != StatusCode::OK {
            return Err(if response.status().is_success() {
                Error::InvalidResponse("expected full HTTP 200")
            } else {
                Error::Http(response.status().as_u16())
            });
        }
        let mut meta = Metadata::read(&response)?;
        if let Some(old) = hint {
            meta.merge(old)?
        }
        if ignored {
            // The origin ignored Range. Reuse this response as the full transfer.
            meta.ranges = RangeSupport::Unsupported
        }
        Ok((meta, Source::Full(Body::new(response, token.clone()))))
    }

    /// A fresh full GET to start a stalled single-stream transfer over.
    /// Without validators nothing can prove two responses are the same
    /// file, so it never resumes; it only restarts, and only when the
    /// length and coding match what was promised.
    pub async fn refetch(
        &self,
        url: &Url,
        expected: &Metadata,
        token: &CancellationToken,
    ) -> Result<Body, Error> {
        let response = self.send(Method::GET, url.clone(), false, token).await?;
        if response.status() != StatusCode::OK {
            return Err(Error::Http(response.status().as_u16()));
        }
        let meta = Metadata::read(&response)?;
        if expected.length.is_none()
            || meta.length != expected.length
            || meta.coding != expected.coding
        {
            return Err(Error::RepresentationChanged);
        }
        Ok(Body::new(response, token.clone()))
    }
}
