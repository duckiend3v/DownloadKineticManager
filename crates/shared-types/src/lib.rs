//! Domain values shared by hosts and the headless engine.
use serde::Serialize;
use std::{
    num::{NonZeroU16, NonZeroU64},
    time::Duration,
};
use thiserror::Error;

pub mod zone;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum DownloadStatus {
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
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum DownloadError {
    #[error("download paused")]
    Paused,
    #[error("supply a current download URL")]
    UrlRequired,
    #[error("storage failure during {0}")]
    Storage(&'static str),
    #[error("another transfer is running on this engine")]
    Busy,
    #[error("use a power-of-two disk block of 64 to 1024 KiB and a budget of at least four blocks")]
    InvalidDiskConfig,
    #[error("worker count must be between 1 and 64")]
    InvalidWorkers,
    #[error("remote representation changed")]
    RepresentationChanged,
    #[error("origin ignored a segment range")]
    RangeIgnored,
    #[error("segment body ended early")]
    Interrupted,
    #[error("segment worker failed")]
    WorkerFailed,
    #[error("transfer cancelled")]
    Cancelled,
    #[error("HTTP status {0}")]
    Http(u16),
    #[error("network failure during {0}")]
    Network(&'static str),
    #[error("timeout during {0}")]
    Timeout(&'static str),
    #[error("redirect limit exceeded")]
    RedirectLimit,
    #[error("invalid response: {0}")]
    InvalidResponse(&'static str),
    #[error("disk failure during {0}: {1:?}")]
    Disk(&'static str, std::io::ErrorKind),
    #[error("SHA-256 mismatch")]
    Integrity,
    #[error("invalid setting: {0}")]
    InvalidSetting(&'static str),
    #[error("source must be an HTTP or HTTPS URL without embedded credentials")]
    InvalidSource,
    #[error("a destination file name is required")]
    InvalidDestination,
    #[error("timeout must be positive")]
    InvalidTimeout,
    #[error("per-origin concurrency exceeds global concurrency")]
    InvalidConcurrency,
    #[error("empty or reversed segment")]
    InvalidSegment,
    #[error("written bytes exceed the expected length")]
    InvalidProgress,
    #[error("cannot transition from {from:?} to {to:?}")]
    InvalidTransition {
        from: DownloadStatus,
        to: DownloadStatus,
    },
    #[error("retry budget exhausted")]
    RetryLimit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NetworkConfig {
    pool_idle: Duration,
    keepalive: Option<Duration>,
    adaptive: bool,
    connect_timeout: Duration,
    idle_timeout: Duration,
    max_connections: NonZeroU16,
    per_origin: NonZeroU16,
}

impl NetworkConfig {
    pub fn new(
        connect_timeout: Duration,
        idle_timeout: Duration,
        max_connections: NonZeroU16,
        per_origin: NonZeroU16,
    ) -> Result<Self, DownloadError> {
        if connect_timeout.is_zero() || idle_timeout.is_zero() {
            return Err(DownloadError::InvalidTimeout);
        }
        if per_origin > max_connections {
            return Err(DownloadError::InvalidConcurrency);
        }
        Ok(Self {
            pool_idle: Self::POOL_IDLE,
            keepalive: Some(Self::KEEPALIVE),
            adaptive: false,
            connect_timeout,
            idle_timeout,
            max_connections,
            per_origin,
        })
    }
    pub const POOL_IDLE: Duration = Duration::from_secs(30);
    pub const KEEPALIVE: Duration = Duration::from_secs(15);
    pub fn with_pool(
        mut self,
        idle: Duration,
        keepalive: Option<Duration>,
    ) -> Result<Self, DownloadError> {
        if keepalive.is_some_and(|v| v.is_zero()) {
            return Err(DownloadError::InvalidTimeout);
        }
        self.pool_idle = idle;
        self.keepalive = keepalive;
        Ok(self)
    }
    pub fn pool_idle(self) -> Duration {
        self.pool_idle
    }
    pub fn keepalive(self) -> Option<Duration> {
        self.keepalive
    }
    pub fn with_adaptive(mut self, enabled: bool) -> Self {
        self.adaptive = enabled;
        self
    }
    pub fn adaptive(self) -> bool {
        self.adaptive
    }
    pub fn connect_timeout(&self) -> Duration {
        self.connect_timeout
    }
    pub fn idle_timeout(&self) -> Duration {
        self.idle_timeout
    }
    pub fn max_connections(&self) -> NonZeroU16 {
        self.max_connections
    }
    pub fn per_origin(&self) -> NonZeroU16 {
        self.per_origin
    }
}

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct DownloadConfig {
    pub network: NetworkConfig,
    pub max_segments: NonZeroU16,
    pub max_retries: u16,
}
impl DownloadConfig {
    pub const DEFAULT_WORKERS: u16 = 8;
    pub const MAX_WORKERS: u16 = 64;
    pub const DEFAULT_RETRIES: u16 = 2;
    pub const CONNECT_MS: u64 = 10_000;
    pub const IDLE_MS: u64 = 30_000;
}
impl Default for DownloadConfig {
    fn default() -> Self {
        let workers =
            NonZeroU16::new(Self::DEFAULT_WORKERS).expect("positive default worker count");
        Self {
            network: NetworkConfig {
                pool_idle: NetworkConfig::POOL_IDLE,
                keepalive: Some(NetworkConfig::KEEPALIVE),
                adaptive: true,
                connect_timeout: Duration::from_millis(Self::CONNECT_MS),
                idle_timeout: Duration::from_millis(Self::IDLE_MS),
                max_connections: workers,
                per_origin: workers,
            },
            max_segments: workers,
            max_retries: Self::DEFAULT_RETRIES,
        }
    }
}

/// Byte interval [start, end). A segment cannot be empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DownloadSegment {
    start: u64,
    length: NonZeroU64,
}
impl DownloadSegment {
    pub fn new(start: u64, end: u64) -> Result<Self, DownloadError> {
        let length = end
            .checked_sub(start)
            .and_then(NonZeroU64::new)
            .ok_or(DownloadError::InvalidSegment)?;
        Ok(Self { start, length })
    }
    pub fn start(&self) -> u64 {
        self.start
    }
    pub fn end(&self) -> u64 {
        self.start + self.length.get()
    }
    pub fn length(&self) -> NonZeroU64 {
        self.length
    }
}

/// An observed byte count. Unknown length is distinct from an empty file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DownloadProgress {
    written: u64,
    total: Option<u64>,
}
impl DownloadProgress {
    pub fn new(written: u64, total: Option<u64>) -> Result<Self, DownloadError> {
        if total.is_some_and(|size| written > size) {
            return Err(DownloadError::InvalidProgress);
        }
        Ok(Self { written, total })
    }
    pub fn written(&self) -> u64 {
        self.written
    }
    pub fn total(&self) -> Option<u64> {
        self.total
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ranges_cannot_wrap() {
        assert_eq!(
            DownloadSegment::new(1, 1),
            Err(DownloadError::InvalidSegment)
        );
        assert!(DownloadSegment::new(u64::MAX, 0).is_err());
        let s = DownloadSegment::new(2, u64::MAX).unwrap();
        assert_eq!(s.end(), u64::MAX);
        assert_eq!(s.length().get(), u64::MAX - 2);
    }
    #[test]
    fn distinguish_unknown_and_zero() {
        assert_ne!(
            DownloadProgress::default(),
            DownloadProgress::new(0, Some(0)).unwrap()
        );
        assert!(DownloadProgress::new(1, Some(0)).is_err());
        assert!(DownloadProgress::new(u64::MAX, None).is_ok());
    }
    #[test]
    fn reject_invalid_network_limits() {
        let one = NonZeroU16::MIN;
        let two = NonZeroU16::new(2).unwrap();
        let d = Duration::from_secs(1);
        assert_eq!(
            NetworkConfig::new(d, d, one, two).unwrap_err(),
            DownloadError::InvalidConcurrency
        );
        for (a, b) in [(d, Duration::ZERO), (Duration::ZERO, d)] {
            assert_eq!(
                NetworkConfig::new(a, b, two, one).unwrap_err(),
                DownloadError::InvalidTimeout
            );
        }
    }
}
