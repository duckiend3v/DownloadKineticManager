//! Global and per-task speed limits measured against a local server.
use download_engine::{CancellationToken, DownloadTask, Engine, SpeedLimit, TransferOptions};
use shared_types::{DownloadConfig, NetworkConfig};
use std::{
    num::{NonZeroU16, NonZeroU64},
    time::{Duration, Instant},
};
use tempfile::tempdir;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::watch,
};

const SIZE: usize = 1024 * 1024;
const LONG: usize = 5 * 1024 * 1024;

/// Serves SIZE bytes of zeros without range support.
async fn server() -> String {
    server_of(SIZE).await
}

async fn server_of(size: usize) -> String {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            tokio::spawn(async move {
                let mut req = Vec::new();
                while !req.ends_with(b"\r\n\r\n") {
                    let Ok(b) = s.read_u8().await else { return };
                    req.push(b);
                }
                let head = req.starts_with(b"HEAD");
                let _ = s
                    .write_all(format!("HTTP/1.1 200 OK\r\nAccept-Ranges: none\r\nContent-Length: {size}\r\n\r\n").as_bytes())
                    .await;
                if !head {
                    let _ = s.write_all(&vec![0u8; size]).await;
                }
            });
        }
    });
    format!("http://{addr}/file.bin")
}

async fn timed(engine: Engine, task_limit: SpeedLimit) -> Duration {
    timed_url(engine, task_limit, server().await, SIZE).await
}

async fn timed_url(engine: Engine, task_limit: SpeedLimit, url: String, size: usize) -> Duration {
    let dir = tempdir().unwrap();
    let path = dir.path().join("out.bin");
    let t = Duration::from_secs(5);
    let cfg = DownloadConfig {
        max_segments: NonZeroU16::MIN,
        max_retries: 0,
        network: NetworkConfig::new(t, t, NonZeroU16::MIN, NonZeroU16::MIN).unwrap(),
    };
    let mut task = DownloadTask::new(NonZeroU64::MIN, &url, path.clone(), cfg).unwrap();
    let (tx, _rx) = watch::channel(None);
    let opts = TransferOptions {
        max_redirects: 0,
        speed_limit: task_limit,
        ..Default::default()
    };
    let start = Instant::now();
    engine
        .download(&mut task, opts, CancellationToken::new(), tx)
        .await
        .unwrap();
    assert_eq!(std::fs::metadata(&path).unwrap().len(), size as u64);
    start.elapsed()
}

#[tokio::test]
async fn per_task_limit_holds_within_ten_percent() {
    // 1 MiB at 512 KiB/s = 2 s; the first 250 ms of burst is free.
    let took = timed(Engine::default(), SpeedLimit::new(512 * 1024).unwrap()).await;
    assert!(
        took >= Duration::from_millis(1575) && took <= Duration::from_millis(2400),
        "{took:?}"
    );
}

#[tokio::test]
async fn global_limit_applies_and_unlimited_is_fast() {
    let global = SpeedLimit::new(512 * 1024).unwrap();
    let took = timed(
        Engine::default().with_speed_limit(global.clone()),
        SpeedLimit::default(),
    )
    .await;
    assert!(took >= Duration::from_millis(1575), "{took:?}");
    global.set(0).unwrap();
    let took = timed(
        Engine::default().with_speed_limit(global),
        SpeedLimit::default(),
    )
    .await;
    assert!(took < Duration::from_millis(1000), "{took:?}");
}

/// Acceptance D1: the average rate over a 10 s transfer is within 10 %.
#[tokio::test]
async fn ten_second_transfer_holds_the_limit_within_ten_percent() {
    let limit = 512 * 1024;
    let url = server_of(LONG).await;
    let took = timed_url(
        Engine::default(),
        SpeedLimit::new(limit).unwrap(),
        url,
        LONG,
    )
    .await;
    let rate = LONG as f64 / took.as_secs_f64();
    let err = (rate - limit as f64).abs() / limit as f64;
    println!(
        "{{\"limitBps\":{limit},\"measuredBps\":{rate:.0},\"seconds\":{:.3},\"error\":{err:.4}}}",
        took.as_secs_f64()
    );
    assert!(
        err <= 0.10,
        "rate {rate:.0} B/s vs {limit} B/s ({:.1} %)",
        err * 100.0
    );
}
