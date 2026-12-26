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

/// Serves SIZE bytes of zeros without range support.
async fn server() -> String {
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
                    .write_all(format!("HTTP/1.1 200 OK\r\nAccept-Ranges: none\r\nContent-Length: {SIZE}\r\n\r\n").as_bytes())
                    .await;
                if !head {
                    let _ = s.write_all(&vec![0u8; SIZE]).await;
                }
            });
        }
    });
    format!("http://{addr}/file.bin")
}

async fn timed(engine: Engine, task_limit: SpeedLimit) -> Duration {
    let url = server().await;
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
    assert_eq!(std::fs::metadata(&path).unwrap().len(), SIZE as u64);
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
