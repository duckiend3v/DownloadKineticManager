//! Downloads through local HTTP (absolute-form and CONNECT) and SOCKS5
//! proxies, with and without authentication, and controlled headers.
mod support;
use download_engine::{CancellationToken, DownloadTask, Engine, Receipt, TransferOptions};
use http_transport::{Profile, Proxy, ProxyMode};
use shared_types::{DownloadConfig, DownloadError as Error, NetworkConfig};
use std::{
    num::{NonZeroU16, NonZeroU64},
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};
use support::{DATA, Server};
use tempfile::tempdir;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::watch,
};

const AUTH: &str = "Basic dXNlcjpzM2NyZXQ="; // user:s3cret

fn task(url: &str, path: &Path) -> DownloadTask {
    let t = Duration::from_secs(3);
    let config = DownloadConfig {
        max_segments: NonZeroU16::MIN,
        max_retries: 0,
        network: NetworkConfig::new(t, t, NonZeroU16::MIN, NonZeroU16::MIN).unwrap(),
    };
    DownloadTask::new(NonZeroU64::MIN, url, path.into(), config).unwrap()
}
async fn run(url: &str, pem: Option<Vec<u8>>, profile: Profile) -> Result<Receipt, Error> {
    let dir = tempdir().unwrap();
    let path = dir.path().join("out.bin");
    let mut t = task(url, &path);
    let (tx, _rx) = watch::channel(None);
    let options = TransferOptions {
        max_redirects: 2,
        additional_ca_pem: pem,
        profile,
        ..Default::default()
    };
    let r = tokio::time::timeout(
        Duration::from_secs(10),
        Engine::default().download(&mut t, options, CancellationToken::new(), tx),
    )
    .await
    .expect("download timed out");
    if r.is_ok() {
        assert_eq!(std::fs::read(&path).unwrap(), DATA);
    }
    r
}
fn manual(url: &str, auth: bool) -> Profile {
    let (u, p) = if auth {
        (Some("user"), Some("s3cret"))
    } else {
        (None, None)
    };
    Profile::default().with_proxy(ProxyMode::Manual(Proxy::new(url, u, p).unwrap()))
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

/// A SOCKS5 proxy (RFC 1928) with optional user/password auth (RFC 1929).
async fn socks_proxy(require: bool) -> (String, Shared) {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    let log = Shared::default();
    let seen = log.clone();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            let seen = seen.clone();
            tokio::spawn(async move {
                let run = async {
                    let mut hdr = [0u8; 2];
                    s.read_exact(&mut hdr).await?;
                    let mut methods = vec![0u8; hdr[1] as usize];
                    s.read_exact(&mut methods).await?;
                    if require {
                        if !methods.contains(&2) {
                            s.write_all(&[5, 0xff]).await?;
                            return Ok::<_, std::io::Error>(());
                        }
                        s.write_all(&[5, 2]).await?;
                        let ver = s.read_u8().await?;
                        let ulen = s.read_u8().await? as usize;
                        let mut u = vec![0; ulen];
                        s.read_exact(&mut u).await?;
                        let plen = s.read_u8().await? as usize;
                        let mut p = vec![0; plen];
                        s.read_exact(&mut p).await?;
                        let pair = format!(
                            "{}:{}",
                            String::from_utf8_lossy(&u),
                            String::from_utf8_lossy(&p)
                        );
                        seen.lock().unwrap().auth.push(pair.clone());
                        let ok = ver == 1 && pair == "user:s3cret";
                        s.write_all(&[1, if ok { 0 } else { 1 }]).await?;
                        if !ok {
                            return Ok(());
                        }
                    } else {
                        s.write_all(&[5, 0]).await?;
                    }
                    let mut req = [0u8; 4];
                    s.read_exact(&mut req).await?;
                    let host = match req[3] {
                        1 => {
                            let mut ip = [0u8; 4];
                            s.read_exact(&mut ip).await?;
                            std::net::Ipv4Addr::from(ip).to_string()
                        }
                        3 => {
                            let n = s.read_u8().await? as usize;
                            let mut d = vec![0; n];
                            s.read_exact(&mut d).await?;
                            String::from_utf8_lossy(&d).into_owned()
                        }
                        _ => return Ok(()),
                    };
                    let port = s.read_u16().await?;
                    seen.lock()
                        .unwrap()
                        .lines
                        .push(format!("SOCKS {host}:{port}"));
                    let mut up =
                        TcpStream::connect((host.replace("localhost", "127.0.0.1"), port)).await?;
                    s.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
                    tokio::io::copy_bidirectional(&mut s, &mut up).await?;
                    Ok(())
                };
                let _ = run.await;
            });
        }
    });
    (format!("socks5h://{addr}"), log)
}

