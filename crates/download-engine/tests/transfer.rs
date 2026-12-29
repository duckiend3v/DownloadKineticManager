mod support;
use download_engine::{
    CancellationToken, DownloadTask, Engine, RangeSupport, Receipt, TransferOptions,
};
use sha2::{Digest, Sha256};
use shared_types::{DownloadConfig, DownloadError as Error, DownloadStatus, NetworkConfig};
use std::{
    num::{NonZeroU16, NonZeroU64},
    path::Path,
    time::Duration,
};
use support::{DATA, Server};
use tempfile::tempdir;
use tokio::sync::watch;

fn config(idle_ms: u64) -> DownloadConfig {
    DownloadConfig {
        max_segments: NonZeroU16::MIN,
        max_retries: 0,
        network: NetworkConfig::new(
            Duration::from_secs(2),
            Duration::from_millis(idle_ms),
            NonZeroU16::MIN,
            NonZeroU16::MIN,
        )
        .unwrap(),
    }
}
fn task(url: &str, path: &Path) -> DownloadTask {
    DownloadTask::new(NonZeroU64::MIN, url, path.into(), config(2000)).unwrap()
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

#[tokio::test]
async fn review_serial_fallback_returns_surplus_slots() {
    let slow = Server::start(false).await;
    let fast = Server::start(false).await;
    let d = tempdir().unwrap();
    let cfg = download_engine::DiskConfig {
        block_bytes: 65536,
        memory_bytes: 8 * 65536,
        ..Default::default()
    };
    let engine = Engine::default()
        .with_connections(Default::default(), NonZeroU16::new(2).unwrap())
        .with_disk(cfg)
        .unwrap();
    let mut first = DownloadTask::new(
        NonZeroU64::MIN,
        &format!("{}/slow", slow.base),
        d.path().join("slow.bin"),
        DownloadConfig::default(),
    )
    .unwrap();
    let mut second = task(
        &format!("{}/plain.bin", fast.base),
        &d.path().join("fast.bin"),
    );
    let cancel = CancellationToken::new();
    let (tx, mut rx) = watch::channel(None);
    let start_second = async {
        rx.wait_for(|v: &Option<download_engine::Progress>| {
            v.is_some_and(|p| p.bytes.written() > 0)
        })
        .await
        .unwrap();
        let result = tokio::time::timeout(
            Duration::from_secs(1),
            engine.download(
                &mut second,
                options(),
                CancellationToken::new(),
                watch::channel(None).0,
            ),
        )
        .await;
        cancel.cancel();
        result
    };
    let (a, b) = tokio::join!(
        engine.download(&mut first, options(), cancel.clone(), tx),
        start_second
    );
    assert!(matches!(a, Err(Error::Cancelled)));
    let r = b.expect("idle serial slots stranded").unwrap();
    assert_eq!(r.disk.reserved_bytes, 4 * 65536);
    assert_eq!(tokio::fs::read(r.path).await.unwrap(), DATA);
    assert_eq!(d.path().read_dir().unwrap().count(), 1);
}

#[tokio::test]
async fn review_initial_progress_does_not_block_tokio() {
    let server = Server::start(false).await;
    let dir = tempdir().unwrap();
    let mut t = task(
        &format!("{}/plain.bin", server.base),
        &dir.path().join("progress.bin"),
    );
    let (tx, rx) = watch::channel(None);
    let (ready, locked) = tokio::sync::oneshot::channel();
    let (release, stop) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        let _sample = rx.borrow();
        ready.send(()).unwrap();
        stop.recv_timeout(Duration::from_secs(1)).is_ok()
    });
    locked.await.unwrap();
    let engine = Engine::default();
    let heartbeat = async {
        tokio::time::sleep(Duration::from_millis(150)).await;
        let _ = release.send(());
    };
    let (result, ()) = tokio::join!(
        engine.download(&mut t, options(), CancellationToken::new(), tx),
        heartbeat
    );
    result.unwrap();
    assert!(
        reader.join().unwrap(),
        "progress reader stalled the runtime timer"
    );
}

#[tokio::test]
async fn insufficient_space_fails_before_publication() {
    let s = Server::start(false).await;
    let dir = tempdir().unwrap();
    let t = task(&format!("{}/huge", s.base), &dir.path().join("huge.bin"));
    assert!(matches!(
        run(t, options()).await,
        Err(Error::Disk(
            "available space",
            std::io::ErrorKind::StorageFull
        ))
    ));
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
}

