//! Byte-rate limits shared by producers (global) or owned by one task.
//!
//! A limit is a virtual clock (GCRA): each chunk moves the earliest time the
//! next byte may arrive forward by `len / rate`. A producer waits only when
//! that time runs further ahead than the burst allowance. With no limit set
//! the check is one atomic load, so the unlimited path is unchanged.
use shared_types::DownloadError as Error;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering::Relaxed},
};
use tokio::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

/// Allowed burst, as time at the configured rate.
const BURST: Duration = Duration::from_millis(250);
/// Lowest accepted non-zero limit, 1 KiB/s.
pub const MIN_BYTES_PER_SECOND: u64 = 1024;

#[derive(Clone, Default, Debug)]
pub struct SpeedLimit(Arc<Shared>);
#[derive(Default, Debug)]
struct Shared {
    rate: AtomicU64,
    next: Mutex<Option<Instant>>,
}

impl SpeedLimit {
    pub fn new(bytes_per_second: u64) -> Result<Self, Error> {
        let l = Self::default();
        l.set(bytes_per_second)?;
        Ok(l)
    }
    /// 0 removes the limit. Takes effect for the next chunk of every producer.
    pub fn set(&self, bytes_per_second: u64) -> Result<(), Error> {
        if bytes_per_second != 0 && bytes_per_second < MIN_BYTES_PER_SECOND {
            return Err(Error::InvalidSetting("speed limit below 1 KiB/s"));
        }
        self.0.rate.store(bytes_per_second, Relaxed);
        *self.0.next.lock().unwrap_or_else(|e| e.into_inner()) = None;
        Ok(())
    }
    pub fn get(&self) -> u64 {
        self.0.rate.load(Relaxed)
    }
    /// Account for `bytes` and wait while the limit is exceeded.
    pub async fn take(&self, bytes: usize, token: &CancellationToken) -> Result<(), Error> {
        let rate = self.0.rate.load(Relaxed);
        if rate == 0 || bytes == 0 {
            return Ok(());
        }
        let cost = Duration::from_secs_f64(bytes as f64 / rate as f64);
        let wake = {
            let now = Instant::now();
            let mut next = self.0.next.lock().unwrap_or_else(|e| e.into_inner());
            let start = next.filter(|t| *t > now).unwrap_or(now);
            let due = start + cost;
            *next = Some(due);
            due.checked_sub(BURST).filter(|t| *t > now)
        };
        if let Some(wake) = wake {
            tokio::select! {biased;
                _ = token.cancelled() => return Err(Error::Cancelled),
                _ = tokio::time::sleep_until(wake) => {}
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test(start_paused = true)]
    async fn holds_the_rate_and_can_change_or_lift_it() {
        let l = SpeedLimit::new(100 * 1024).unwrap();
        let t = CancellationToken::new();
        let start = Instant::now();
        for _ in 0..100 {
            l.take(10 * 1024, &t).await.unwrap();
        }
        // 1000 KiB at 100 KiB/s = 10 s, less the burst allowance.
        let took = start.elapsed();
        assert!(
            took >= Duration::from_millis(9700) && took <= Duration::from_millis(10_100),
            "{took:?}"
        );
        l.set(0).unwrap();
        let start = Instant::now();
        l.take(1 << 30, &t).await.unwrap();
        assert_eq!(start.elapsed(), Duration::ZERO);
        assert!(SpeedLimit::new(10).is_err());
    }
    #[tokio::test(start_paused = true)]
    async fn waiting_is_cancellable_and_shared() {
        let l = SpeedLimit::new(1024).unwrap();
        let t = CancellationToken::new();
        l.take(1024 * 60, &t).await.ok();
        let (a, b) = (l.clone(), t.clone());
        let wait = tokio::spawn(async move { a.take(1024, &b).await });
        tokio::time::sleep(Duration::from_secs(1)).await;
        t.cancel();
        assert!(matches!(wait.await.unwrap(), Err(Error::Cancelled)));
    }
}
