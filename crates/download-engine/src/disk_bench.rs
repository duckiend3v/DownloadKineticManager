//! Windows-only release experiments. Run one sample per process.
use super::*;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Seek, SeekFrom, Write},
    num::NonZeroU16,
    os::windows::fs::FileExt,
    sync::Arc,
    time::Duration,
};
use tokio::{sync::watch, task::JoinSet};

#[tokio::test]
async fn review_drop_before_commit_stops_writer() {
    drop_during_write(DownloadStatus::Cancelled).await;
}

#[tokio::test]
async fn review_drop_after_commit_preserves_status() {
    drop_during_write(DownloadStatus::Completed).await;
}

#[tokio::test]
async fn review_drop_after_collision_preserves_failure() {
    drop_during_write(DownloadStatus::Failed).await;
}

async fn drop_during_write(expected: DownloadStatus) {
    let dir = tempfile::tempdir().unwrap();
    let origin = origin::Origin::new("normal", 4096).await;
    let mut task = DownloadTask::new(
        NonZeroU64::MIN,
        &origin.url,
        dir.path().join("dropped.bin"),
        DownloadConfig {
            max_segments: NonZeroU16::MIN,
            ..Default::default()
        },
    )
    .unwrap();
    let engine = Engine::default()
        .with_disk(DiskConfig {
            delay: Duration::from_millis(250),
            ..Default::default()
        })
        .unwrap();
    let caller = CancellationToken::new();
    let monitor = task.monitor();
    let (tx, mut rx) = watch::channel(None);
    {
        let transfer = engine.download(
            &mut task,
            TransferOptions {
                max_redirects: 1,
                expected_sha256: None,
                additional_ca_pem: None,
                profile: Default::default(),
                speed_limit: Default::default(),
            },
            caller.clone(),
            tx,
        );
        tokio::pin!(transfer);
        tokio::select! {
            _=&mut transfer=>panic!("expected an outstanding write"),
            _=async{
                rx.changed().await.unwrap();
                while monitor.snapshot().active_requests>0 {tokio::task::yield_now().await;}
            }=>{}
        }
        if expected == DownloadStatus::Failed {
            tokio::fs::write(dir.path().join("dropped.bin"), b"other")
                .await
                .unwrap();
        }
        if expected != DownloadStatus::Cancelled {
            // Deliberately do not poll the transfer again after queuing Finish.
            tokio::time::timeout(Duration::from_secs(3), async {
                while rx.changed().await.is_ok() {}
            })
            .await
            .unwrap();
        }
    }
    assert_eq!(task.status(), expected);
    assert!(!caller.is_cancelled());
    if expected == DownloadStatus::Failed {
        assert_eq!(tokio::fs::read(task.destination()).await.unwrap(), b"other");
        assert_eq!(dir.path().read_dir().unwrap().count(), 1);
        return;
    }
    if expected == DownloadStatus::Completed {
        assert_eq!(
            tokio::fs::read(task.destination()).await.unwrap(),
            &origin::pattern()[..4096]
        );
        return;
    }
    tokio::time::timeout(Duration::from_secs(3), async {
        while rx.changed().await.is_ok() {}
    })
    .await
    .unwrap();
    assert_eq!(
        dir.path().read_dir().unwrap().count(),
        0,
        "abandoned download published"
    );
}