#[cfg(windows)]
#[tokio::test]
async fn locked_destination_survives() {
    use std::os::windows::fs::OpenOptionsExt;
    let s = Server::start(false).await;
    let dir = tempdir().unwrap();
    let path = dir.path().join("locked.bin");
    std::fs::write(&path, b"original").unwrap();
    let locked = std::fs::File::options()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    assert!(matches!(
        run(task(&s.base, &path), options()).await,
        Err(Error::Disk(..))
    ));
    drop(locked);
    assert_eq!(tokio::fs::read(path).await.unwrap(), b"original");
    assert_eq!(dir.path().read_dir().unwrap().count(), 1);
}

async fn run(mut task: DownloadTask, opt: TransferOptions) -> Result<Receipt, Error> {
    let (tx, rx) = watch::channel(None);
    let result = tokio::time::timeout(
        Duration::from_secs(8),
        Engine::default().download(&mut task, opt, CancellationToken::new(), tx),
    )
    .await
    .unwrap();
    assert_eq!(
        task.status(),
        if result.is_ok() {
            DownloadStatus::Completed
        } else {
            DownloadStatus::Failed
        }
    );
    if let Ok(receipt) = &result {
        assert_eq!(rx.borrow().unwrap().bytes, receipt.progress.bytes);
        let bytes = tokio::fs::read(&receipt.path).await.unwrap();
        assert_eq!(bytes.len() as u64, receipt.progress.bytes.written());
        assert_eq!(Sha256::digest(&bytes).as_slice(), receipt.sha256);
        // Every published file carries Mark-of-the-Web with the origin only.
        #[cfg(windows)]
        {
            let mut stream = receipt.path.as_os_str().to_owned();
            stream.push(":Zone.Identifier");
            let zone = std::fs::read_to_string(stream).unwrap();
            assert!(zone.contains("ZoneId=3"), "{zone}");
            let host = zone.lines().find(|l| l.starts_with("HostUrl=")).unwrap();
            assert_eq!(host.matches('/').count(), 2, "origin only: {host}");
        }
    }
    result
}

#[tokio::test]
async fn review_no_cross_resource_filename() {
    let s = Server::start(false).await;
    let dir = tempdir().unwrap();
    let r = run(
        task(&format!("{}/cross-hint", s.base), dir.path()),
        options(),
    )
    .await
    .unwrap();
    assert_eq!(r.path, dir.path().join("plain.bin"));
}

#[tokio::test]
async fn review_ambiguous_metadata_fails_closed() {
    let mut accepted = Vec::new();
    for name in ["duplicate", "signed", "signed416", "partial-head"] {
        let s = Server::start(false).await;
        let d = tempdir().unwrap();
        let out = run(
            task(&format!("{}/{name}", s.base), &d.path().join("out")),
            options(),
        )
        .await;
        if !matches!(out, Err(Error::InvalidResponse(_)))
            || d.path().read_dir().unwrap().count() != 0
        {
            accepted.push(name);
        }
    }
    assert!(accepted.is_empty(), "{accepted:?}");
}

#[test]
fn review_writer_leaves_blocking_capacity_for_resolver() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(1)
        .build()
        .unwrap()
        .block_on(async {
            let s = Server::start(false).await;
            let d = tempdir().unwrap();
            let mut t = task(&format!("{}/slow", s.base), &d.path().join("out"));
            let engine = Engine::default();
            let token = CancellationToken::new();
            let (tx, mut rx) = watch::channel(None::<download_engine::Progress>);
            let probe = async {
                rx.wait_for(|v| v.is_some_and(|p| p.bytes.written() > 0))
                    .await
                    .unwrap();
                let available = tokio::time::timeout(
                    Duration::from_millis(500),
                    tokio::task::spawn_blocking(|| 42),
                )
                .await
                .is_ok();
                token.cancel();
                available
            };
            let (out, available) = tokio::time::timeout(Duration::from_secs(5), async {
                tokio::join!(engine.download(&mut t, options(), token.clone(), tx), probe)
            })
            .await
            .unwrap();
            assert!(matches!(out, Err(Error::Cancelled)));
            assert!(available, "writer exhausted Tokio blocking pool");
            assert_eq!(d.path().read_dir().unwrap().count(), 0);
        });
}

