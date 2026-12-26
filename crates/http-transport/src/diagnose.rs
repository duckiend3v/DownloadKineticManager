//! Network diagnostics and proxy tests without downloading the payload.
//!
//! Each stage is timed and reported separately so the user can tell a DNS
//! problem from a refused proxy, a failed TLS handshake or an HTTP error.
//! TLS is verified exactly as for downloads.
use crate::{Profile, ProxyMode, check_url, is_sensitive};
use reqwest::{Client, Method, StatusCode, header};
use serde::Serialize;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;
use url::Url;

/// The stage that failed, stable for UI translation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Failure {
    InvalidUrl,
    Dns,
    Connect,
    ProxyAuth,
    Proxy,
    Tls,
    Timeout,
    Http,
    Cancelled,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    /// The host whose name and port were tested first: the proxy when one is
    /// configured manually, the origin otherwise.
    pub first_hop: String,
    pub dns_ms: Option<u64>,
    pub addresses: Vec<String>,
    pub connect_ms: Option<u64>,
    pub response_ms: Option<u64>,
    pub status: Option<u16>,
    pub http_version: Option<String>,
    pub ranges: Option<bool>,
    pub length: Option<u64>,
    pub content_type: Option<String>,
    pub server: Option<String>,
    pub failure: Option<Failure>,
    /// A short technical detail, free of credentials and query strings.
    pub detail: Option<String>,
}

fn ms(d: Duration) -> u64 {
    d.as_millis().min(u64::MAX.into()) as u64
}

/// Origin and path only: no credentials, query or fragment.
fn redact(url: &Url) -> String {
    format!("{}{}", url.origin().ascii_serialization(), url.path())
}

fn classify(e: &reqwest::Error) -> (Failure, String) {
    let mut text = e.to_string();
    let mut source = std::error::Error::source(e);
    while let Some(s) = source {
        text.push_str(": ");
        text.push_str(&s.to_string());
        source = s.source();
    }
    let lower = text.to_ascii_lowercase();
    let failure = if e.is_timeout() || lower.contains("timed out") {
        Failure::Timeout
    } else if lower.contains("407") || lower.contains("proxy authentication") {
        Failure::ProxyAuth
    } else if lower.contains("certificate") || lower.contains("tls") || lower.contains("handshake")
    {
        Failure::Tls
    } else if lower.contains("socks") || lower.contains("proxy") || lower.contains("tunnel") {
        Failure::Proxy
    } else if lower.contains("dns") || lower.contains("resolve") || lower.contains("lookup") {
        Failure::Dns
    } else {
        Failure::Connect
    };
    // reqwest error text can contain the URL; keep only the stage.
    let detail = match failure {
        Failure::Timeout => "the operation timed out",
        Failure::ProxyAuth => "the proxy requires valid credentials",
        Failure::Tls => "the TLS certificate or handshake was rejected",
        Failure::Proxy => "the proxy refused or failed the connection",
        Failure::Dns => "the name could not be resolved",
        _ => "the connection failed",
    };
    (failure, detail.into())
}

/// Test reachability of `url` through `profile`, within `timeout` per stage.
pub async fn diagnose(
    url: &str,
    profile: &Profile,
    additional_ca: Option<&[u8]>,
    timeout: Duration,
    token: &CancellationToken,
) -> Report {
    let mut report = Report::default();
    let Ok(url) = Url::parse(url.trim()) else {
        report.failure = Some(Failure::InvalidUrl);
        return report;
    };
    if check_url(&url).is_err() {
        report.failure = Some(Failure::InvalidUrl);
        return report;
    }
    let hop = match &profile.proxy {
        ProxyMode::Manual(p) => p.url().clone(),
        _ => url.clone(),
    };
    let host = hop.host_str().unwrap_or_default().to_string();
    let port = hop.port_or_known_default().unwrap_or(80);
    report.first_hop = format!("{host}:{port}");
    let result = tokio::select! {biased;
        _ = token.cancelled() => Err(Failure::Cancelled),
        r = run(&url, &host, port, profile, additional_ca, timeout, &mut report) => r,
    };
    if let Err(f) = result {
        report.failure = Some(f);
    }
    report
}

