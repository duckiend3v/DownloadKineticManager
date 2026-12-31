#[path = "ranges/origin.rs"]
mod origin;
use download_engine::{
    CancellationToken, DownloadTask, DynamicConfig, Engine, Progress, Receipt, TransferOptions,
};
use origin::Origin;
use sha2::{Digest, Sha256};
use shared_types::{DownloadConfig, DownloadError as Error, DownloadStatus, NetworkConfig};
use std::{
    num::{NonZeroU16, NonZeroU64},
    path::Path,
    sync::atomic::Ordering::SeqCst,
    time::Duration,
};
use tempfile::tempdir;
use tokio::{sync::watch, time::timeout};

fn task(server: &Origin, path: &Path, count: u16, limit: u16) -> DownloadTask {
    let limit = NonZeroU16::new(limit).unwrap();
    let wait = Duration::from_secs(10);
    DownloadTask::new(
        NonZeroU64::MIN,
        &server.url,
        path.join("result.bin"),
        DownloadConfig {
            network: NetworkConfig::new(wait, wait, limit, limit).unwrap(),
            max_segments: NonZeroU16::new(count).unwrap(),
            max_retries: 1,
        },
    )
    .unwrap()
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
async fn download(s: &Origin, len: u64, count: u16, limit: u16) -> Result<Receipt, Error> {
    run_with_engine(s, len, count, limit, Engine::default()).await
}
async fn run_with_engine(
    s: &Origin,
    len: u64,
    count: u16,
    limit: u16,
    engine: Engine,
) -> Result<Receipt, Error> {
    let dir = tempdir().unwrap();
    let mut t = task(s, dir.path(), count, limit);
    let digest = tokio::task::spawn_blocking(move || {
        let pattern = origin::pattern();
        let mut hasher = Sha256::new();
        let mut remaining = len;
        while remaining > 0 {
            let n = remaining.min(pattern.len() as u64);
            hasher.update(&pattern[..n as usize]);
            remaining -= n;
        }
        <[u8; 32]>::from(hasher.finalize())
    })
    .await
    .unwrap();
    let mut opt = options();
    opt.expected_sha256 = Some(digest);
    let (tx, mut rx) = watch::channel(None::<Progress>);
    let transfer = engine.download(&mut t, opt, CancellationToken::new(), tx);
    let monitor = async {
        let mut last = 0;
        while rx.changed().await.is_ok() {
            let p = rx.borrow_and_update().unwrap();
            let now = p.bytes.written();
            assert!(now <= len);
            assert_eq!(p.bytes.total(), Some(len));
            if s.stats.full.load(SeqCst) == 0 && now != 0 {
                assert!(now >= last)
            }
            last = now;
        }
        last
    };
    let (out, written) = timeout(Duration::from_secs(180), async {
        tokio::join!(transfer, monitor)
    })
    .await
    .unwrap();
    if let Ok(receipt) = &out {
        assert_eq!(t.status(), DownloadStatus::Completed);
        assert_eq!(receipt.sha256, digest);
        assert_eq!(receipt.progress.bytes.written(), len);
        assert_eq!(written, len);
        assert_eq!(t.retries(), receipt.retries);
        let path = receipt.path.clone();
        let verified = tokio::task::spawn_blocking(move || {
            let mut file = std::fs::File::open(path).unwrap();
            let mut hash = Sha256::new();
            assert_eq!(std::io::copy(&mut file, &mut hash).unwrap(), len);
            <[u8; 32]>::from(hash.finalize())
        })
        .await
        .unwrap();
        assert_eq!(verified, digest);
    } else {
        assert_eq!(t.status(), DownloadStatus::Failed);
        assert_eq!(dir.path().read_dir().unwrap().count(), 0);
    }
    out
}

#[tokio::test]
async fn review_dynamic_budget_uses_actual_pool_size() {
    let len = 524301;
    let s = Origin::new("normal", len).await;
    let engine = Engine::default().with_dynamic(DynamicConfig::default());
    let receipt = run_with_engine(&s, len, 8, 8, engine).await.unwrap();
    assert_eq!(receipt.workers, 1);
    assert_eq!(
        receipt.disk.reserved_bytes,
        4 * download_engine::DiskConfig::default().block_bytes
    );
}

#[tokio::test]
async fn preallocated_restart_overwrites_the_entire_object() {
    let len = 3 * 1024 * 1024 + 17;
    let s = Origin::new("late", len).await;
    let engine = Engine::default()
        .with_disk(download_engine::DiskConfig {
            preallocate: true,
            ..Default::default()
        })
        .unwrap();
    let receipt = run_with_engine(&s, len, 4, 4, engine).await.unwrap();
    assert_eq!(receipt.disk.preallocated_bytes, len);
    assert_eq!(receipt.workers, 1);
    assert_eq!(s.stats.full.load(SeqCst), 1);
}

#[tokio::test]
async fn budget_caps_active_producers_and_preserves_hashes() {
    for kib in [64, 128, 256, 512, 1024] {
        let len = 5 * 1024 * 1024 + 53;
        let s = Origin::new("normal", len).await;
        let size = kib * 1024;
        let config = download_engine::DiskConfig {
            block_bytes: size,
            memory_bytes: size * 5,
            preallocate: kib != 512,
        };
        let engine = Engine::default()
            .with_disk(config)
            .unwrap()
            .with_dynamic(DynamicConfig::default());
        let r = run_with_engine(&s, len, 8, 8, engine).await.unwrap();
        assert_eq!(r.workers, 2);
        assert_eq!(r.disk.reserved_bytes, size * 5);
        assert_eq!(
            r.disk.preallocated_bytes,
            if config.preallocate { len } else { 0 }
        );
        assert!(r.disk.writes >= len.div_ceil(size as u64));
        assert!(r.disk.copied_bytes <= len);
    }
}

#[tokio::test]
async fn review_dynamic_planning_respects_manager_capacity() {
    let len = 6 * 1024 * 1024 + 7;
    let s = Origin::new("normal", len).await;
    let one = NonZeroU16::MIN;
    let manager = download_engine::ConnectionManager::new(one, one).unwrap();
    let engine = Engine::default()
        .with_dynamic(DynamicConfig::default())
        .with_connections(manager, one);
    let r = run_with_engine(&s, len, 8, 8, engine).await.unwrap();
    assert_eq!(r.workers, 1);
    assert_eq!(s.stats.intervals.lock().unwrap().len(), 0);
    assert_eq!(s.stats.full.load(SeqCst), 1);
}

#[tokio::test]
async fn review_adaptive_admission_and_dynamic_handoff() {
    let len = 6 * 1024 * 1024 + 7;
    let s = Origin::new("steal", len).await;
    let dir = tempdir().unwrap();
    let mut t = DownloadTask::new(
        NonZeroU64::MIN,
        &s.url,
        dir.path().join("combined.bin"),
        DownloadConfig {
            max_segments: NonZeroU16::new(2).unwrap(),
            ..Default::default()
        },
    )
    .unwrap();
    let engine = Engine::default().with_dynamic(DynamicConfig::default());
    let out = timeout(
        Duration::from_secs(8),
        engine.download(
            &mut t,
            options(),
            CancellationToken::new(),
            watch::channel(None).0,
        ),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(out.schedule.splits, 1);
    let m = t.monitor().snapshot();
    assert_eq!(
        (m.active_workers, m.active_requests, m.peak_workers),
        (0, 0, 2)
    );
    assert_eq!(out.progress.bytes.written(), len);
    tokio::task::spawn_blocking(move || {
        let pattern = origin::pattern();
        let file = std::fs::read(out.path).unwrap();
        assert_eq!(file.len() as u64, len);
        assert!(
            file.chunks(pattern.len())
                .all(|chunk| chunk == &pattern[..chunk.len()])
        );
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn uneven_sizes_and_all_worker_settings() {
    for workers in [1, 2, 4, 8, 16, 32, 64] {
        let len = 131071;
        let s = Origin::new("normal", len).await;
        let receipt = download(&s, len, workers, workers).await.unwrap();
        assert_eq!(receipt.workers, workers);
        if workers == 1 {
            assert_eq!(s.stats.probes.load(SeqCst), 0);
            continue;
        }
        assert_eq!(s.stats.probes.load(SeqCst), 1);
        let mut spans = s.stats.intervals.lock().unwrap().clone();
        spans.sort_unstable();
        assert_eq!(spans.len(), workers as usize);
        let mut pos = 0;
        for (start, end) in spans {
            assert_eq!(start, pos);
            pos = end;
        }
        assert_eq!(pos, len);
    }
}

#[tokio::test]
async fn tiny_file_and_per_origin_cap() {
    let s = Origin::new("normal", 7).await;
    let result = download(&s, 7, 64, 3).await.unwrap();
    assert_eq!(result.workers, 7);
    assert_eq!(s.stats.intervals.lock().unwrap().len(), 7);
    assert!((2..=3).contains(&s.stats.peak.load(SeqCst)));
}

#[tokio::test]
async fn ignores_advertisement_and_requires_strong_validator() {
    for mode in ["ignored", "weak", "absent", "probe416", "late"] {
        let len = 1048583;
        let s = Origin::new(mode, len).await;
        let result = download(&s, len, 4, 4).await.unwrap();
        assert_eq!(result.workers, 1, "{mode}");
        assert_eq!(s.stats.probes.load(SeqCst), 1);
        assert_eq!(s.stats.full.load(SeqCst), usize::from(mode != "ignored"));
        if mode != "late" {
            assert!(s.stats.intervals.lock().unwrap().is_empty())
        }
    }
}

#[tokio::test]
async fn bad_ranges_and_versions_never_publish() {
    for mode in [
        "wrong",
        "changed",
        "missing-tag",
        "encoded",
        "412",
        "416",
        "resized",
        "429",
    ] {
        let s = Origin::new(mode, 65537).await;
        let error = download(&s, 65537, 4, 4).await.err().unwrap();
        match mode {
            "wrong" => assert!(matches!(error, Error::InvalidResponse(_))),
            "416" => assert_eq!(error, Error::Http(416)),
            "429" => assert_eq!(error, Error::Http(429)),
            _ => assert_eq!(error, Error::RepresentationChanged, "{mode}"),
        }
        assert_eq!(s.stats.full.load(SeqCst), 0);
    }
}

#[tokio::test]
async fn interrupted_segment_requests_only_uncommitted_suffix() {
    let len = 2097155;
    let s = Origin::new("interrupt", len).await;
    let r = download(&s, len, 4, 4).await.unwrap();
    assert_eq!(r.retries, 1);
    let spans = s.stats.intervals.lock().unwrap();
    assert_eq!(spans.len(), 5);
    // The first 300000 bytes arrived before the cut and were all kept, so
    // the retry asks for exactly the rest of the segment.
    assert!(spans.contains(&(300000, 524289)), "{spans:?}");
}

#[tokio::test]
async fn exhausted_retry_budget_removes_partial() {
    let s = Origin::new("exhaust", 2097155).await;
    assert!(download(&s, 2097155, 4, 4).await.is_err());
    assert!(s.stats.intervals.lock().unwrap().len() <= 5);
}

#[tokio::test]
async fn changed_etag_on_retry_discards_previous_bytes() {
    let s = Origin::new("changed-retry", 2097155).await;
    assert!(matches!(
        download(&s, 2097155, 4, 4).await,
        Err(Error::RepresentationChanged)
    ));
    assert_eq!(s.stats.intervals.lock().unwrap().len(), 5);
    assert_eq!(s.stats.full.load(SeqCst), 0);
}

#[tokio::test]
async fn cancellation_stops_active_and_waiting_workers() {
    let s = Origin::new("stall", 1048576).await;
    let dir = tempdir().unwrap();
    let mut t = task(&s, dir.path(), 64, 4);
    let token = CancellationToken::new();
    let engine = Engine::default();
    let stop = async {
        while s.stats.active.load(SeqCst) < 4 {
            tokio::time::sleep(Duration::from_millis(5)).await
        }
        token.cancel();
    };
    let (result, _) = timeout(Duration::from_secs(2), async {
        tokio::join!(
            engine.download(&mut t, options(), token.clone(), watch::channel(None).0),
            stop
        )
    })
    .await
    .unwrap();
    assert!(matches!(result, Err(Error::Cancelled)));
    assert_eq!(s.stats.intervals.lock().unwrap().len(), 4);
    assert_eq!(t.status(), DownloadStatus::Cancelled);
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
}

#[tokio::test]
async fn handoff_preserves_validation_retry_and_fallback() {
    let len = 6 * 1024 * 1024 + 1;
    for mode in ["stealchanged", "steal429", "steal200", "stealretry"] {
        let s = Origin::new(mode, len).await;
        let result = run_with_engine(
            &s,
            len,
            8,
            2,
            Engine::default().with_dynamic(DynamicConfig::default()),
        )
        .await;
        assert!(s.stats.intervals.lock().unwrap().len() > 2);
        match mode {
            "stealchanged" => assert!(matches!(result, Err(Error::RepresentationChanged))),
            "steal429" => assert!(matches!(result, Err(Error::Http(429)))),
            "steal200" => {
                let out = result.unwrap();
                assert_eq!(out.workers, 1);
                assert_eq!(out.schedule.splits, 1);
            }
            _ => {
                let r = result.unwrap();
                assert_eq!(r.retries, 1);
                assert_eq!(r.schedule.splits, 1);
            }
        }
    }
}

#[tokio::test]
async fn multiple_slow_owners_obey_cooldown_and_budget() {
    let len = 12 * 1024 * 1024;
    for (max_splits, cooldown, expected) in [(2, 150, 2), (1, 0, 1), (2, 5000, 1), (0, 0, 0)] {
        let server = Origin::new("multiple", len).await;
        let config = DynamicConfig {
            max_splits,
            cooldown: Duration::from_millis(cooldown),
            ..Default::default()
        };
        let out = run_with_engine(&server, len, 4, 4, Engine::default().with_dynamic(config))
            .await
            .unwrap();
        assert_eq!(out.schedule.splits, expected);
        assert_eq!(
            server.stats.intervals.lock().unwrap().len(),
            4 + 2 * usize::from(expected)
        );
        if expected == 2 {
            assert!(out.schedule.tail >= Duration::from_millis(150));
        }
    }
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(8))]
    #[test]
    fn random_handoffs_preserve_bytes_and_progress(extra in 0u64..524288,minimum in 524288u64..1048576){
        tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap().block_on(async{
            let len=6*1024*1024+extra;
            let server=Origin::new("steal",len).await;
            let config=DynamicConfig{minimum_bytes:NonZeroU64::new(minimum).unwrap(),max_splits:1,..Default::default()};
            let out=run_with_engine(&server,len,8,2,Engine::default().with_dynamic(config)).await.unwrap();
            assert_eq!(out.schedule.splits,1);
            assert_eq!(out.workers,2);
            assert!(out.schedule.peak_imbalance_bytes>0);
            assert!(out.schedule.worker_idle>Duration::ZERO);
            let mut spans=server.stats.intervals.lock().unwrap().clone();
            assert_eq!(spans.len(),4);
            spans.sort_unstable();
            assert_eq!(spans[1].0,262144);
            assert_eq!(spans[1].1,spans[2].0);
            assert_eq!(spans[2].1,spans[3].0);
        });
    }
    #[test]
    fn cancellation_during_handoff(extra in 0u64..524288, delay in 0u64..25, after in 2usize..=4){
        tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap().block_on(async{
            let len=6*1024*1024+extra;
            let server=Origin::new("stealcancel",len).await;
            let dir=tempdir().unwrap();
            let mut t=task(&server,dir.path(),2,2);
            let token=CancellationToken::new();
            let engine=Engine::default().with_dynamic(DynamicConfig::default());
            let (tx,rx)=watch::channel(None);
            let stop=async{
                while server.stats.intervals.lock().unwrap().len()<after{
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
                tokio::time::sleep(Duration::from_millis(if after==2{40+delay}else{delay})).await;
                token.cancel();
            };
            let (out,_)=timeout(Duration::from_secs(4),async{
                tokio::join!(engine.download(&mut t,options(),token.clone(),tx),stop)
            }).await.unwrap();
            assert!(matches!(out,Err(Error::Cancelled)));
            assert_eq!(t.status(),DownloadStatus::Cancelled);
            assert!(rx.borrow().unwrap().bytes.written()<len);
            assert_eq!(dir.path().read_dir().unwrap().count(),0);
        });
    }
}

#[tokio::test]
#[ignore = "explicitly run in release mode with more than 4 GiB free"]
async fn large_real_file() {
    let len = (1u64 << 32) + 65539;
    let s = Origin::new("normal", len).await;
    let r = download(&s, len, 8, 8).await.unwrap();
    assert_eq!(r.workers, 8);
    assert!(
        s.stats
            .intervals
            .lock()
            .unwrap()
            .iter()
            .any(|&(_, end)| end == len)
    );
    println!(
        "verified bytes={len} sha256={:x}",
        sha2::digest::Output::<Sha256>::from(r.sha256)
    );
}

#[tokio::test]
async fn an_old_last_modified_without_etag_splits_into_segments() {
    let len = 4 * 1024 * 1024 + 11;
    let s = Origin::new("dated", len).await;
    let result = download(&s, len, 4, 4).await.unwrap();
    assert!(result.workers > 1, "workers {}", result.workers);
    assert!(s.stats.intervals.lock().unwrap().len() > 1);
    assert_eq!(s.stats.full.load(SeqCst), 0);
}

#[tokio::test]
async fn a_just_modified_file_without_etag_stays_single() {
    // Changed in the same second the server answered: the date cannot
    // tell two versions apart, so it is no validator (RFC 9110 8.8.2.2).
    let len = 1048583;
    let s = Origin::new("fresh", len).await;
    let result = download(&s, len, 4, 4).await.unwrap();
    assert_eq!(result.workers, 1);
    assert!(s.stats.intervals.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_part_with_another_last_modified_never_publishes() {
    let len = 4 * 1024 * 1024 + 11;
    let s = Origin::new("dated-changed", len).await;
    let dir = tempdir().unwrap();
    let mut t = task(&s, dir.path(), 4, 4);
    let (tx, _rx) = watch::channel(None);
    let result = Engine::default()
        .download(
            &mut t,
            options(),
            tokio_util::sync::CancellationToken::new(),
            tx,
        )
        .await;
    assert!(
        matches!(result, Err(Error::RepresentationChanged)),
        "{:?}",
        result.err()
    );
    assert!(!dir.path().join("result.bin").exists());
}

fn loose() -> Engine {
    Engine::default().with_unvalidated_ranges(Some(2 * 1024 * 1024))
}

#[tokio::test]
async fn without_any_validator_a_large_file_splits_when_allowed() {
    for mode in ["absent", "weak"] {
        let len = 4 * 1024 * 1024 + 11;
        let s = Origin::new(mode, len).await;
        let result = run_with_engine(&s, len, 4, 4, loose()).await.unwrap();
        assert!(result.workers > 1, "{mode}: workers {}", result.workers);
        assert!(s.stats.intervals.lock().unwrap().len() > 1, "{mode}");
    }
}

#[tokio::test]
async fn without_any_validator_a_small_file_stays_single() {
    let len = 1048583;
    let s = Origin::new("absent", len).await;
    let result = run_with_engine(&s, len, 4, 4, loose()).await.unwrap();
    assert_eq!(result.workers, 1);
    assert!(s.stats.intervals.lock().unwrap().is_empty());
}

#[tokio::test]
async fn without_any_validator_a_part_of_another_size_never_publishes() {
    let len = 4 * 1024 * 1024 + 11;
    let s = Origin::new("absent-grown", len).await;
    let dir = tempdir().unwrap();
    let mut t = task(&s, dir.path(), 4, 4);
    let (tx, _rx) = watch::channel(None);
    let result = loose()
        .download(&mut t, options(), CancellationToken::new(), tx)
        .await;
    assert!(result.is_err(), "a different total must stop the download");
    assert!(!dir.path().join("result.bin").exists());
}