#[tokio::test]
async fn head_redirect_and_metadata() {
    let s = Server::start(false).await;
    let dir = tempdir().unwrap();
    let mut opt = options();
    opt.expected_sha256 = Some(Sha256::digest(DATA).into());
    let got = run(task(&format!("{}/redirect", s.base), dir.path()), opt)
        .await
        .unwrap();
    assert_eq!(got.path, dir.path().join("safe file.bin"));
    assert_eq!(got.metadata.final_url.path(), "/normal");
    assert_eq!(got.metadata.ranges, RangeSupport::Advertised);
    assert_eq!(got.metadata.length, Some(DATA.len() as u64));
    assert_eq!(got.metadata.etag.as_deref(), Some("\"v1\""));
    assert_eq!(
        got.metadata.last_modified.as_deref(),
        Some("Wed, 21 Oct 2015 07:28:00 GMT")
    );
    assert_eq!(
        got.metadata.content_type.as_deref(),
        Some("application/octet-stream")
    );
    assert_eq!(got.progress.eta_seconds, Some(0.));
    let requests = s.requests.lock().unwrap();
    assert_eq!(requests.len(), 4);
    assert!(
        requests
            .iter()
            .all(|r| r.contains("accept-encoding: identity") && !r.contains("range:"))
    );
}

#[tokio::test]
async fn range_fallback_and_ignored_range_do_not_duplicate() {
    for (path, count, ranges) in [
        ("range", 3, RangeSupport::Confirmed),
        ("ignored", 2, RangeSupport::Unsupported),
    ] {
        let s = Server::start(false).await;
        let dir = tempdir().unwrap();
        let r = run(
            task(&format!("{}/{path}", s.base), &dir.path().join("explicit")),
            options(),
        )
        .await
        .unwrap();
        assert_eq!(r.metadata.ranges, ranges);
        assert_eq!(r.sha256, <[u8; 32]>::from(Sha256::digest(DATA)));
        let seen = s.requests.lock().unwrap();
        assert_eq!(seen.len(), count);
        assert!(seen[1].contains("range: bytes=0-0"));
    }
}

#[tokio::test]
async fn unknown_length_raw_encoding_and_empty() {
    let s = Server::start(false).await;
    // A body labelled gzip that is not gzip was once saved as sent; now
    // it is expanded (ADR-031) and fails integrity, leaving no file.
    let dir = tempdir().unwrap();
    let encoded = run(task(&format!("{}/encoded", s.base), dir.path()), options()).await;
    assert!(
        matches!(encoded, Err(Error::Integrity)),
        "{:?}",
        encoded.err()
    );
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
    for path in ["chunked", "unknown", "empty", "traversal"] {
        let dir = tempdir().unwrap();
        let r = run(task(&format!("{}/{path}", s.base), dir.path()), options())
            .await
            .unwrap();
        let expected = if path == "empty" { &[][..] } else { DATA };
        assert_eq!(Sha256::digest(expected).as_slice(), r.sha256);
        if matches!(path, "unknown" | "chunked") {
            assert_eq!(r.metadata.length, None);
            assert_eq!(r.progress.eta_seconds, None);
        }
        if path == "traversal" {
            assert_eq!(r.path, dir.path().join("traversal"))
        }
    }
}

#[tokio::test]
async fn https_trust_and_hostname_verification() {
    let s = Server::start(true).await;
    let dir = tempdir().unwrap();
    let path = dir.path().join("secure.bin");
    let url = format!("{}/normal", s.base);
    assert!(matches!(
        run(task(&url, &path), options()).await,
        Err(Error::Network(_))
    ));
    assert!(!path.exists());
    let trusted = || TransferOptions {
        additional_ca_pem: s.pem.clone(),
        ..options()
    };
    assert!(matches!(
        run(
            task(&url.replace("localhost", "127.0.0.1"), &path),
            trusted()
        )
        .await,
        Err(Error::Network(_))
    ));
    assert!(!path.exists());
    assert!(matches!(
        run(task(&format!("{}/downgrade", s.base), &path), trusted()).await,
        Err(Error::InvalidResponse(_))
    ));
    let r = run(task(&url, &path), trusted()).await.unwrap();
    assert_eq!(Sha256::digest(DATA).as_slice(), r.sha256);
}