async fn run(
    url: &Url,
    host: &str,
    port: u16,
    profile: &Profile,
    additional_ca: Option<&[u8]>,
    timeout: Duration,
    report: &mut Report,
) -> Result<(), Failure> {
    // 1. DNS of the first hop (an IP literal resolves instantly).
    let start = Instant::now();
    let host_for_lookup = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_string();
    let addrs: Vec<std::net::SocketAddr> =
        tokio::time::timeout(timeout, tokio::net::lookup_host((host_for_lookup, port)))
            .await
            .map_err(|_| Failure::Timeout)?
            .map_err(|_| {
                report.detail = Some("the name could not be resolved".into());
                Failure::Dns
            })?
            .collect();
    report.dns_ms = Some(ms(start.elapsed()));
    report.addresses = addrs.iter().take(8).map(|a| a.ip().to_string()).collect();
    // 2. TCP to the first hop.
    let start = Instant::now();
    // Try each resolved address in order, as a client would.
    let mut connected = false;
    for addr in addrs.iter().take(8) {
        if let Ok(Ok(_)) = tokio::time::timeout(timeout, tokio::net::TcpStream::connect(addr)).await
        {
            connected = true;
            break;
        }
    }
    if !connected {
        report.detail = Some("the connection was refused or unreachable".into());
        return Err(if start.elapsed() >= timeout {
            Failure::Timeout
        } else {
            Failure::Connect
        });
    }
    report.connect_ms = Some(ms(start.elapsed()));
    // 3. HTTP(S) through the profile: HEAD, then a one-byte range GET when
    // HEAD is refused. TLS is verified by the client.
    let mut builder = Client::builder()
        .connect_timeout(timeout)
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::limited(5))
        .no_gzip()
        .no_brotli()
        .no_deflate()
        .no_zstd();
    builder = match &profile.proxy {
        ProxyMode::System => builder,
        ProxyMode::Direct => builder.no_proxy(),
        ProxyMode::Manual(p) => builder.proxy(p.reqwest().map_err(|_| Failure::Proxy)?),
    };
    if let Some(ua) = profile.user_agent() {
        builder = builder.user_agent(ua.clone());
    }
    if let Some(pem) = additional_ca {
        builder = builder
            .add_root_certificate(reqwest::Certificate::from_pem(pem).map_err(|_| Failure::Tls)?);
    }
    let client = builder.build().map_err(|_| Failure::Connect)?;
    let send = |method: Method, range: bool| {
        let mut r = client
            .request(method, url.clone())
            .header(header::ACCEPT_ENCODING, "identity");
        for (n, v) in profile.headers() {
            // Redirects are followed here, so never attach credentials.
            if !is_sensitive(n) {
                r = r.header(n, v.clone());
            }
        }
        if range {
            r = r.header(header::RANGE, "bytes=0-0");
        }
        r.send()
    };
    let start = Instant::now();
    let first = send(Method::HEAD, false).await;
    if let (Err(e), ProxyMode::Manual(p)) = (&first, &profile.proxy) {
        // reqwest hides the proxy's CONNECT status; ask the proxy directly.
        if p.url().scheme() == "http"
            && let Some(code) = connect_status(p, url, timeout).await
        {
            report.detail = Some(format!("the proxy answered CONNECT with HTTP {code}"));
            return Err(if code == 407 {
                Failure::ProxyAuth
            } else {
                Failure::Proxy
            });
        }
        let (f, d) = classify(e);
        report.detail = Some(d);
        return Err(f);
    }
    let mut response = first.map_err(|e| {
        let (f, d) = classify(&e);
        report.detail = Some(d);
        f
    })?;
    if matches!(
        response.status(),
        StatusCode::METHOD_NOT_ALLOWED | StatusCode::NOT_IMPLEMENTED
    ) {
        response = send(Method::GET, true).await.map_err(|e| {
            let (f, d) = classify(&e);
            report.detail = Some(d);
            f
        })?;
    }
    report.response_ms = Some(ms(start.elapsed()));
    let status = response.status();
    report.status = Some(status.as_u16());
    report.http_version = Some(format!("{:?}", response.version()));
    let h = response.headers();
    let text = |n: header::HeaderName| {
        h.get(n)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.chars().take(120).collect::<String>())
    };
    report.content_type = text(header::CONTENT_TYPE);
    report.server = text(header::SERVER);
    report.ranges = Some(
        status == StatusCode::PARTIAL_CONTENT
            || text(header::ACCEPT_RANGES).is_some_and(|v| v.eq_ignore_ascii_case("bytes")),
    );
    report.length = if status == StatusCode::PARTIAL_CONTENT {
        text(header::CONTENT_RANGE).and_then(|v| v.rsplit('/').next().and_then(|n| n.parse().ok()))
    } else {
        text(header::CONTENT_LENGTH).and_then(|v| v.parse().ok())
    };
    if status == StatusCode::PROXY_AUTHENTICATION_REQUIRED {
        report.detail = Some("the proxy requires valid credentials".into());
        return Err(Failure::ProxyAuth);
    }
    if !status.is_success() {
        report.detail = Some(format!(
            "HTTP {} at {}",
            status.as_u16(),
            redact(response.url())
        ));
        return Err(Failure::Http);
    }
    Ok(())
}

fn base64(input: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for c in input.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for (i, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            out.push(if i <= c.len() {
                T[(n >> shift & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    out
}

/// Send one CONNECT to a plain HTTP proxy and return its status code.
async fn connect_status(proxy: &crate::Proxy, target: &Url, timeout: Duration) -> Option<u16> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let host = proxy.url().host_str()?;
    let port = proxy.url().port_or_known_default()?;
    let dest = format!("{}:{}", target.host_str()?, target.port_or_known_default()?);
    let run = async {
        let mut s = tokio::net::TcpStream::connect((host, port)).await.ok()?;
        let mut req = format!("CONNECT {dest} HTTP/1.1\r\nHost: {dest}\r\n");
        if let Some((u, p)) = proxy.credentials() {
            req.push_str(&format!(
                "Proxy-Authorization: Basic {}\r\n",
                base64(format!("{u}:{p}").as_bytes())
            ));
        }
        req.push_str("\r\n");
        s.write_all(req.as_bytes()).await.ok()?;
        let mut buf = [0u8; 64];
        let n = s.read(&mut buf).await.ok()?;
        let line = std::str::from_utf8(&buf[..n]).ok()?;
        line.split_whitespace().nth(1)?.parse().ok()
    };
    tokio::time::timeout(timeout, run).await.ok().flatten()
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_matches_rfc_4648() {
        for (i, o) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("user:s3cret", "dXNlcjpzM2NyZXQ="),
        ] {
            assert_eq!(super::base64(i.as_bytes()), o);
        }
    }
}
