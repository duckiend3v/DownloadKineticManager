use download_engine::{
    CancellationToken, ConnectionManager, DownloadTask, Engine, Metrics, TransferOptions,
};
use sha2::{Digest, Sha256};
use shared_types::{DownloadConfig, DownloadError as Error, NetworkConfig};
use std::{
    io,
    num::{NonZeroU16, NonZeroU64},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::SeqCst},
    },
    time::{Duration, Instant},
};
use tempfile::tempdir;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::watch,
    task::{JoinHandle, JoinSet},
    time::{sleep, timeout},
};
use tokio_rustls::{
    TlsAcceptor,
    rustls::{ServerConfig, pki_types::PrivatePkcs8KeyDer},
};

fn nz(n: u16) -> NonZeroU16 {
    NonZeroU16::new(n).unwrap()
}
fn cfg(n: u16, adaptive: bool) -> DownloadConfig {
    let t = Duration::from_secs(4);
    DownloadConfig {
        network: NetworkConfig::new(t, t, nz(n), nz(n))
            .unwrap()
            .with_adaptive(adaptive),
        max_segments: nz(n),
        max_retries: 12,
    }
}
fn job(url: &str, path: &Path, c: DownloadConfig) -> DownloadTask {
    DownloadTask::new(NonZeroU64::MIN, url, path.into(), c).unwrap()
}
fn options() -> TransferOptions {
    TransferOptions {
        max_redirects: 2,
        expected_sha256: None,
        additional_ca_pem: None,
        profile: Default::default(),
        speed_limit: Default::default(),
    }
}
#[derive(Default)]
struct Counts {
    tcp: AtomicUsize,
    requests: AtomicUsize,
    active: AtomicUsize,
    peak: AtomicUsize,
    rejected: AtomicUsize,
}
struct Busy(Arc<Counts>);
impl Drop for Busy {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, SeqCst);
    }
}
struct Origin {
    url: String,
    counts: Arc<Counts>,
    task: JoinHandle<()>,
    size: usize,
}
impl Drop for Origin {
    fn drop(&mut self) {
        self.task.abort()
    }
}
impl Origin {
    async fn start(mode: &'static str) -> Self {
        let size = if matches!(mode, "open" | "limited") {
            8 * 1024 * 1024
        } else {
            16384
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/object", listener.local_addr().unwrap());
        let counts = Arc::new(Counts::default());
        let stats = counts.clone();
        let task = tokio::spawn(async move {
            let mut jobs = JoinSet::new();
            while let Ok((s, _)) = listener.accept().await {
                while jobs.try_join_next().is_some() {}
                if jobs.len() >= 64 {
                    jobs.join_next().await;
                }
                stats.tcp.fetch_add(1, SeqCst);
                let stats = stats.clone();
                jobs.spawn(async move {
                    let _ = timeout(Duration::from_secs(20), serve(s, mode, stats, size)).await;
                });
            }
        });
        Self {
            url,
            counts,
            task,
            size,
        }
    }
    async fn download(&self, engine: &Engine, c: DownloadConfig) -> Result<Metrics, Error> {
        self.timed(engine, c).await.map(|(m, _)| m)
    }
    async fn timed(&self, engine: &Engine, c: DownloadConfig) -> Result<(Metrics, f64), Error> {
        let dir = tempdir().unwrap();
        let mut task = job(&self.url, &dir.path().join("file.bin"), c);
        let before = Instant::now();
        let out = timeout(
            Duration::from_secs(12),
            engine.download(
                &mut task,
                options(),
                CancellationToken::new(),
                watch::channel(None).0,
            ),
        )
        .await
        .unwrap()?;
        let ms = before.elapsed().as_secs_f64() * 1000.;
        let len = self.size;
        tokio::task::spawn_blocking(move || {
            let expected = Sha256::digest(vec![71u8; len]);
            assert_eq!(out.sha256, expected.as_slice());
            assert_eq!(Sha256::digest(std::fs::read(out.path).unwrap()), expected);
        })
        .await
        .unwrap();
        Ok((task.monitor().snapshot(), ms))
    }
}
async fn serve(mut s: TcpStream, mode: &str, stats: Arc<Counts>, size: usize) -> io::Result<()> {
    s.set_nodelay(true)?;
    if mode == "pool" {
        sleep(Duration::from_millis(15)).await;
    }
    loop {
        let mut buf = [0; 4096];
        let mut n = 0;
        while n < buf.len() && !buf[..n].ends_with(b"\r\n\r\n") {
            let read = s.read(&mut buf[n..]).await?;
            if read == 0 {
                return Ok(());
            }
            n += read;
        }
        let req = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
        let i = stats.requests.fetch_add(1, SeqCst);
        let headers = "ETag: \"one\"\r\nAccept-Ranges: bytes\r\n";
        if (i == 0 && matches!(mode, "429" | "503" | "cancel")) || mode == "always" || mode == "403"
        {
            let status = match mode {
                "429" => 429,
                "403" => 403,
                _ => 503,
            };
            let delay = match mode {
                "cancel" => 10,
                "always" => 0,
                _ => 1,
            };
            s.write_all(
                format!(
                    "HTTP/1.1 {status} Busy\r\nRetry-After: {delay}\r\nContent-Length: 0\r\n\r\n"
                )
                .as_bytes(),
            )
            .await?;
            continue;
        }
        if req.starts_with("head ") {
            s.write_all(
                format!("HTTP/1.1 200 OK\r\n{headers}Content-Length: {size}\r\n\r\n").as_bytes(),
            )
            .await?;
            continue;
        }
        let range = req.lines().find_map(|l| l.strip_prefix("range: bytes="));
        let (status, len) = if let Some(r) = range {
            let (a, b) = r.split_once('-').unwrap();
            let len = b.parse::<usize>().unwrap() + 1 - a.parse::<usize>().unwrap();
            (
                format!("206 Partial Content\r\nContent-Range: bytes {r}/{size}"),
                len,
            )
        } else {
            ("200 OK".into(), size)
        };
        let _busy = if len > 1 {
            let active = stats.active.fetch_add(1, SeqCst) + 1;
            let active_guard = Busy(stats.clone());
            if mode == "limited" && active > 3 {
                stats.rejected.fetch_add(1, SeqCst);
                s.write_all(b"HTTP/1.1 429 Busy\r\nRetry-After: 1\r\nContent-Length: 0\r\n\r\n")
                    .await?;
                continue;
            }
            stats.peak.fetch_max(active, SeqCst);
            Some(active_guard)
        } else {
            None
        };
        s.write_all(
            format!("HTTP/1.1 {status}\r\n{headers}Content-Length: {len}\r\n\r\n").as_bytes(),
        )
        .await?;
        let block = [71u8; 16384];
        let start = tokio::time::Instant::now();
        let mut sent = 0;
        while sent < len {
            let count = (len - sent).min(block.len());
            sent += count;
            if len > 1 && matches!(mode, "limited" | "open") {
                tokio::time::sleep_until(start + Duration::from_secs_f64(sent as f64 / 4194304.))
                    .await;
            } else if len > 1 && mode == "hold" {
                sleep(Duration::from_millis(100)).await;
            }
            s.write_all(&block[..count]).await?;
        }
    }
}

#[tokio::test]
async fn pool_reuse_and_config_isolation() {
    let s = Origin::start("pool").await;
    let e = Engine::default();
    let mut c = cfg(1, false);
    for _ in 0..2 {
        let m = s.download(&e, c).await.unwrap();
        assert_eq!(m.http1, 2);
        assert_eq!(m.tcp_observations, 2);
        assert!(m.reused_endpoints >= 1);
        assert_eq!(m.http2, 0);
        assert_eq!(m.bytes, s.size as u64);
        assert_eq!(m.active_requests, 0);
        assert!(m.header_latency_ms.is_some() && m.first_byte_ms.is_some());
        assert!(m.worker_bps[&0] > 0. && m.ewma_bps > 0.);
    }
    assert_eq!(s.counts.tcp.load(SeqCst), 1);
    c.network = c
        .network
        .with_pool(Duration::from_millis(20), None)
        .unwrap();
    s.download(&e, c).await.unwrap();
    assert_eq!(s.counts.tcp.load(SeqCst), 2);
    sleep(Duration::from_millis(100)).await;
    s.download(&e, c).await.unwrap();
    assert_eq!(s.counts.tcp.load(SeqCst), 3);
}

#[tokio::test]
async fn review_monitor_cannot_raise_network_limits() {
    let manager = ConnectionManager::default();
    let monitor = download_engine::NetworkMonitor::new(cfg(8, false).network, 8, 1);
    let _first = manager
        .transport(cfg(8, false).network, 0, None, monitor.clone())
        .unwrap();
    assert!(matches!(
        ConnectionManager::default().transport(cfg(8, false).network, 0, None, monitor.clone()),
        Err(Error::InvalidConcurrency)
    ));
    assert!(matches!(
        manager.transport(cfg(1, false).network, 0, None, monitor),
        Err(Error::InvalidConcurrency)
    ));
}

#[tokio::test]
async fn disabled_pool_and_eof_release() {
    let s = Origin::start("pool").await;
    let manager = ConnectionManager::new(nz(1), nz(1)).unwrap();
    let n = cfg(1, false)
        .network
        .with_pool(Duration::ZERO, None)
        .unwrap();
    let monitor = download_engine::NetworkMonitor::new(n, 1, 0);
    let client = manager.transport(n, 0, None, monitor).unwrap();
    let (_, mut body) = client
        .open(&s.url.parse().unwrap(), &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(manager.active_requests(), 1);
    while body.next_chunk().await.unwrap().is_some() {}
    assert_eq!(manager.active_requests(), 0);
    assert_eq!(s.counts.tcp.load(SeqCst), 2);
    assert!(body.next_chunk().await.unwrap().is_none());
}

#[tokio::test]
async fn connection_errors_exhaust_the_shared_budget() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/file", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        for _ in 0..3 {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut buf = [0; 1024];
            s.read_exact(&mut buf[..4]).await.unwrap();
            s.write_all(b"HTTP/1.1 200").await.unwrap();
            s.shutdown().await.unwrap();
        }
    });
    let d = tempdir().unwrap();
    let mut c = cfg(4, true);
    c.max_retries = 2;
    let mut t = job(&url, &d.path().join("broken"), c);
    let result = timeout(
        Duration::from_secs(4),
        Engine::default().download(
            &mut t,
            options(),
            CancellationToken::new(),
            watch::channel(None).0,
        ),
    )
    .await
    .unwrap();
    server.abort();
    assert!(result.is_err());
    let m = t.monitor().snapshot();
    assert_eq!(
        (m.requests, m.connection_errors, m.retries, m.limit),
        (3, 3, 2, 1)
    );
    assert_eq!(d.path().read_dir().unwrap().count(), 0);
}