#[tokio::test]
async fn rejects_bad_http_without_publishing() {
    for path in [
        "missing",
        "limit",
        "error",
        "loop",
        "partial",
        "changed",
        "invalid-range",
        "interrupted",
        "broken-chunk",
        "bad-length",
        "bad-location",
    ] {
        let s = Server::start(false).await;
        let dir = tempdir().unwrap();
        let err = run(
            task(&format!("{}/{path}", s.base), &dir.path().join("out")),
            options(),
        )
        .await
        .err()
        .unwrap();
        match path {
            "missing" => assert_eq!(err, Error::Http(404)),
            "error" => assert_eq!(err, Error::Http(503)),
            "bad-location" => assert_eq!(err, Error::InvalidSource),
            "limit" => {
                assert_eq!(err, Error::Http(429));
                assert_eq!(s.requests.lock().unwrap().len(), 1)
            }
            "loop" => {
                assert_eq!(err, Error::RedirectLimit);
                assert_eq!(s.requests.lock().unwrap().len(), 3)
            }
            "interrupted" | "broken-chunk" => {
                assert!(matches!(
                    err,
                    Error::Network(_) | Error::InvalidResponse(_) | Error::Interrupted
                ))
            }
            _ => assert!(matches!(err, Error::InvalidResponse(_)), "{err:?}"),
        }
        assert_eq!(dir.path().read_dir().unwrap().count(), 0, "{path}");
    }
}

#[tokio::test]
async fn no_clobber_bad_digest_and_missing_directory() {
    let s = Server::start(false).await;
    let dir = tempdir().unwrap();
    let path = dir.path().join("existing");
    let url = format!("{}/normal", s.base);
    let mut opt = options();
    opt.expected_sha256 = Some([0; 32]);
    assert!(matches!(
        run(task(&url, &path), opt).await,
        Err(Error::Integrity)
    ));
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
    assert!(matches!(
        run(task(&url, &path.join("file")), options()).await,
        Err(Error::Disk(..))
    ));
    tokio::fs::write(&path, b"preserve").await.unwrap();
    assert!(matches!(
        run(task(&url, &path), options()).await,
        Err(Error::Disk(..))
    ));
    assert_eq!(tokio::fs::read(path).await.unwrap(), b"preserve");
}

#[tokio::test]
async fn timeouts_in_headers_and_body() {
    for path in ["stall", "slow"] {
        let s = Server::start(false).await;
        let dir = tempdir().unwrap();
        let t = DownloadTask::new(
            NonZeroU64::MIN,
            &format!("{}/{path}", s.base),
            dir.path().join("out"),
            config(250),
        )
        .unwrap();
        let result = run(t, options()).await;
        assert!(
            matches!(result, Err(Error::Timeout(_))),
            "{:?}",
            result.err()
        );
        assert_eq!(dir.path().read_dir().unwrap().count(), 0);
    }
}

#[tokio::test]
async fn cancel_in_flight_and_enforce_single_flight() {
    let s = Server::start(false).await;
    let dir = tempdir().unwrap();
    let path = dir.path().join("file");
    let url = format!("{}/slow", s.base);
    let token = CancellationToken::new();
    let engine = Engine::default();
    let mut t = task(&url, &path);
    let (tx, mut rx) = watch::channel(None);
    let transfer = engine.download(&mut t, options(), token.clone(), tx);
    let cancel = async {
        rx.wait_for(|v| v.is_some_and(|p| p.bytes.written() > 0))
            .await
            .unwrap();
        assert!(!path.exists());
        let temp = dir
            .path()
            .read_dir()
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(temp.extension().unwrap(), "part");
        assert!(matches!(
            engine
                .download(
                    &mut task(&url, &path),
                    options(),
                    CancellationToken::new(),
                    watch::channel(None).0
                )
                .await,
            Err(Error::Busy)
        ));
        token.cancel();
    };
    let (result, _) = tokio::time::timeout(Duration::from_secs(2), async {
        tokio::join!(transfer, cancel)
    })
    .await
    .unwrap();
    assert!(matches!(result, Err(Error::Cancelled)));
    assert_eq!(t.status(), DownloadStatus::Cancelled);
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
}

#[tokio::test]
async fn measured_progress_is_monotonic() {
    let s = Server::start(false).await;
    let dir = tempdir().unwrap();
    let mut t = task(&format!("{}/paced", s.base), &dir.path().join("out"));
    let (tx, mut rx) = watch::channel(None);
    let engine = Engine::default();
    let transfer = engine.download(&mut t, options(), CancellationToken::new(), tx);
    let watch = async {
        let mut bytes = 0;
        let mut intermediate = false;
        while rx.changed().await.is_ok() {
            let sample = rx.borrow_and_update().unwrap();
            assert!(sample.bytes.written() >= bytes);
            bytes = sample.bytes.written();
            if bytes > 0 && bytes < 1048576 {
                intermediate = true;
                let rate = sample.bytes_per_second.unwrap();
                assert!(rate > 0.);
                assert_eq!(sample.eta_seconds, Some((1048576 - bytes) as f64 / rate));
            }
        }
        assert!(intermediate);
        assert_eq!(bytes, 1048576);
    };
    let (result, _) = tokio::join!(transfer, watch);
    assert_eq!(result.unwrap().progress.bytes.written(), 1048576);
}

