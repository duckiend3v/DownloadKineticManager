use clap::Parser;
use download_engine::{
    CancellationToken, DiskConfig, DownloadTask, DynamicConfig, Engine, Progress, TransferOptions,
};
use shared_types::{DownloadConfig, NetworkConfig};
use std::{
    num::{NonZeroU16, NonZeroU64},
    path::PathBuf,
    process::ExitCode,
    time::Duration,
};
use tokio::sync::watch;

#[derive(Parser)]
#[command(
    version,
    about = "Stream a single HTTP(S) resource to a new file or existing directory"
)]
struct Args {
    url: String,
    destination: PathBuf,
    /// Additional PEM root for a local TLS benchmark. Never installed system-wide.
    #[arg(long)]
    benchmark_ca: Option<PathBuf>,
    /// Payload block in KiB, a power of two from 64 through 1024.
    #[arg(long,default_value_t=DiskConfig::default().block_bytes/1024)]
    block_kib: usize,
    /// Shared payload buffer budget in MiB.
    #[arg(long,default_value_t=DiskConfig::default().memory_bytes/1048576)]
    memory_mib: usize,
    /// Reserve disk space for a known response length before writing.
    #[arg(long)]
    preallocate: bool,
    /// Enable measured work stealing on verified ranges.
    #[arg(long)]
    dynamic: bool,
    #[arg(long,requires="dynamic",default_value_t=DynamicConfig::default().minimum_bytes)]
    min_segment_bytes: NonZeroU64,
    #[arg(long,requires="dynamic",default_value_t=DynamicConfig::default().cooldown.as_millis() as u64)]
    split_cooldown_ms: u64,
    #[arg(long,requires="dynamic",default_value_t=DynamicConfig::default().max_splits)]
    max_splits: u8,
    #[arg(long,requires="dynamic",default_value_t=DynamicConfig::default().request_floor.as_millis() as u64)]
    request_cost_ms: u64,
    /// Maximum workers, capped by file size. Use 1 to force serial mode.
    #[arg(long, default_value_t = DownloadConfig::DEFAULT_WORKERS, value_parser = clap::value_parser!(u16).range(1..=i64::from(DownloadConfig::MAX_WORKERS)))]
    workers: u16,
    /// Skip throughput probing. Overload signals still reduce admission.
    #[arg(long)]
    fixed: bool,
    /// Idle HTTP pool retention. Zero disables idle pooling.
    #[arg(long,default_value_t=NetworkConfig::POOL_IDLE.as_millis() as u64)]
    pool_idle_ms: u64,
    /// TCP keepalive delay. Zero disables TCP probes.
    #[arg(long,default_value_t=NetworkConfig::KEEPALIVE.as_secs())]
    keepalive_secs: u64,
    /// Shared request and segment retry budget.
    #[arg(long, default_value_t = DownloadConfig::DEFAULT_RETRIES)]
    retries: u16,
    #[arg(long, default_value_t = 10)]
    max_redirects: u8,
    #[arg(long, default_value_t = DownloadConfig::CONNECT_MS)]
    connect_ms: u64,
    #[arg(long, default_value_t = DownloadConfig::IDLE_MS)]
    idle_ms: u64,
    /// Reject the transfer before publication unless the SHA-256 matches.
    #[arg(long, value_parser = digest)]
    sha256: Option<[u8; 32]>,
}

fn digest(s: &str) -> Result<[u8; 32], String> {
    if s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("expected 64 hexadecimal digits".into());
    }
    let mut bytes = [0; 32];
    for (i, b) in bytes.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).map_err(|e| e.to_string())?;
    }
    Ok(bytes)
}