#[tokio::test]
async fn global_host_and_task_caps_cover_bodies() {
    let s = Origin::start("hold").await;
    let mut other = Origin::start("hold").await;
    other.url = other.url.replace("127.0.0.1", "localhost");
    let manager = ConnectionManager::new(nz(3), nz(2)).unwrap();
    let e = Engine::default().with_connections(manager.clone(), nz(4));
    let watch_peak = async {
        let mut peak = 0;
        for _ in 0..100 {
            peak = peak.max(manager.active_requests());
            sleep(Duration::from_millis(4)).await;
        }
        peak
    };
    let (a, b, c, peak) = tokio::join!(
        s.download(&e, cfg(4, false)),
        s.download(&e, cfg(2, false)),
        other.download(&e, cfg(1, false)),
        watch_peak
    );
    assert_eq!(peak, 3);
    assert_eq!(s.counts.peak.load(SeqCst), 2);
    assert!(a.unwrap().peak_requests <= 2 && b.unwrap().peak_requests <= 2);
    assert_eq!(c.unwrap().peak_requests, 1);
    assert_eq!(manager.active_requests(), 0);
    assert!(manager.host_bps(&s.url.parse().unwrap()).unwrap() > 0.);
}

#[tokio::test]
async fn delay_budget_and_permanent_errors() {
    for mode in ["429", "503"] {
        let s = Origin::start(mode).await;
        let start = Instant::now();
        let m = s.download(&Engine::default(), cfg(4, true)).await.unwrap();
        assert!(start.elapsed() >= Duration::from_secs(1));
        assert_eq!((m.retries, m.http_errors, m.reductions), (1, 1, 1));
        assert!(m.retry_rate > 0.);
    }
    for (mode, status, requests) in [("always", 503, 3), ("403", 403, 1)] {
        let s = Origin::start(mode).await;
        let mut c = cfg(1, false);
        c.max_retries = 2;
        assert_eq!(
            s.download(&Engine::default(), c).await.unwrap_err(),
            Error::Http(status)
        );
        assert_eq!(s.counts.requests.load(SeqCst), requests);
    }
}