#[tokio::test]
async fn cancel_before_headers() {
    let s = Server::start(false).await;
    let dir = tempdir().unwrap();
    let mut t = task(&format!("{}/stall", s.base), &dir.path().join("out"));
    let engine = Engine::default();
    let token = CancellationToken::new();
    let cancel = async {
        while s.requests.lock().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await
        }
        token.cancel();
    };
    let (result, _) = tokio::time::timeout(Duration::from_secs(1), async {
        tokio::join!(
            engine.download(&mut t, options(), token.clone(), watch::channel(None).0),
            cancel
        )
    })
    .await
    .unwrap();
    assert!(matches!(result, Err(Error::Cancelled)));
    assert_eq!(t.status(), DownloadStatus::Cancelled);
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
}

#[tokio::test]
async fn stalled_tls_handshake_uses_connect_deadline() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("https://{}/test", listener.local_addr().unwrap());
    let dir = tempdir().unwrap();
    let mut config = config(5000);
    config.network = NetworkConfig::new(
        Duration::from_millis(200),
        Duration::from_secs(5),
        NonZeroU16::MIN,
        NonZeroU16::MIN,
    )
    .unwrap();
    let t = DownloadTask::new(NonZeroU64::MIN, &url, dir.path().join("out"), config).unwrap();
    let result = tokio::time::timeout(Duration::from_secs(2), run(t, options()))
        .await
        .unwrap();
    assert!(
        matches!(result, Err(Error::Timeout(_))),
        "{:?}",
        result.err()
    );
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
}

#[tokio::test]
async fn destination_created_during_download_survives() {
    let s = Server::start(false).await;
    let dir = tempdir().unwrap();
    let path = dir.path().join("out");
    let mut t = task(&format!("{}/paced", s.base), &path);
    let engine = Engine::default();
    let (tx, mut rx) = watch::channel(None::<download_engine::Progress>);
    let collision = async {
        rx.wait_for(|v| v.is_some_and(|p| p.bytes.written() > 0))
            .await
            .unwrap();
        tokio::fs::write(&path, b"other writer").await.unwrap();
    };
    let (result, _) = tokio::join!(
        engine.download(&mut t, options(), CancellationToken::new(), tx),
        collision
    );
    assert!(matches!(result, Err(Error::Disk("publish", _))));
    assert_eq!(tokio::fs::read(path).await.unwrap(), b"other writer");
    assert_eq!(dir.path().read_dir().unwrap().count(), 1);
}

fn retrying(idle_ms: u64) -> DownloadConfig {
    DownloadConfig {
        max_retries: 2,
        ..config(idle_ms)
    }
}

#[tokio::test]
async fn a_stalled_stream_without_validators_starts_over() {
    let s = Server::start(false).await;
    let dir = tempdir().unwrap();
    let path = dir.path().join("out");
    let t = DownloadTask::new(
        NonZeroU64::MIN,
        &format!("{}/flaky", s.base),
        path.clone(),
        retrying(300),
    )
    .unwrap();
    run(t, options()).await.unwrap();
    // Never spliced: the second, full response wrote every byte.
    assert_eq!(tokio::fs::read(&path).await.unwrap(), DATA);
    let gets = s
        .requests
        .lock()
        .unwrap()
        .iter()
        .filter(|h| h.starts_with("get /flaky "))
        .count();
    assert!(gets >= 2, "restarted with a fresh GET");
}

#[tokio::test]
async fn a_restart_that_finds_another_file_stops() {
    let s = Server::start(false).await;
    let dir = tempdir().unwrap();
    let t = DownloadTask::new(
        NonZeroU64::MIN,
        &format!("{}/flaky-changed", s.base),
        dir.path().join("out"),
        retrying(300),
    )
    .unwrap();
    assert!(matches!(
        run(t, options()).await,
        Err(Error::RepresentationChanged)
    ));
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
}
