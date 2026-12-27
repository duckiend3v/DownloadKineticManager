use shared_types::NetworkConfig;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, Debug, Default)]
pub struct Metrics {
    pub active_requests: u16,
    pub peak_requests: u16,
    pub admission_wait: Duration,
    pub active_workers: u16,
    pub peak_workers: u16,
    pub active_h2_streams: u16,
    pub peak_h2_streams: u16,
    pub requests: u64,
    /// Responses with an observed TCP endpoint pair, including multiplexed streams.
    pub tcp_observations: u64,
    pub reused_endpoints: u64,
    pub http1: u64,
    pub http2: u64,
    pub connection_errors: u64,
    pub http_errors: u64,
    pub retries: u16,
    pub retry_rate: f64,
    pub header_latency_ms: Option<f64>,
    pub first_byte_ms: Option<f64>,
    pub bytes: u64,
    pub ewma_bps: f64,
    pub worker_bps: BTreeMap<usize, f64>,
    pub limit: u16,
    pub increases: u32,
    pub reductions: u32,
}

#[derive(Default)]
pub(crate) struct Rate {
    since: Option<Instant>,
    pending: u64,
    average: f64,
    last: Option<Instant>,
}
impl Rate {
    pub fn start(&mut self, now: Instant) {
        self.since.get_or_insert(now);
    }
    pub fn add(&mut self, n: u64, now: Instant) -> Option<f64> {
        self.pending += n;
        self.last = Some(now);
        let elapsed = now.saturating_duration_since(*self.since.get_or_insert(now));
        if elapsed < Duration::from_millis(200) {
            return None;
        }
        let sample = self.pending as f64 / elapsed.as_secs_f64();
        self.average = if self.average == 0. {
            sample
        } else {
            0.4 * sample + 0.6 * self.average
        };
        self.pending = 0;
        self.since = Some(now);
        Some(self.average)
    }
    pub fn value(&self) -> f64 {
        if self.average > 0. {
            return self.average;
        }
        self.since.map_or(0., |s| {
            self.pending as f64
                / self
                    .last
                    .unwrap_or(s)
                    .saturating_duration_since(s)
                    .as_secs_f64()
                    .max(1e-6)
        })
    }
}