/// A server on another origin that redirects every request to `target`.
async fn redirect_to(target: &str) -> String {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    let target = target.to_string();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            let target = target.clone();
            tokio::spawn(async move {
                if head(&mut s).await.is_ok() {
                    let _ = s
                        .write_all(format!("HTTP/1.1 302 Found\r\nLocation: {target}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes())
                        .await;
                }
            });
        }
    });
    format!("http://localhost:{}", addr.port())
}

#[tokio::test]
async fn http_proxy_carries_plain_and_tls_downloads_with_auth() {
    let plain = Server::start(false).await;
    let tls = Server::start(true).await;
    let (proxy, log) = http_proxy(true).await;
    // Without credentials the proxy refuses (407).
    let refused = run(
        &format!("{}/plain.bin", plain.base),
        None,
        manual(&proxy, false),
    )
    .await;
    assert!(
        matches!(refused, Err(Error::Http(407))),
        "{:?}",
        refused.err()
    );
    run(
        &format!("{}/plain.bin", plain.base),
        None,
        manual(&proxy, true),
    )
    .await
    .unwrap();
    run(
        &format!("{}/plain.bin", tls.base),
        tls.pem.clone(),
        manual(&proxy, true),
    )
    .await
    .unwrap();
    let g = log.lock().unwrap();
    assert!(
        g.lines
            .iter()
            .any(|l| l.starts_with("GET http://127.0.0.1"))
    );
    assert!(g.lines.iter().any(|l| l.starts_with("CONNECT localhost:")));
    assert!(g.auth.iter().all(|a| a == AUTH));
    // The origin never sees proxy credentials.
    assert!(
        plain
            .requests
            .lock()
            .unwrap()
            .iter()
            .all(|r| !r.contains("proxy-authorization"))
    );
}

#[tokio::test]
async fn socks5_proxy_carries_downloads_and_resolves_names_remotely() {
    let tls = Server::start(true).await;
    let (proxy, log) = socks_proxy(true).await;
    let bad = Profile::default().with_proxy(ProxyMode::Manual(
        Proxy::new(&proxy, Some("user"), Some("wrong")).unwrap(),
    ));
    assert!(
        run(&format!("{}/plain.bin", tls.base), tls.pem.clone(), bad)
            .await
            .is_err()
    );
    run(
        &format!("{}/plain.bin", tls.base),
        tls.pem.clone(),
        manual(&proxy, true),
    )
    .await
    .unwrap();
    let g = log.lock().unwrap();
    // socks5h sends the host name, so DNS happens at the proxy.
    assert!(
        g.lines.iter().any(|l| l.starts_with("SOCKS localhost:")),
        "{:?}",
        g.lines
    );
    assert!(g.auth.contains(&"user:s3cret".to_string()));
}

#[tokio::test]
async fn direct_mode_ignores_proxies_and_tls_stays_verified_through_proxies() {
    let tls = Server::start(true).await;
    let (proxy, log) = http_proxy(false).await;
    // Without the fixture CA the certificate is rejected even through a proxy.
    assert!(
        run(
            &format!("{}/plain.bin", tls.base),
            None,
            manual(&proxy, false)
        )
        .await
        .is_err()
    );
    let direct = Profile::default().with_proxy(ProxyMode::Direct);
    let before = log.lock().unwrap().lines.len();
    run(&format!("{}/plain.bin", tls.base), tls.pem.clone(), direct)
        .await
        .unwrap();
    assert_eq!(log.lock().unwrap().lines.len(), before);
}

