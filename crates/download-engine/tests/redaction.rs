//! Log redaction: with every log level enabled, including library `log`
//! records, no secret from a download reaches the log output.
mod support;
use download_engine::{CancellationToken, DownloadTask, Engine, TransferOptions};
use http_transport::{Profile, Proxy, ProxyMode};
use shared_types::{DownloadConfig, NetworkConfig};
use std::{
    io::Write,
    num::{NonZeroU16, NonZeroU64},
    sync::{Arc, Mutex},
    time::Duration,
};
use support::Server;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::watch,
};

const AUTH: &str = "Basic dXNlcjpQUk9YWVNFQ1JFVA=="; // user:PROXYSECRET

#[derive(Clone, Default)]
struct Sink(Arc<Mutex<Vec<u8>>>);
impl Write for Sink {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[derive(Default)]
struct Log {
    /// First line of each proxied request, or "CONNECT host:port", or
    /// "SOCKS <address>".
    lines: Vec<String>,
    /// Proxy-Authorization or SOCKS credentials seen.
    auth: Vec<String>,
}
type Shared = Arc<Mutex<Log>>;

async fn head(s: &mut TcpStream) -> std::io::Result<String> {
    let mut req = Vec::new();
    while !req.ends_with(b"\r\n\r\n") {
        if req.len() > 16384 {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        req.push(s.read_u8().await?);
    }
    Ok(String::from_utf8_lossy(&req).into_owned())
}

/// An HTTP proxy: CONNECT tunnels and absolute-form requests.
async fn http_proxy(require: bool) -> (String, Shared) {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    let log = Shared::default();
    let seen = log.clone();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            let seen = seen.clone();
            tokio::spawn(async move {
                let Ok(req) = head(&mut s).await else { return };
                let first = req.lines().next().unwrap_or("").to_string();
                let auth = req.lines().find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.eq_ignore_ascii_case("proxy-authorization")
                        .then(|| v.trim().to_string())
                });
                {
                    let mut g = seen.lock().unwrap();
                    g.lines.push(first.clone());
                    g.auth.extend(auth.clone());
                }
                if require && auth.as_deref() != Some(AUTH) {
                    let _ = s
                        .write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\nProxy-Authenticate: Basic\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                    return;
                }
                let mut parts = first.split_whitespace();
                let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
                if method == "CONNECT" {
                    let Ok(mut up) =
                        TcpStream::connect(target.replace("localhost", "127.0.0.1")).await
                    else {
                        return;
                    };
                    let _ = s
                        .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                        .await;
                    let _ = tokio::io::copy_bidirectional(&mut s, &mut up).await;
                } else {
                    let Ok(url) = url::Url::parse(target) else {
                        return;
                    };
                    let Ok(mut up) = TcpStream::connect((
                        url.host_str()
                            .unwrap_or("")
                            .replace("localhost", "127.0.0.1"),
                        url.port_or_known_default().unwrap_or(80),
                    ))
                    .await
                    else {
                        return;
                    };
                    let rest: String = req
                        .lines()
                        .skip(1)
                        .filter(|l| !l.to_ascii_lowercase().starts_with("proxy-"))
                        .map(|l| format!("{l}\r\n"))
                        .collect();
                    let path = &url[url::Position::BeforePath..];
                    let _ = up
                        .write_all(format!("{method} {path} HTTP/1.1\r\n{rest}").as_bytes())
                        .await;
                    let _ = tokio::io::copy_bidirectional(&mut s, &mut up).await;
                }
            });
        }
    });
    (format!("http://{addr}"), log)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn secrets_never_reach_the_logs() {
    let sink = Sink::default();
    let writer = sink.clone();
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(move || writer.clone())
        .try_init()
        .expect("only this test installs a subscriber");
    let server = Server::start(false).await;
    assert!(server.pem.is_none());
    let _ = &server.requests;
    let (proxy, log) = http_proxy(true).await;
    let profile = Profile::default()
        .with_proxy(ProxyMode::Manual(
            Proxy::new(&proxy, Some("user"), Some("PROXYSECRET")).unwrap(),
        ))
        .with_header("Authorization", "Bearer AUTHSECRET")
        .unwrap()
        .with_header("Cookie", "sid=COOKIESECRET")
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let t = Duration::from_secs(3);
    let cfg = DownloadConfig {
        max_segments: NonZeroU16::MIN,
        max_retries: 1,
        network: NetworkConfig::new(t, t, NonZeroU16::MIN, NonZeroU16::MIN).unwrap(),
    };
    // The first succeeds; the others exercise more request paths.
    for (i, path) in ["plain.bin", "missing", "error"].iter().enumerate() {
        let url = format!("{}/{path}?token=SIGNEDSECRET&sig=SIGSECRET", server.base);
        let mut task =
            DownloadTask::new(NonZeroU64::MIN, &url, dir.path().join(format!("f{i}")), cfg)
                .unwrap();
        let (tx, _rx) = watch::channel(None);
        let opts = TransferOptions {
            max_redirects: 2,
            profile: profile.clone(),
            ..Default::default()
        };
        let r = Engine::default()
            .download(&mut task, opts, CancellationToken::new(), tx)
            .await;
        assert!(i != 0 || r.is_ok(), "{path}");
    }
    // The secrets did travel: the proxy saw the credentials.
    assert!(log.lock().unwrap().auth.iter().any(|a| a == AUTH));
    let out = String::from_utf8_lossy(&sink.0.lock().unwrap()).into_owned();
    assert!(!out.is_empty(), "no log output captured");
    for secret in [
        "PROXYSECRET",
        "dXNlcjpQUk9YWVNFQ1JFVA",
        "AUTHSECRET",
        "COOKIESECRET",
        "SIGNEDSECRET",
        "SIGSECRET",
    ] {
        assert!(!out.contains(secret), "{secret} leaked into logs");
    }
}