#[tokio::test]
async fn shared_retry_after_is_cancellable() {
    let s = Origin::start("cancel").await;
    let manager = ConnectionManager::default();
    let e = Engine::default().with_connections(manager.clone(), nz(2));
    let d = tempdir().unwrap();
    let mut a = job(&s.url, &d.path().join("a"), cfg(2, true));
    let mut b = job(&s.url, &d.path().join("b"), cfg(1, false));
    let token = CancellationToken::new();
    let monitor = a.monitor();
    let stop = async {
        while monitor.snapshot().http_errors == 0 {
            sleep(Duration::from_millis(5)).await;
        }
        let cancel = async {
            sleep(Duration::from_millis(160)).await;
            token.cancel()
        };
        let (result, _) = tokio::join!(
            e.download(&mut b, options(), token.clone(), watch::channel(None).0),
            cancel
        );
        assert_eq!(result.err(), Some(Error::Cancelled));
    };
    let (result, _) = timeout(Duration::from_secs(2), async {
        tokio::join!(
            e.download(&mut a, options(), token.clone(), watch::channel(None).0),
            stop
        )
    })
    .await
    .unwrap();
    assert_eq!(result.err(), Some(Error::Cancelled));
    assert_eq!(s.counts.requests.load(SeqCst), 1);
    assert_eq!(manager.active_requests(), 0);
    assert_eq!(d.path().read_dir().unwrap().count(), 0);
}

