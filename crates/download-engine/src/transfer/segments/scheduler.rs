#[cfg(test)]
mod properties;
use super::{DownloadSegment as Span, Error, Group, Message, enqueue};

use std::{
    num::NonZeroU64,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Debug)]
pub struct DynamicConfig {
    pub minimum_bytes: NonZeroU64,
    pub cooldown: Duration,
    pub max_splits: u8,
    pub request_floor: Duration,
}
impl Default for DynamicConfig {
    fn default() -> Self {
        Self {
            minimum_bytes: NonZeroU64::new(1024 * 1024).unwrap(),
            cooldown: Duration::from_millis(150),
            max_splits: 8,
            request_floor: Duration::from_millis(25),
        }
    }
}
impl DynamicConfig {
    pub(super) fn initial(self, length: u64, limit: u16) -> u16 {
        (length / self.minimum_bytes.get()).clamp(1, u64::from(limit)) as u16
    }
    fn cut(self, current: u64, end: u64) -> Option<u64> {
        let half = end.checked_sub(current)? / 2;
        (half >= self.minimum_bytes.get()).then_some(current + half)
    }
}

#[derive(Default, Debug, Clone, Copy)]
pub struct ScheduleStats {
    pub splits: u8,
    pub worker_idle: Duration,
    pub tail: Duration,
    pub peak_imbalance_bytes: u64,
}

/// The sole producer publishes a cursor only after a successful channel send.
#[derive(Clone)]
pub(super) struct Lease {
    pub offset: Arc<AtomicU64>,
    setup_us: Arc<AtomicU64>,
    pub stop: CancellationToken,
}
impl Lease {
    fn new(start: u64) -> Self {
        Self {
            offset: Arc::new(AtomicU64::new(start)),
            setup_us: Arc::new(AtomicU64::new(0)),
            stop: CancellationToken::new(),
        }
    }
    pub fn current(&self) -> u64 {
        self.offset.load(Ordering::Acquire)
    }
    pub fn ready(&self, elapsed: Duration) {
        self.setup_us.store(
            elapsed.as_micros().clamp(1, u64::MAX as u128) as u64,
            Ordering::Release,
        )
    }
    pub fn waiting(&self) {
        self.setup_us.store(0, Ordering::Release)
    }
}

#[derive(PartialEq)]
enum State {
    Running,
    Stopping,
    Done,
}
struct Entry {
    span: Span,
    owner: usize,
    state: State,
    lease: Lease,
    started: Instant,
    baseline: u64,
    rate: f64,
}
impl Entry {
    fn new(span: Span, owner: usize) -> Self {
        Self {
            span,
            owner,
            state: State::Running,
            lease: Lease::new(span.start()),
            started: Instant::now(),
            baseline: span.start(),
            rate: 0.,
        }
    }
    fn sample(&mut self, now: Instant) -> u64 {
        let current = self.lease.current();
        if self.state != State::Done {
            self.rate = (current - self.baseline) as f64
                / now
                    .saturating_duration_since(self.started)
                    .as_secs_f64()
                    .max(1e-9);
        }
        self.span.end() - current
    }
    fn gain(
        &self,
        p: DynamicConfig,
        helper: f64,
        now: Instant,
        block: usize,
    ) -> Option<(f64, u64)> {
        let setup = self.lease.setup_us.load(Ordering::Acquire);
        if self.state != State::Running
            || setup == 0
            || self.rate <= 0.
            || helper <= 0.
            || now.duration_since(self.started) < Duration::from_millis(50)
        {
            return None;
        }
        let current = self.lease.current();
        let cut = p.cut(current, self.span.end())?;
        let left = self.span.end() - current;
        let eta = left as f64 / self.rate;
        let after =
            ((cut - current) as f64 / self.rate).max((self.span.end() - cut) as f64 / helper);
        // Two new requests and at most one unqueued block of lost work.
        let cost =
            2. * p.request_floor.as_secs_f64().max(setup as f64 / 1e6) + block as f64 / self.rate;
        let saved = eta - after - cost;
        (saved > 0.).then_some((saved, left))
    }
}