#[tokio::test]
async fn full_queue_shutdown_preserves_cause_and_cleans_up() {
    for fail_after in [Some(1), None] {
        let dir = tempfile::tempdir().unwrap();
        let origin = origin::Origin::new("normal", 16 * 1024 * 1024).await;
        let token = CancellationToken::new();
        let mut task = DownloadTask::new(
            NonZeroU64::MIN,
            &origin.url,
            dir.path().join("out.bin"),
            DownloadConfig::default(),
        )
        .unwrap();
        let mut cfg = DiskConfig {
            block_bytes: 65536,
            delay: Duration::from_millis(35),
            fail_after,
            ..Default::default()
        };
        cfg.memory_bytes = 5 * cfg.block_bytes;
        let engine = Engine::default().with_disk(cfg).unwrap();
        let (tx, mut rx) = watch::channel(None);
        let transfer = engine.download(
            &mut task,
            TransferOptions {
                max_redirects: 1,
                expected_sha256: None,
                additional_ca_pem: None,
                profile: Default::default(),
                speed_limit: Default::default(),
            },
            token.clone(),
            tx,
        );
        let trigger = async {
            if fail_after.is_none() {
                rx.wait_for(|p| p.is_some_and(|p| p.bytes.written() > 0))
                    .await
                    .unwrap();
                token.cancel();
            }
        };
        let (result, ()) = tokio::time::timeout(Duration::from_secs(4), async {
            tokio::join!(transfer, trigger)
        })
        .await
        .unwrap();
        if fail_after.is_some() {
            assert!(matches!(
                result,
                Err(DownloadError::Disk(
                    "write",
                    std::io::ErrorKind::StorageFull
                ))
            ));
            assert!(!token.is_cancelled());
            assert_eq!(rx.borrow().unwrap().bytes.written(), 65536);
        } else {
            assert!(matches!(result, Err(DownloadError::Cancelled)));
        }
        assert_eq!(task.monitor().snapshot().active_requests, 0);
        assert_eq!(dir.path().read_dir().unwrap().count(), 0);
    }
}

fn verify(path: &Path, len: u64, expected: [u8; 32]) {
    let mut h = Sha256::new();
    assert_eq!(
        std::io::copy(&mut File::open(path).unwrap(), &mut h).unwrap(),
        len
    );
    assert_eq!(<[u8; 32]>::from(h.finalize()), expected);
}

#[test]
#[ignore = "Run with benchmarks/disk.ps1"]
fn sample() {
    let mode = std::env::var("VDM_CASE").unwrap();
    let kib: usize = std::env::var("VDM_KIB").unwrap().parse().unwrap();
    let dir = tempfile::tempdir_in(".").unwrap();
    if matches!(mode.as_str(), "direct" | "queued") {
        sink(dir.path(), mode == "direct", kib * 1024);
        return;
    }
    let jobs = if mode == "multi" { 4 } else { 1 };
    let len = match mode.as_str() {
        "large" => 1024,
        "slow" => 64,
        "multi" => 32,
        _ => 128,
    } * 1024
        * 1024u64
        + 7;
    let data = origin::pattern();
    let mut hash = Sha256::new();
    for _ in 0..len / data.len() as u64 {
        hash.update(&data);
    }
    hash.update(&data[..len as usize % data.len()]);
    let expected: [u8; 32] = hash.finalize().into();
    let config = DiskConfig {
        block_bytes: kib * 1024,
        preallocate: mode == "reserve",
        delay: if mode == "slow" {
            Duration::from_millis(2)
        } else {
            Duration::ZERO
        },
        fresh: mode == "fresh",
        bypass: mode == "bypass",
        ..Default::default()
    };
    let engine = Arc::new(
        Engine::default()
            .with_connections(ConnectionManager::default(), NonZeroU16::new(jobs).unwrap())
            .with_disk(config)
            .unwrap(),
    );
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap();
    let (receipts, elapsed) = rt.block_on(async {
        let origin = origin::Origin::new("normal", len).await;
        let mut tasks = JoinSet::new();
        let start = Instant::now();
        for id in 1..=jobs {
            let engine = engine.clone();
            let mut task = DownloadTask::new(
                NonZeroU64::new(id.into()).unwrap(),
                &origin.url,
                dir.path().join(format!("{id}.bin")),
                DownloadConfig {
                    max_segments: NonZeroU16::new(if mode == "serial" { 1 } else { 4 }).unwrap(),
                    ..Default::default()
                },
            )
            .unwrap();
            tasks.spawn(async move {
                let opt = TransferOptions {
                    max_redirects: 1,
                    expected_sha256: Some(expected),
                    additional_ca_pem: None,
                    profile: Default::default(),
                    speed_limit: Default::default(),
                };
                tokio::time::timeout(
                    Duration::from_secs(60),
                    engine.download(
                        &mut task,
                        opt,
                        CancellationToken::new(),
                        watch::channel(None).0,
                    ),
                )
                .await
                .unwrap()
                .unwrap()
            });
        }
        let mut results = Vec::new();
        while let Some(r) = tasks.join_next().await {
            results.push(r.unwrap())
        }
        assert!(
            origin.stats.peak.load(std::sync::atomic::Ordering::Relaxed) > 0 || mode == "serial"
        );
        (results, start.elapsed())
    });
    let mut totals = DiskStats::default();
    for r in receipts {
        verify(&r.path, len, expected);
        assert_eq!(r.retries, 0);
        let s = r.disk;
        totals.writes += s.writes;
        totals.write_time += s.write_time;
        totals.sync_time += s.sync_time;
        totals.assembly_allocations += s.assembly_allocations;
        totals.copied_bytes += s.copied_bytes;
        totals.queue_stalls += s.queue_stalls;
    }
    if mode == "slow" {
        assert!(totals.queue_stalls > 0);
    }
    report(len * u64::from(jobs), elapsed, totals);
}