#[test]
fn worker_options_match_library_limits() {
    let base = ["cli", "https://example.test", "file.bin"];
    let defaults = DownloadConfig::default();
    assert_eq!(Args::try_parse_from(base).unwrap().workers, 8);
    assert_eq!(defaults.max_segments.get(), 8);
    assert_eq!(defaults.network.per_origin().get(), 8);
    for n in ["0", "1", "2", "4", "8", "16", "32", "64", "65"] {
        assert_eq!(
            Args::try_parse_from(base.into_iter().chain(["--workers", n])).is_ok(),
            !matches!(n, "0" | "65")
        );
    }
}
#[test]
fn dynamic_requires_valid_options() {
    let base = ["cli", "https://example.test", "file.bin"];
    let parse = |args: Vec<&str>| Args::try_parse_from(base.into_iter().chain(args));
    assert!(!parse(vec![]).unwrap().dynamic);
    assert!(parse(vec!["--min-segment-bytes", "1"]).is_err());
    assert!(parse(vec!["--dynamic", "--min-segment-bytes", "0"]).is_err());
    assert!(parse(vec!["--dynamic", "--max-splits", "256"]).is_err());
    let args = parse(vec![
        "--dynamic",
        "--max-splits",
        "1",
        "--split-cooldown-ms",
        "400",
        "--request-cost-ms",
        "50",
    ])
    .unwrap();
    assert_eq!(
        (
            args.max_splits,
            args.split_cooldown_ms,
            args.request_cost_ms
        ),
        (1, 400, 50)
    );
}
fn report(progress: Progress) {
    tracing::info!(
        written = progress.bytes.written(),
        total = progress.bytes.total(),
        bytes_per_second = progress.bytes_per_second,
        eta_seconds = progress.eta_seconds,
        "progress"
    );
}

const MAX_BENCHMARK_CA_BYTES: u64 = 65_536;

fn effective_max_redirects(requested: u8, has_benchmark_ca: bool) -> u8 {
    if has_benchmark_ca { 0 } else { requested }
}

async fn load_benchmark_ca(
    source: &url::Url,
    path: &std::path::Path,
) -> Result<Vec<u8>, shared_types::DownloadError> {
    if source.scheme() != "https" || source.host_str() != Some("127.0.0.1") {
        return Err(shared_types::DownloadError::InvalidSource);
    }
    let meta = tokio::fs::metadata(path)
        .await
        .map_err(|e| shared_types::DownloadError::Disk("stat benchmark certificate", e.kind()))?;
    if meta.len() > MAX_BENCHMARK_CA_BYTES {
        return Err(shared_types::DownloadError::InvalidSource);
    }
    tokio::fs::read(path)
        .await
        .map_err(|e| shared_types::DownloadError::Disk("read benchmark certificate", e.kind()))
}