struct Idle {
    owner: usize,
    since: Instant,
    rate: f64,
}
/// One scheduler owns the registry and all ownership changes. At most one
/// lease can be stopping. Its old task must join before a successor starts.
pub(super) struct Pool {
    group: Arc<Group>,
    registry: Vec<Entry>,
    jobs: JoinSet<(usize, Result<bool, Error>)>,
    idle: Vec<Idle>,
    policy: Option<DynamicConfig>,
    last_stop: Option<Instant>,
    attempts: u8,
    first_done: Option<Instant>,
    stats: ScheduleStats,
}
impl Pool {
    pub fn new(group: Arc<Group>, spans: Vec<Span>, policy: Option<DynamicConfig>) -> Self {
        Self {
            group,
            registry: spans
                .into_iter()
                .enumerate()
                .map(|(i, s)| Entry::new(s, i))
                .collect(),
            jobs: JoinSet::new(),
            idle: Vec::new(),
            policy,
            last_stop: None,
            attempts: 0,
            first_done: None,
            stats: ScheduleStats::default(),
        }
    }
    fn launch(&mut self, id: usize) {
        let group = self.group.clone();
        let entry = &self.registry[id];
        let lease = entry.lease.clone();
        let span = entry.span;
        let owner = entry.owner;
        self.jobs
            .spawn(async move { (id, group.segment(id, span, lease, owner).await) });
    }
    fn consider(&mut self, now: Instant) {
        let Some(helper) = self.idle.last() else {
            return;
        };
        let mut largest = 0;
        for e in &mut self.registry {
            largest = largest.max(e.sample(now));
        }
        self.stats.peak_imbalance_bytes = self.stats.peak_imbalance_bytes.max(largest);
        let Some(p) = self.policy else { return };
        if !self
            .group
            .transport
            .can_add_worker(self.group.pin.url(), self.jobs.len())
            || self.attempts >= p.max_splits
            || self
                .last_stop
                .is_some_and(|t| now.duration_since(t) < p.cooldown)
            || self.registry.iter().any(|e| e.state == State::Stopping)
        {
            return;
        }
        let best = self
            .registry
            .iter()
            .enumerate()
            .filter_map(|(i, e)| {
                e.gain(
                    p,
                    helper.rate,
                    now,
                    self.group.tx.buffers.config.block_bytes,
                )
                .map(|score| (i, score))
            })
            .max_by(|(_, a), (_, b)| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        if let Some((index, (gain, remaining))) = best {
            let victim = &mut self.registry[index];
            tracing::debug!(index, remaining, gain, "requesting segment handoff");
            victim.state = State::Stopping;
            victim.lease.stop.cancel();
            self.attempts += 1;
            self.last_stop = Some(now);
        }
    }
    async fn settle(&mut self, id: usize, complete: bool) -> Result<(), Error> {
        let now = Instant::now();
        let e = &mut self.registry[id];
        let remaining = e.sample(now);
        if complete {
            if remaining != 0 {
                return Err(Error::InvalidProgress);
            }
            e.state = State::Done;
            self.first_done.get_or_insert(now);
            self.idle.push(Idle {
                owner: e.owner,
                since: now,
                rate: e.rate,
            });
            self.idle.sort_by(|a, b| a.rate.total_cmp(&b.rate));
            return Ok(());
        }
        if e.state != State::Stopping {
            return Err(Error::InvalidSegment);
        }
        let offset = e.lease.current();
        let p = self.policy.ok_or(Error::InvalidSegment)?;
        let end = e.span.end();
        let helper = self.idle.last().ok_or(Error::WorkerFailed)?;
        e.state = State::Running;
        // Recheck after join. A final block may have won the race with stop.
        let tail = if let Some(cut) = p.cut(offset, end).filter(|_| {
            e.gain(
                p,
                helper.rate,
                now,
                self.group.tx.buffers.config.block_bytes,
            )
            .is_some()
        }) {
            let tail = Span::new(cut, end)?;
            e.span = Span::new(e.span.start(), cut)?;
            enqueue(
                &self.group.tx,
                Message::Split {
                    index: id,
                    offset,
                    cut,
                },
                &self.group.cancel,
            )
            .await?;
            self.stats.splits += 1;
            let helper = self.idle.pop().ok_or(Error::WorkerFailed)?;
            self.stats.worker_idle += helper.since.elapsed();
            Some(Entry::new(tail, helper.owner))
        } else {
            None
        };
        e.baseline = offset;
        e.lease = Lease::new(offset);
        e.started = Instant::now();
        self.launch(id);
        if let Some(tail) = tail {
            self.registry.push(tail);
            self.launch(self.registry.len() - 1);
        }
        Ok(())
    }
    async fn schedule(&mut self) -> Result<(), Error> {
        let mut owner = 0;
        for id in 0..self.registry.len() {
            if let Some(&(_, next)) = self.group.tx.resume.get(id) {
                let e = &mut self.registry[id];
                e.lease = Lease::new(next);
                e.baseline = next;
                if next == e.span.end() {
                    e.state = State::Done;
                    continue;
                }
                e.owner = owner;
                owner += 1;
            }
            self.launch(id)
        }
        let mut tick = tokio::time::interval(Duration::from_millis(50));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        while !self.jobs.is_empty() {
            tokio::select! {biased;
                _=self.group.cancel.cancelled()=>return Err(Error::Cancelled),
                done=self.jobs.join_next()=>{
                    let (id,result)=done.ok_or(Error::WorkerFailed)?.map_err(|_|Error::WorkerFailed)?;
                    self.settle(id,result?).await?;
                }
                _=tick.tick(),if !self.idle.is_empty() && self.policy.is_some_and(|p|self.attempts<p.max_splits)=>{}
            }
            self.consider(Instant::now());
        }
        Ok(())
    }
    pub async fn run(mut self) -> (Result<(), Error>, ScheduleStats) {
        let result = self.schedule().await;
        if result.is_err() {
            self.group.cancel.cancel();
            self.jobs.shutdown().await;
        }
        let now = Instant::now();
        for h in &self.idle {
            self.stats.worker_idle += now.duration_since(h.since)
        }
        if let Some(first) = self.first_done {
            self.stats.tail = now.duration_since(first);
        }
        (result, self.stats)
    }
}
