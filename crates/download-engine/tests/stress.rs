//! Stress and soak tests: many concurrent segmented downloads through one
//! engine against an origin that resets connections, cuts bodies short and
//! answers 503, plus random cancellations.
//!
//! `concurrent_downloads_survive_injected_faults` runs in the normal suite.
//! `soak` is ignored by default; run it with
//! `DKM_SOAK_SECS=600 cargo test -p download-engine --test stress -- --ignored --nocapture`.
#[path = "ranges/origin.rs"]
#[allow(
    dead_code,
    reason = "the shared fixture has counters only the range tests read"
)]
mod origin;
use download_engine::{CancellationToken, DownloadTask, Engine, Progress, TransferOptions};
use origin::Origin;
use sha2::{Digest, Sha256};
use shared_types::{DownloadConfig, DownloadError as Error, NetworkConfig};
use std::{
    num::{NonZeroU16, NonZeroU64},
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{sync::watch, task::JoinSet};

/// Not a multiple of the pattern period or of any segment size.
const LEN: u64 = 1_048_576 + 4099;

fn expected_digest(len: u64) -> [u8; 32] {
    let pattern = origin::pattern();
    let mut hasher = Sha256::new();
    let mut remaining = len;
    while remaining > 0 {
        let n = remaining.min(pattern.len() as u64);
        hasher.update(&pattern[..n as usize]);
        remaining -= n;
    }
    hasher.finalize().into()
}

fn task(url: &str, dir: &Path, id: u64) -> DownloadTask {
    let wait = Duration::from_secs(10);
    let four = NonZeroU16::new(4).unwrap();
    DownloadTask::new(
        NonZeroU64::new(id).unwrap(),
        url,
        dir.join(format!("file-{id}.bin")),
        DownloadConfig {
            network: NetworkConfig::new(wait, wait, four, four).unwrap(),
            max_segments: four,
            max_retries: 20,
        },
    )
    .unwrap()
}

/// What one round produced.
#[derive(Default, Debug)]
struct Round {
    completed: usize,
    cancelled: usize,
    retries: u64,
    /// Most workers any completed download used.
    max_workers: u16,
}

/// Run `count` downloads at once, cancelling every `cancel_every`th one
/// after a short delay. Every completed file must match the digest; a
/// cancelled one must leave no file or partial behind.
/// The engine refuses work beyond its job limit with `Busy` instead of
/// queueing, so callers bound admission themselves, as the desktop does.
const JOBS: u16 = 8;

async fn round(engine: &Engine, origin: &Origin, count: u64, cancel_every: u64) -> Round {
    let dir = tempfile::tempdir().unwrap();
    let admission = Arc::new(tokio::sync::Semaphore::new(JOBS.into()));
    let digest = expected_digest(LEN);
    let mut jobs = JoinSet::new();
    for id in 1..=count {
        let engine = engine.clone();
        let url = origin.url.clone();
        let path = dir.path().to_owned();
        let admission = admission.clone();
        jobs.spawn(async move {
            let _slot = admission.acquire_owned().await.unwrap();
            let mut t = task(&url, &path, id);
            let token = CancellationToken::new();
            if cancel_every > 0 && id % cancel_every == 0 {
                let t = token.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(5 + id * 7 % 40)).await;
                    t.cancel();
                });
            }
            let opt = TransferOptions {
                max_redirects: 2,
                expected_sha256: Some(digest),
                ..Default::default()
            };
            let (tx, _rx) = watch::channel(None::<Progress>);
            let r = engine.download(&mut t, opt, token, tx).await;
            (id, r, t.retries())
        });
    }
    let mut out = Round::default();
    let deadline = Duration::from_secs(120);
    while let Some(joined) = tokio::time::timeout(deadline, jobs.join_next())
        .await
        .expect("a download hung")
    {
        let (id, result, retries) = joined.unwrap();
        out.retries += u64::from(retries);
        match result {
            Ok(receipt) => {
                assert_eq!(receipt.sha256, digest, "download {id}");
                assert_eq!(receipt.progress.bytes.written(), LEN);
                let bytes = std::fs::read(&receipt.path).unwrap();
                assert_eq!(<[u8; 32]>::from(Sha256::digest(&bytes)), digest);
                out.completed += 1;
                out.max_workers = out.max_workers.max(receipt.workers);
            }
            Err(Error::Cancelled) if cancel_every > 0 && id % cancel_every == 0 => {
                out.cancelled += 1;
            }
            Err(e) => panic!("download {id} failed: {e:?}"),
        }
    }
    // Only completed files remain: no partials, no leftovers of cancelled jobs.
    let names: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names.len(), out.completed, "{names:?}");
    assert!(
        names
            .iter()
            .all(|n| n.ends_with(".bin") && !n.contains(".part"))
    );
    out
}

fn engine(jobs: u16) -> Engine {
    Engine::default().with_connections(Default::default(), NonZeroU16::new(jobs).unwrap())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_downloads_survive_injected_faults() {
    let origin = Origin::new("chaos", LEN).await;
    let engine = engine(JOBS);
    let r = round(&engine, &origin, 24, 6).await;
    assert_eq!(r.completed + r.cancelled, 24);
    assert!(r.completed >= 20, "{r:?}");
    // Faults were actually injected and recovered from.
    assert!(r.retries > 0, "{r:?}");
    // The downloads were really segmented, so faults hit parallel ranges.
    assert!(r.max_workers > 1, "{r:?}");
}

/// Working set and handle count of this process, read through PowerShell.
fn usage() -> Option<(u64, u64)> {
    let pid = std::process::id();
    let out = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            &format!("$p = Get-Process -Id {pid}; \"$($p.WorkingSet64) $($p.HandleCount)\""),
        ])
        .output()
        .ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    let mut it = text.split_whitespace().map(|v| v.parse::<u64>().ok());
    Some((it.next()??, it.next()??))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "long-running soak test; set DKM_SOAK_SECS"]
async fn soak() {
    let secs: u64 = std::env::var("DKM_SOAK_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(600);
    let origin = Arc::new(Origin::new("chaos", LEN).await);
    let engine = engine(JOBS);
    // Warm up caches and pools before taking the baseline.
    round(&engine, &origin, 16, 4).await;
    let base = usage();
    let start = Instant::now();
    let mut total = Round::default();
    let mut rounds = 0u64;
    while start.elapsed() < Duration::from_secs(secs) {
        let r = round(&engine, &origin, 16, 4).await;
        total.completed += r.completed;
        total.cancelled += r.cancelled;
        total.retries += r.retries;
        rounds += 1;
    }
    let end = usage();
    println!(
        "soak: {rounds} rounds in {:.0} s, {} completed, {} cancelled, {} retries, \
         usage before {base:?} after {end:?} (working set bytes, handles)",
        start.elapsed().as_secs_f64(),
        total.completed,
        total.cancelled,
        total.retries
    );
    if let (Some((ws0, h0)), Some((ws1, h1))) = (base, end) {
        // Leaks grow with the number of downloads; allow allocator noise.
        assert!(
            ws1 < ws0 + 128 * 1024 * 1024,
            "working set grew {ws0} -> {ws1}"
        );
        assert!(h1 < h0 + 200, "handles grew {h0} -> {h1}");
    }
}