async fn run(args: Args) -> Result<(), shared_types::DownloadError> {
    let workers =
        NonZeroU16::new(args.workers).ok_or(shared_types::DownloadError::InvalidWorkers)?;
    let network = NetworkConfig::new(
        Duration::from_millis(args.connect_ms),
        Duration::from_millis(args.idle_ms),
        workers,
        workers,
    )?
    .with_pool(
        Duration::from_millis(args.pool_idle_ms),
        (args.keepalive_secs != 0).then(|| Duration::from_secs(args.keepalive_secs)),
    )?
    .with_adaptive(!args.fixed);
    let mut task = DownloadTask::new(
        NonZeroU64::MIN,
        &args.url,
        args.destination,
        DownloadConfig {
            network,
            max_segments: workers,
            max_retries: args.retries,
        },
    )?;
    let has_benchmark_ca = args.benchmark_ca.is_some();
    let additional_ca_pem = match args.benchmark_ca.as_deref() {
        Some(path) => Some(load_benchmark_ca(task.source(), path).await?),
        None => None,
    };
    let options = TransferOptions {
        max_redirects: effective_max_redirects(args.max_redirects, has_benchmark_ca),
        expected_sha256: args.sha256,
        additional_ca_pem,
        profile: Default::default(),
        speed_limit: Default::default(),
    };
    let token = CancellationToken::new();
    let (tx, mut rx) = watch::channel(None);
    let mut engine = Engine::default().with_disk(DiskConfig {
        block_bytes: args
            .block_kib
            .checked_mul(1024)
            .ok_or(shared_types::DownloadError::InvalidDiskConfig)?,
        memory_bytes: args
            .memory_mib
            .checked_mul(1048576)
            .ok_or(shared_types::DownloadError::InvalidDiskConfig)?,
        preallocate: args.preallocate,
    })?;
    if args.dynamic {
        engine = engine.with_dynamic(DynamicConfig {
            minimum_bytes: args.min_segment_bytes,
            cooldown: Duration::from_millis(args.split_cooldown_ms),
            max_splits: args.max_splits,
            request_floor: Duration::from_millis(args.request_cost_ms),
        });
    }
    let monitor = task.monitor();
    let started = std::time::Instant::now();
    let transfer = engine.download(&mut task, options, token.clone(), tx);
    tokio::pin!(transfer);
    let interrupt = tokio::signal::ctrl_c();
    tokio::pin!(interrupt);
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let result = loop {
        tokio::select! {
            res = &mut transfer => break res?,
            signal = &mut interrupt, if !token.is_cancelled() => {
                if signal.is_err() { tracing::warn!("Ctrl+C handler unavailable") }
                token.cancel();
            }
            _ = tick.tick() => {
                if rx.has_changed().unwrap_or(false) && let Some(p) = *rx.borrow_and_update() {
                    report(p);
                    let metrics=monitor.snapshot();
                    tracing::info!(active_workers=metrics.active_workers, active_requests=metrics.active_requests, h2_streams=metrics.active_h2_streams, limit=metrics.limit, ewma_bps=metrics.ewma_bps,"network");
                }
            }
        }
    };
    let elapsed_ms = started.elapsed().as_secs_f64() * 1000.;
    report(result.progress);
    let disk = result.disk;
    tracing::info!(
        reserved_bytes = disk.reserved_bytes,
        preallocated_bytes = disk.preallocated_bytes,
        assembly_allocations = disk.assembly_allocations,
        copied_bytes = disk.copied_bytes,
        queue_stalls = disk.queue_stalls,
        writes = disk.writes,
        peak_write_bps = disk.peak_write_bps,
        probe_ms = disk.probe_time.as_secs_f64() * 1000.,
        publish_ms = disk.publish_time.as_secs_f64() * 1000.,
        verify_ms = disk.verify_time.as_secs_f64() * 1000.,
        elapsed_ms,
        write_ms = disk.write_time.as_secs_f64() * 1000.,
        sync_ms = disk.sync_time.as_secs_f64() * 1000.,
        "storage"
    );
    let metrics = monitor.snapshot();
    let hash = format!(
        "{:x}",
        sha2::digest::Output::<sha2::Sha256>::from(result.sha256)
    );
    tracing::info!(
        written = result.progress.bytes.written(),
        workers = result.workers,
        peak_workers=metrics.peak_workers,peak_requests=metrics.peak_requests,peak_h2_streams=metrics.peak_h2_streams,
        tcp_observations=metrics.tcp_observations,reused_endpoints=metrics.reused_endpoints,
        admission_wait_ms=metrics.admission_wait.as_secs_f64()*1000.,
        requests=metrics.requests,http1=metrics.http1,http2=metrics.http2,
        connection_errors=metrics.connection_errors,http_errors=metrics.http_errors,
        first_byte_ms=metrics.first_byte_ms,header_latency_ms=metrics.header_latency_ms,
        retry_rate=metrics.retry_rate,ewma_bps=metrics.ewma_bps,limit=metrics.limit,increases=metrics.increases,reductions=metrics.reductions,
        retries = result.retries,
        splits=result.schedule.splits,
        worker_idle_ms=result.schedule.worker_idle.as_secs_f64()*1000.,
        tail_ms=result.schedule.tail.as_secs_f64()*1000.,
        peak_imbalance_bytes=result.schedule.peak_imbalance_bytes,
        sha256 = hash,
        ranges = ?result.metadata.ranges,
        "published"
    );
    Ok(())
}

#[tokio::test]
async fn benchmark_ca_enforces_loopback_https_size_and_no_redirects() {
    let external = Args::try_parse_from([
        "cli",
        "https://example.test/a.bin",
        "out.bin",
        "--benchmark-ca",
        "nonexistent-ca.pem",
    ])
    .unwrap();
    assert_eq!(
        run(external).await,
        Err(shared_types::DownloadError::InvalidSource)
    );

    let plain_http = Args::try_parse_from([
        "cli",
        "http://127.0.0.1/a.bin",
        "out.bin",
        "--benchmark-ca",
        "nonexistent-ca.pem",
    ])
    .unwrap();
    assert_eq!(
        run(plain_http).await,
        Err(shared_types::DownloadError::InvalidSource)
    );

    let dir = tempfile::tempdir().unwrap();
    let oversized = dir.path().join("big-ca.pem");
    std::fs::write(&oversized, vec![b'A'; 65_537]).unwrap();
    let big_args = Args::try_parse_from([
        "cli",
        "https://127.0.0.1/a.bin",
        "out.bin",
        "--benchmark-ca",
        oversized.to_str().unwrap(),
    ])
    .unwrap();
    assert_eq!(
        run(big_args).await,
        Err(shared_types::DownloadError::InvalidSource)
    );

    assert_eq!(effective_max_redirects(10, true), 0);
    assert_eq!(effective_max_redirects(10, false), 10);
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .json()
        .with_max_level(tracing::Level::INFO)
        .init();
    match run(Args::parse()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!(error=%e,"download failed");
            ExitCode::FAILURE
        }
    }
}
