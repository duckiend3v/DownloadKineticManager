//! Headless task lifecycle and segmented HTTP transfers.
#[cfg(all(test, windows))]
mod disk_bench;
#[cfg(all(test, windows))]
#[path = "../tests/ranges/origin.rs"]
mod origin;
mod transfer;
pub use http_transport::{
    ConnectionManager, Metadata, Metrics, NetworkMonitor, RangeSupport, safe_component,
};
use serde::Serialize;
use shared_types::{DownloadConfig, DownloadError, DownloadStatus};
use std::{
    num::NonZeroU64,
    path::{Path, PathBuf},
    time::Instant,
};
pub use tokio_util::sync::CancellationToken;
pub use transfer::store::{
    Control, JobDetails, JobInfo, Reservation, RunExtras, Store, redact_url,
};
pub mod checksum;
pub mod limit;
pub use limit::SpeedLimit;
pub use transfer::{
    DiskConfig, DiskStats, DynamicConfig, Progress, Receipt, ScheduleStats, SegmentProgress,
    TransferOptions,
};
use url::Url;

#[derive(Clone)]
pub struct Engine {
    disk: transfer::io::Budget,
    connections: ConnectionManager,
    dynamic: Option<DynamicConfig>,
    /// Split files of at least this size even without ETag or a strong
    /// Last-Modified, checking only the length (ADR-034). Off by default.
    unvalidated: Option<u64>,
    started: Instant,
    active: std::sync::Arc<tokio::sync::Semaphore>,
    /// Shared by every transfer this engine (and its clones) runs.
    speed: SpeedLimit,
}
impl Default for Engine {
    fn default() -> Self {
        Self {
            disk: transfer::io::Budget::new(DiskConfig::default()).expect("valid disk defaults"),
            connections: ConnectionManager::default(),
            dynamic: None,
            unvalidated: None,
            started: Instant::now(),
            active: std::sync::Arc::new(tokio::sync::Semaphore::new(1)),
            speed: SpeedLimit::default(),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineStatus {
    pub version: &'static str,
    pub uptime_ms: u64,
    pub platform: &'static str,
    pub architecture: &'static str,
}
impl Engine {
    pub fn with_disk(mut self, config: DiskConfig) -> Result<Self, DownloadError> {
        self.disk = transfer::io::Budget::new(config)?;
        Ok(self)
    }
    /// Share request limits and cached clients across a bounded set of downloads.
    pub fn with_connections(
        mut self,
        manager: ConnectionManager,
        jobs: std::num::NonZeroU16,
    ) -> Self {
        self.connections = manager;
        self.active = std::sync::Arc::new(tokio::sync::Semaphore::new(jobs.get().into()));
        self
    }

    /// The global speed limit, adjustable while transfers run.
    pub fn speed_limit(&self) -> &SpeedLimit {
        &self.speed
    }
    /// Use `limit` as the global speed limit (shared with other engines).
    pub fn with_speed_limit(mut self, limit: SpeedLimit) -> Self {
        self.speed = limit;
        self
    }

    /// Enable adaptive allocation on validated ranges. Static is the default.
    pub fn with_dynamic(mut self, config: DynamicConfig) -> Self {
        self.dynamic = Some(config);
        self
    }

    /// Allow ranges without a validator for files of at least `min_bytes`.
    pub fn with_unvalidated_ranges(mut self, min_bytes: Option<u64>) -> Self {
        self.unvalidated = min_bytes;
        self
    }

    pub fn status(&self) -> EngineStatus {
        EngineStatus {
            version: env!("CARGO_PKG_VERSION"),
            uptime_ms: self
                .started
                .elapsed()
                .as_millis()
                .try_into()
                .unwrap_or(u64::MAX),
            platform: std::env::consts::OS,
            architecture: std::env::consts::ARCH,
        }
    }
}

/// Source and destination are intentionally excluded from diagnostics.
pub struct DownloadTask {
    monitor: NetworkMonitor,
    id: NonZeroU64,
    source: Url,
    destination: PathBuf,
    config: DownloadConfig,
    status: DownloadStatus,
    detached: Option<std::sync::Arc<transfer::Publication>>,
    retries: u16,
}
impl DownloadTask {
    pub fn new(
        id: NonZeroU64,
        source: &str,
        destination: PathBuf,
        config: DownloadConfig,
    ) -> Result<Self, DownloadError> {
        let source = Url::parse(source).map_err(|_| DownloadError::InvalidSource)?;
        http_transport::check_url(&source)?;
        if config.max_segments.get() > DownloadConfig::MAX_WORKERS {
            return Err(DownloadError::InvalidWorkers);
        }
        if destination.as_os_str().is_empty() {
            return Err(DownloadError::InvalidDestination);
        }
        Ok(Self {
            monitor: NetworkMonitor::new(
                config.network,
                config.max_segments.get(),
                config.max_retries,
            ),
            id,
            source,
            destination,
            config,
            status: DownloadStatus::Pending,
            detached: None,
            retries: 0,
        })
    }
    pub fn monitor(&self) -> NetworkMonitor {
        self.monitor.clone()
    }
    pub fn id(&self) -> NonZeroU64 {
        self.id
    }
    pub fn source(&self) -> &Url {
        &self.source
    }
    pub fn destination(&self) -> &Path {
        &self.destination
    }
    pub fn config(&self) -> &DownloadConfig {
        &self.config
    }
    pub fn status(&self) -> DownloadStatus {
        self.detached
            .as_ref()
            .and_then(|p| p.outcome.get().copied())
            .unwrap_or(self.status)
    }
    pub fn retries(&self) -> u16 {
        self.retries
    }

    pub fn transition(&mut self, to: DownloadStatus) -> Result<(), DownloadError> {
        let from = self.status();
        if self.detached.is_some() || !allows(from, to) {
            return Err(DownloadError::InvalidTransition { from, to });
        }
        if to == DownloadStatus::Retrying {
            if !self.monitor.reserve_retry() {
                return Err(DownloadError::RetryLimit);
            }
            self.retries += 1;
        }
        self.status = to;
        tracing::info!(
            task_id = self.id.get(),
            ?from,
            ?to,
            retries = self.retries,
            "task transitioned"
        );
        Ok(())
    }
}

fn allows(from: DownloadStatus, to: DownloadStatus) -> bool {
    use DownloadStatus::*;
    match from {
        Pending => matches!(to, Probing | Cancelled),
        Probing => matches!(to, Queued | Retrying | Failed | Cancelled),
        Queued => matches!(to, Downloading | Paused | Cancelled),
        Downloading => matches!(to, Pausing | Retrying | Verifying | Failed | Cancelled),
        Pausing => matches!(to, Paused | Failed | Cancelled),
        Paused => matches!(to, Probing | Cancelled),
        Retrying => matches!(to, Probing | Failed | Cancelled),
        Verifying => matches!(to, Completed | Failed | Cancelled),
        Completed | Failed | Cancelled => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use DownloadStatus::*;

    #[test]
    fn engine_clone_shares_disk_budget_and_active_semaphore() {
        let base = Engine::default()
            .with_disk(DiskConfig {
                block_bytes: 256 * 1024,
                memory_bytes: 2 * 1024 * 1024,
                preallocate: false,
                #[cfg(test)]
                fail_after: None,
                #[cfg(test)]
                delay: std::time::Duration::ZERO,
                #[cfg(test)]
                fresh: false,
                #[cfg(test)]
                bypass: false,
            })
            .unwrap();
        let cloned = base.clone();
        assert!(base.disk.shares_slots_with(&cloned.disk));
        assert!(std::sync::Arc::ptr_eq(&base.active, &cloned.active));
        let dynamic = base.clone().with_dynamic(DynamicConfig::default());
        assert!(base.disk.shares_slots_with(&dynamic.disk));
        assert!(std::sync::Arc::ptr_eq(&base.active, &dynamic.active));
    }

    #[test]
    fn check_every_state_pair() {
        let all = [
            Pending,
            Probing,
            Queued,
            Downloading,
            Pausing,
            Paused,
            Retrying,
            Verifying,
            Completed,
            Failed,
            Cancelled,
        ];
        let edges: &[&[DownloadStatus]] = &[
            &[Probing, Cancelled],
            &[Queued, Retrying, Failed, Cancelled],
            &[Downloading, Paused, Cancelled],
            &[Pausing, Retrying, Verifying, Failed, Cancelled],
            &[Paused, Failed, Cancelled],
            &[Probing, Cancelled],
            &[Probing, Failed, Cancelled],
            &[Completed, Failed, Cancelled],
            &[],
            &[],
            &[],
        ];
        assert_eq!(edges.len(), all.len());
        for (from, next) in all.into_iter().zip(edges) {
            for to in all {
                assert_eq!(allows(from, to), next.contains(&to), "{from:?} -> {to:?}");
            }
        }
    }
}