#[tokio::test]
async fn user_agent_and_headers_are_sent_but_credentials_stay_on_the_origin() {
    let server = Server::start(false).await;
    let other = Server::start(false).await;
    let profile = Profile::default()
        .with_user_agent("DKM-Test/14")
        .unwrap()
        .with_header("X-Team", "blue")
        .unwrap()
        .with_header("Authorization", "Bearer s3cret")
        .unwrap();
    run(&format!("{}/plain.bin", server.base), None, profile.clone())
        .await
        .unwrap();
    let reqs = server.requests.lock().unwrap().clone();
    assert!(reqs.iter().all(|r| r.contains("user-agent: dkm-test/14")));
    assert!(reqs.iter().all(|r| r.contains("x-team: blue")));
    assert!(
        reqs.iter()
            .all(|r| r.contains("authorization: bearer s3cret"))
    );
    // A redirect to another origin keeps ordinary headers, drops credentials.
    let hop = format!("{}/plain.bin", other.base);
    let redirect = redirect_to(&hop).await;
    run(&format!("{}/go", redirect), None, profile)
        .await
        .unwrap();
    let reqs = other.requests.lock().unwrap().clone();
    assert!(!reqs.is_empty());
    assert!(
        reqs.iter()
            .all(|r| r.contains("x-team: blue") && !r.contains("authorization"))
    );
}

#[tokio::test]
async fn diagnostics_report_each_stage_and_proxy_failures() {
    use http_transport::diagnose::{Failure, diagnose};
    let t = Duration::from_secs(3);
    let c = CancellationToken::new();
    let tls = Server::start(true).await;
    let url = format!("{}/plain.bin", tls.base);
    let ok = diagnose(&url, &Profile::default(), tls.pem.as_deref(), t, &c).await;
    assert_eq!(ok.failure, None, "{ok:?}");
    assert_eq!(ok.status, Some(200));
    assert!(ok.dns_ms.is_some() && ok.connect_ms.is_some() && ok.response_ms.is_some());
    assert_eq!(ok.length, Some(DATA.len() as u64));
    // TLS stays verified: without the fixture CA the handshake fails.
    let bad = diagnose(&url, &Profile::default(), None, t, &c).await;
    assert_eq!(bad.failure, Some(Failure::Tls), "{bad:?}");
    // Proxy test: good credentials, missing credentials, dead proxy.
    let (proxy, _) = http_proxy(true).await;
    let good = diagnose(&url, &manual(&proxy, true), tls.pem.as_deref(), t, &c).await;
    assert_eq!(good.failure, None, "{good:?}");
    assert!(good.first_hop.starts_with("127.0.0.1:"));
    let denied = diagnose(&url, &manual(&proxy, false), tls.pem.as_deref(), t, &c).await;
    assert_eq!(denied.failure, Some(Failure::ProxyAuth), "{denied:?}");
    let plain = Server::start(false).await;
    let denied = diagnose(
        &format!("{}/plain.bin", plain.base),
        &manual(&proxy, false),
        None,
        t,
        &c,
    )
    .await;
    assert_eq!(denied.failure, Some(Failure::ProxyAuth), "{denied:?}");
    let dead = {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let a = l.local_addr().unwrap();
        drop(l);
        format!("http://{a}")
    };
    let down = diagnose(&url, &manual(&dead, false), tls.pem.as_deref(), t, &c).await;
    assert_eq!(down.failure, Some(Failure::Connect), "{down:?}");
    let dns = diagnose(
        "https://dkm-test.invalid/",
        &Profile::default(),
        None,
        t,
        &c,
    )
    .await;
    assert_eq!(dns.failure, Some(Failure::Dns), "{dns:?}");
    let missing = diagnose(
        &format!("{}/missing", plain.base),
        &Profile::default(),
        None,
        t,
        &c,
    )
    .await;
    assert_eq!(
        (missing.failure, missing.status),
        (Some(Failure::Http), Some(404))
    );
    assert_eq!(
        diagnose("ftp://x/", &Profile::default(), None, t, &c)
            .await
            .failure,
        Some(Failure::InvalidUrl)
    );
}