#[tokio::test]
async fn controller_respects_a_limited_origin() {
    let s = Origin::start("limited").await;
    let m = s.download(&Engine::default(), cfg(8, true)).await.unwrap();
    assert!(m.increases >= 1);
    // Slow start may overshoot the origin's limit once; it must then back off.
    assert!(s.counts.rejected.load(SeqCst) <= 1);
    assert!(m.limit <= 3);
    assert_eq!(s.counts.peak.load(SeqCst), 3);
    assert_eq!(m.active_requests, 0);
    assert_eq!(m.bytes, s.size as u64);
    assert_eq!(m.worker_bps.len(), 8);
}

#[tokio::test]
async fn verified_h2_multiplexes_over_one_tcp_connection() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "https://localhost:{}/h2",
        listener.local_addr().unwrap().port()
    );
    let cert = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
    let key = PrivatePkcs8KeyDer::from(cert.key_pair.serialize_der());
    #[expect(
        deprecated,
        reason = "Match the Reqwest ring provider in this loopback fixture"
    )]
    let mut tls = ServerConfig::builder_with_provider(Arc::new(
        tokio_rustls::rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(vec![cert.cert.der().clone()], key.into())
    .unwrap();
    tls.alpn_protocols = vec![b"h2".to_vec()];
    let acceptor = TlsAcceptor::from(Arc::new(tls));
    let server = tokio::spawn(async move {
        let (s, _) = listener.accept().await.unwrap();
        let tls = acceptor.accept(s).await.unwrap();
        let mut h2 = h2::server::handshake(tls).await.unwrap();
        let mut jobs = JoinSet::new();
        while let Some(Ok((req, mut reply))) = h2.accept().await {
            let mut head = http::Response::builder()
                .header("accept-ranges", "bytes")
                .header("etag", "\"one\"");
            if req.method() == http::Method::HEAD {
                reply
                    .send_response(
                        head.header("content-length", "4096").body(()).unwrap(),
                        true,
                    )
                    .unwrap();
                continue;
            }
            let r = req.headers()["range"]
                .to_str()
                .unwrap()
                .strip_prefix("bytes=")
                .unwrap();
            let (a, b) = r.split_once('-').unwrap();
            let n = b.parse::<usize>().unwrap() + 1 - a.parse::<usize>().unwrap();
            head = head
                .status(206)
                .header("content-length", n)
                .header("content-range", format!("bytes {r}/4096"));
            let mut stream = reply.send_response(head.body(()).unwrap(), false).unwrap();
            assert!(jobs.len() < 12);
            jobs.spawn(async move {
                if n > 1 {
                    sleep(Duration::from_millis(80)).await;
                }
                stream.send_data(vec![71u8; n].into(), true).unwrap();
            });
        }
    });
    let dir = tempdir().unwrap();
    let engine = Engine::default();
    let mut t = job(&url, &dir.path().join("h2"), cfg(4, false));
    let mut opt = options();
    opt.additional_ca_pem = Some(cert.cert.pem().into_bytes());
    let out = timeout(
        Duration::from_secs(5),
        engine.download(
            &mut t,
            opt,
            CancellationToken::new(),
            watch::channel(None).0,
        ),
    )
    .await
    .unwrap()
    .unwrap();
    let m = t.monitor().snapshot();
    assert_eq!((m.http1, m.http2, m.active_h2_streams), (0, 6, 0));
    assert!(m.peak_h2_streams >= 2);
    assert_eq!((m.tcp_observations, m.reused_endpoints), (6, 5));
    assert_eq!(out.sha256, Sha256::digest(vec![71u8; 4096]).as_slice());
    // A mismatched trust configuration must not use the live authenticated client.
    let mut other = job(&url, &dir.path().join("different"), cfg(4, false));
    let mut invalid = options();
    invalid.additional_ca_pem =
        Some(b"-----BEGIN CERTIFICATE-----\n$\n-----END CERTIFICATE-----".to_vec());
    let result = timeout(
        Duration::from_secs(2),
        engine.download(
            &mut other,
            invalid,
            CancellationToken::new(),
            watch::channel(None).0,
        ),
    )
    .await
    .unwrap();
    assert!(matches!(result, Err(Error::Network(_))));
    // The server accepts exactly one TCP socket. A second handshake cannot complete.
    server.abort();
}

#[tokio::test]
#[ignore = "run explicitly in release mode without competing benchmarks"]
async fn compare_connections() {
    for mode in ["open", "limited", "pool"] {
        for round in 0..=5 {
            let mut configs = if mode == "pool" {
                vec!["expire", "reuse", "no_probes"]
            } else {
                vec!["fixed", "adaptive"]
            };
            if round % 2 == 1 {
                configs.reverse();
            }
            for variant in configs {
                let s = Origin::start(mode).await;
                let e = Engine::default();
                let mut c = cfg(if mode == "pool" { 1 } else { 8 }, variant == "adaptive");
                if mode == "pool" {
                    c.network = c
                        .network
                        .with_pool(
                            if variant == "expire" {
                                Duration::from_millis(20)
                            } else {
                                NetworkConfig::POOL_IDLE
                            },
                            if variant == "no_probes" {
                                None
                            } else {
                                Some(NetworkConfig::KEEPALIVE)
                            },
                        )
                        .unwrap();
                    s.download(&e, c).await.unwrap();
                    sleep(Duration::from_millis(100)).await;
                }
                let (m, ms) = s.timed(&e, c).await.unwrap();
                let counts = &s.counts;
                println!(
                    "{}",
                    serde_json::json!({"profile":mode,"variant":variant,"round":round,"ms":ms,"observations":m.tcp_observations,"reuse":m.reused_endpoints,"tcp":counts.tcp.load(SeqCst),"requests":counts.requests.load(SeqCst),"accepted_peak":counts.peak.load(SeqCst),"rejected":counts.rejected.load(SeqCst),"retries":m.retries,"peak":m.peak_requests,"limit":m.limit,"up":m.increases,"down":m.reductions,"idle_profile":mode=="pool","bytes":m.bytes,"header_ms":m.header_latency_ms,"ttfb_ms":m.first_byte_ms,"verified":true})
                );
            }
        }
    }
}