fn report(bytes: u64, elapsed: Duration, s: DiskStats) {
    println!(
        "SAMPLE {}",
        serde_json::json!({
            "bytes":bytes,"seconds":elapsed.as_secs_f64(),"mibps":bytes as f64/1048576./elapsed.as_secs_f64(),
            "writes":s.writes,"mean_us":s.write_time.as_secs_f64()*1e6/s.writes as f64,
            "sync_ms":s.sync_time.as_secs_f64()*1000.,"allocations":s.assembly_allocations,
            "copied":s.copied_bytes,"stalls":s.queue_stalls,"verified":true
        })
    );
}

// Isolate the storage strategy using the same four fixed producers, offset
// schedule, preallocation, immutable fixture blocks and final sync.
fn sink(dir: &Path, direct: bool, size: usize) {
    let len = 128 * 1024 * 1024;
    let path = dir.join("sink.bin");
    let file = File::create(&path).unwrap();
    fs2::FileExt::allocate(&file, len as u64).unwrap();
    let chunks: Vec<_> = (0..len / size)
        .map(|i| {
            let mut data = vec![i as u8; size];
            data[..8].copy_from_slice(&(i as u64).to_le_bytes());
            data
        })
        .collect();
    let mut h = Sha256::new();
    for b in &chunks {
        h.update(b)
    }
    let start = Instant::now();
    let latency = std::thread::scope(|scope| {
        let (tx, rx) = std::sync::mpsc::sync_channel::<usize>(2);
        let mut producers = Vec::new();
        for slot in 0..4 {
            let (file, chunks, tx) = (&file, &chunks, tx.clone());
            producers.push(scope.spawn(move || {
                let mut latency = Duration::ZERO;
                for i in (slot..chunks.len()).step_by(4) {
                    if direct {
                        let t = Instant::now();
                        let mut n = 0;
                        while n < size {
                            let written = file
                                .seek_write(&chunks[i][n..], (i * size + n) as u64)
                                .unwrap();
                            assert!(written > 0);
                            n += written;
                        }
                        latency += t.elapsed();
                    } else {
                        tx.send(i).unwrap();
                    }
                }
                latency
            }))
        }
        drop(tx);
        let mut writer = &file;
        let mut total = Duration::ZERO;
        for i in rx {
            let t = Instant::now();
            writer.seek(SeekFrom::Start((i * size) as u64)).unwrap();
            writer.write_all(&chunks[i]).unwrap();
            total += t.elapsed();
        }
        for p in producers {
            total += p.join().unwrap();
        }
        total
    });
    let sync = Instant::now();
    file.sync_all().unwrap();
    let sync_time = sync.elapsed();
    let elapsed = start.elapsed();
    drop(file);
    verify(&path, len as u64, h.finalize().into());
    report(
        len as u64,
        elapsed,
        DiskStats {
            writes: chunks.len() as u64,
            write_time: latency,
            sync_time,
            ..Default::default()
        },
    );
}