pub(crate) struct Task {
    pub stats: Metrics,
    pub budget: u16,
    pub ceiling: u16,
    pub network: NetworkConfig,
    pub owner: Option<std::sync::Weak<tokio::sync::Notify>>,
    adaptive: bool,
    next: Instant,
    reference: f64,
    probing: bool,
    flat: u8,
    errors: u8,
    rate: Rate,
    workers: BTreeMap<usize, Rate>,
}
#[derive(Clone)]
pub struct NetworkMonitor(pub(crate) Arc<Mutex<Task>>);
impl NetworkMonitor {
    pub fn new(network: NetworkConfig, workers: u16, budget: u16) -> Self {
        let ceiling = workers
            .clamp(1, 64)
            .min(network.per_origin().get())
            .min(network.max_connections().get());
        let adaptive = network.adaptive();
        // Start at two. Four was 12 % faster on per-connection limited
        // origins but drew a 429 from a three-request origin on every
        // download (Phase 16, docs/BENCHMARKS.md).
        let limit = if adaptive { ceiling.min(2) } else { ceiling };
        Self(Arc::new(Mutex::new(Task {
            stats: Metrics {
                limit,
                ..Default::default()
            },
            budget,
            ceiling,
            network,
            owner: None,
            adaptive,
            next: Instant::now(),
            reference: 0.,
            probing: false,
            flat: 0,
            errors: 0,
            rate: Rate::default(),
            workers: BTreeMap::new(),
        })))
    }
    pub fn reserve_retry(&self) -> bool {
        let mut task = lock(&self.0);
        if task.stats.retries >= task.budget {
            return false;
        }
        task.stats.retries += 1;
        true
    }
    pub fn retries(&self) -> u16 {
        lock(&self.0).stats.retries
    }
    pub fn snapshot(&self) -> Metrics {
        let task = lock(&self.0);
        let mut m = task.stats.clone();
        m.ewma_bps = task.rate.value();
        m.worker_bps = task.workers.iter().map(|(&k, v)| (k, v.value())).collect();
        m.retry_rate = f64::from(m.retries) / m.requests.max(1) as f64;
        m
    }
}
impl Task {
    pub fn promote(&mut self, now: Instant) {
        self.rate.start(now);
        self.workers.entry(0).or_default().start(now);
    }
    pub fn start(&mut self, worker: Option<usize>, now: Instant) {
        self.stats.requests += 1;
        self.stats.active_requests += 1;
        self.stats.peak_requests = self.stats.peak_requests.max(self.stats.active_requests);
        if let Some(id) = worker {
            self.stats.active_workers += 1;
            self.stats.peak_workers = self.stats.peak_workers.max(self.stats.active_workers);
            self.rate.start(now);
            self.workers.entry(id).or_default().start(now);
        }
    }
    pub fn data(&mut self, id: usize, bytes: u64, now: Instant) -> bool {
        self.stats.bytes += bytes;
        self.workers.entry(id).or_default().add(bytes, now);
        if let Some(rate) = self.rate.add(bytes, now) {
            self.errors = 0;
            return self.observe(rate, now);
        }
        false
    }
    fn observe(&mut self, rate: f64, now: Instant) -> bool {
        if !self.adaptive
            || now < self.next
            || self.stats.active_workers < self.stats.limit
            || rate <= 0.
        {
            return false;
        }
        if self.reference == 0. || rate > self.reference * 1.10 {
            self.flat = 0;
            self.reference = rate;
            self.probing = false;
            if self.stats.limit < self.ceiling {
                self.probing = true;
                // Slow start: double while no reduction has happened, so a
                // download limited per connection reaches its useful level in
                // a few steps; after the first reduction grow one at a time.
                let step = if self.stats.reductions == 0 {
                    self.stats.limit
                } else {
                    1
                };
                self.stats.limit = self.stats.limit.saturating_add(step).min(self.ceiling);
                self.stats.increases += 1;
                self.next = now + Duration::from_millis(400);
                return true;
            }
        } else if self.probing || rate < self.reference * 0.9 {
            self.flat += 1;
            if self.flat >= 2 {
                self.reduce(now, false);
                return true;
            }
        }
        false
    }
    fn reduce(&mut self, now: Instant, severe: bool) {
        let old = self.stats.limit;
        self.stats.limit = if severe { old / 2 } else { old - 1 }.max(1);
        self.stats.reductions += u32::from(self.stats.limit < old);
        self.probing = false;
        self.reference = 0.;
        self.flat = 0;
        self.next = now + Duration::from_secs(2);
    }
    pub fn connection_error(&mut self) {
        self.stats.connection_errors += 1;
        self.failure(false)
    }
    pub fn failure(&mut self, overload: bool) {
        self.errors = self.errors.saturating_add(1);
        if overload || (self.adaptive && self.errors >= 2) {
            self.reduce(Instant::now(), true);
            self.errors = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shared_types::DownloadConfig;
    #[test]
    fn ramp_cooldown_and_rollback() {
        let m = NetworkMonitor::new(DownloadConfig::default().network, 8, 3);
        let mut t = lock(&m.0);
        let now = Instant::now();
        t.stats.active_workers = 8;
        t.stats.limit = 2;
        assert!(t.observe(100., now));
        assert_eq!(t.stats.limit, 4, "slow start doubles");
        assert!(!t.observe(120., now));
        assert!(t.observe(120., now + Duration::from_secs(1)));
        assert_eq!(t.stats.limit, 8);
        assert!(!t.observe(123., now + Duration::from_secs(2)));
        assert!(t.observe(122., now + Duration::from_secs(3)));
        assert_eq!(t.stats.limit, 7);
        // After a reduction, growth is additive.
        assert!(t.observe(100., now + Duration::from_secs(6)));
        assert_eq!(t.stats.limit, 8);
        t.stats.limit = 6;
        assert!(t.observe(200., now + Duration::from_secs(7)));
        assert_eq!(t.stats.limit, 7);
        assert!(!t.observe(200., now + Duration::from_secs(4)));
        t.failure(false);
        t.failure(false);
        assert_eq!(t.stats.limit, 3);
    }
    #[test]
    fn adaptive_starts_at_two_within_the_ceiling() {
        let n = DownloadConfig::default().network;
        assert_eq!(lock(&NetworkMonitor::new(n, 8, 1).0).stats.limit, 2);
        assert_eq!(lock(&NetworkMonitor::new(n, 1, 1).0).stats.limit, 1);
    }
    #[test]
    fn plateau_at_ceiling_rolls_back() {
        let m = NetworkMonitor::new(DownloadConfig::default().network, 3, 1);
        let mut t = lock(&m.0);
        let now = Instant::now();
        t.stats.active_workers = 3;
        t.stats.limit = 2;
        assert!(t.observe(100., now));
        assert!(!t.observe(104., now + Duration::from_secs(1)));
        assert!(t.observe(106., now + Duration::from_secs(2)));
        assert_eq!(t.stats.limit, 2);
    }
    #[test]
    fn ewma_is_smoothed() {
        let now = Instant::now();
        let mut rate = Rate::default();
        rate.start(now);
        assert_eq!(rate.add(100, now + Duration::from_secs(1)), Some(100.));
        assert_eq!(rate.add(200, now + Duration::from_secs(2)), Some(140.));
    }
}
