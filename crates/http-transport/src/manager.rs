use crate::{
    Error, NetworkMonitor, Transport, classify,
    metrics::{Rate, lock},
};
use reqwest::{Client, RequestBuilder, Response, Version, header::RETRY_AFTER};
use shared_types::NetworkConfig;
use std::{
    collections::{HashMap, VecDeque},
    num::NonZeroU16,
    ops::{Deref, DerefMut},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;
use url::Url;

const MAX_WAIT: Duration = Duration::from_secs(30);
#[derive(Default)]
struct Host {
    active: u16,
    rate: Rate,
    blocked: Option<(Instant, Duration, u16)>,
}
impl Host {
    fn wait(&self) -> Option<(Duration, u16)> {
        self.blocked
            .and_then(|(at, delay, status)| delay.checked_sub(at.elapsed()).map(|d| (d, status)))
    }
}
#[derive(Default)]
struct State {
    active: u16,
    hosts: HashMap<String, Host>,
    // Bounded history of observed endpoint pairs. Never expose addresses in telemetry.
    endpoints: VecDeque<(std::net::SocketAddr, std::net::SocketAddr)>,
}
struct Cached {
    network: NetworkConfig,
    ca: Option<Vec<u8>>,
    key: (crate::ProxyMode, Option<reqwest::header::HeaderValue>),
    client: Client,
}
struct Shared {
    global: u16,
    host: u16,
    state: Mutex<State>,
    clients: Mutex<VecDeque<Cached>>,
    changed: Arc<Notify>,
}
/// Clone once per engine sharing the same process-wide network limits.
#[derive(Clone)]
pub struct ConnectionManager(Arc<Shared>);
impl Default for ConnectionManager {
    fn default() -> Self {
        let limit = NonZeroU16::new(shared_types::DownloadConfig::MAX_WORKERS).unwrap();
        Self::new(limit, limit).unwrap()
    }
}
impl ConnectionManager {
    pub fn new(global: NonZeroU16, host: NonZeroU16) -> Result<Self, Error> {
        if host > global {
            return Err(Error::InvalidConcurrency);
        }
        Ok(Self(Arc::new(Shared {
            global: global.get(),
            host: host.get(),
            state: Mutex::default(),
            clients: Mutex::default(),
            changed: Arc::new(Notify::new()),
        })))
    }
    /// Hard upper bound for one hostname across all downloads.
    pub fn host_limit(&self) -> u16 {
        self.0.host
    }
    pub fn active_requests(&self) -> u16 {
        lock(&self.0.state).active
    }
    pub fn host_bps(&self, url: &Url) -> Option<f64> {
        lock(&self.0.state)
            .hosts
            .get(url.host_str()?)
            .map(|h| h.rate.value())
    }
    pub fn transport(
        &self,
        network: NetworkConfig,
        redirects: u8,
        ca: Option<&[u8]>,
        monitor: NetworkMonitor,
    ) -> Result<Transport, Error> {
        self.transport_with(network, redirects, ca, &crate::Profile::default(), monitor)
    }
    /// Like [`Self::transport`], with a proxy, User-Agent and extra headers.
    pub fn transport_with(
        &self,
        network: NetworkConfig,
        redirects: u8,
        ca: Option<&[u8]>,
        profile: &crate::Profile,
        monitor: NetworkMonitor,
    ) -> Result<Transport, Error> {
        // A monitor shares one wake-up domain. Mixing managers could strand
        // waiters when another manager drops the last active request.
        {
            let mut task = lock(&monitor.0);
            let owner = Arc::downgrade(&self.0.changed);
            if task.network != network
                || task
                    .owner
                    .as_ref()
                    .is_some_and(|old| old.strong_count() > 0 && !old.ptr_eq(&owner))
            {
                return Err(Error::InvalidConcurrency);
            }
            task.owner = Some(owner);
        }
        let key = profile.client_key();
        let mut clients = lock(&self.0.clients);
        let entry = if let Some(index) = clients
            .iter()
            .position(|c| c.network == network && c.ca.as_deref() == ca && c.key == key)
        {
            clients.remove(index).ok_or(Error::WorkerFailed)?
        } else {
            let client = Transport::build(network, ca, profile)?;
            if clients.len() >= 8 {
                clients.pop_front();
            }
            Cached {
                network,
                ca: ca.map(<[u8]>::to_vec),
                key,
                client,
            }
        };
        let client = entry.client.clone();
        clients.push_back(entry);
        Ok(Transport {
            client,
            headers: profile.headers().into(),
            redirects,
            manager: self.clone(),
            monitor,
        })
    }
}

pub(crate) struct Exchange {
    pub response: Response,
    pub guard: Guard,
}
impl Deref for Exchange {
    type Target = Response;
    fn deref(&self) -> &Response {
        &self.response
    }
}
impl DerefMut for Exchange {
    fn deref_mut(&mut self) -> &mut Response {
        &mut self.response
    }
}

pub(crate) struct Guard {
    manager: ConnectionManager,
    monitor: NetworkMonitor,
    host: String,
    worker: Option<usize>,
    started: Instant,
    h2: bool,
}
impl Drop for Guard {
    fn drop(&mut self) {
        let mut state = lock(&self.manager.0.state);
        state.active -= 1;
        if let Some(host) = state.hosts.get_mut(&self.host) {
            host.active -= 1;
        }
        let mut task = lock(&self.monitor.0);
        task.stats.active_requests -= 1;
        task.stats.active_workers -= u16::from(self.worker.is_some());
        task.stats.active_h2_streams -= u16::from(self.h2);
        self.manager.0.changed.notify_waiters();
    }
}
impl Guard {
    pub fn promote(&mut self) {
        let mut state = lock(&self.manager.0.state);
        if let Some(host) = state.hosts.get_mut(&self.host) {
            host.rate.start(self.started);
        }
        let mut t = lock(&self.monitor.0);
        self.worker = Some(0);
        t.stats.active_workers += 1;
        t.stats.peak_workers = t.stats.peak_workers.max(t.stats.active_workers);
        t.promote(self.started);
    }
    pub fn data(&self, n: usize) {
        let Some(worker) = self.worker else { return };
        if n == 0 {
            return;
        }
        let now = Instant::now();
        let mut state = lock(&self.manager.0.state);
        if let Some(host) = state.hosts.get_mut(&self.host) {
            host.rate.add(n as u64, now);
        }
        let mut task = lock(&self.monitor.0);
        task.stats
            .first_byte_ms
            .get_or_insert(self.started.elapsed().as_secs_f64() * 1000.);
        if task.data(worker, n as u64, now) {
            self.manager.0.changed.notify_waiters();
        }
    }
    pub fn failed(&self) {
        lock(&self.monitor.0).connection_error();
    }
    fn headers(&mut self, r: &Response) -> bool {
        let status = r.status().as_u16();
        let delay = r
            .headers()
            .get(RETRY_AFTER)
            .and_then(|h| h.to_str().ok())
            .and_then(parse_after);
        let overload = matches!(status, 429 | 503);
        let mut state = lock(&self.manager.0.state);
        let mut task = lock(&self.monitor.0);
        let ms = self.started.elapsed().as_secs_f64() * 1000.;
        let m = &mut task.stats;
        if let Some(info) = r
            .extensions()
            .get::<hyper_util::client::legacy::connect::HttpInfo>()
        {
            m.tcp_observations += 1;
            let key = (info.local_addr(), info.remote_addr());
            if let Some(index) = state.endpoints.iter().position(|p| *p == key) {
                m.reused_endpoints += 1;
                state.endpoints.remove(index);
            } else if state.endpoints.len() == 1024 {
                state.endpoints.pop_front();
            }
            state.endpoints.push_back(key);
        }
        m.header_latency_ms = Some(m.header_latency_ms.map_or(ms, |old| old * 0.8 + ms * 0.2));
        self.h2 = r.version() == Version::HTTP_2;
        if self.h2 {
            m.http2 += 1;
            m.active_h2_streams += 1;
            m.peak_h2_streams = m.peak_h2_streams.max(m.active_h2_streams);
        } else {
            m.http1 += 1;
        }
        if status >= 400 {
            m.http_errors += 1;
        }
        if !overload && retryable(&Error::Http(status)) && delay.is_none() {
            task.failure(false);
        }
        if overload || (delay.is_some() && retryable(&Error::Http(status))) {
            task.failure(true);
            let wait = delay.unwrap_or(Duration::from_secs(1));
            let host = state.hosts.get_mut(&self.host).expect("active host");
            if host.wait().is_none_or(|(remaining, _)| wait > remaining) {
                host.blocked = Some((Instant::now(), wait, status));
            }
            return wait <= MAX_WAIT;
        }
        true
    }
}
pub(crate) async fn redirect_wait(
    response: Exchange,
    token: &CancellationToken,
) -> Result<(), Error> {
    let delay = response
        .headers()
        .get(RETRY_AFTER)
        .and_then(|h| h.to_str().ok())
        .and_then(parse_after);
    let status = response.status().as_u16();
    drop(response);
    if let Some(d) = delay {
        if d > MAX_WAIT {
            return Err(Error::Http(status));
        }
        wait(d, token).await?;
    }
    Ok(())
}
fn parse_after(s: &str) -> Option<Duration> {
    let s = s.trim();
    if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) {
        return Some(Duration::from_secs(s.parse().unwrap_or(u64::MAX)));
    }
    httpdate::parse_http_date(s)
        .ok()
        .map(|d| d.duration_since(SystemTime::now()).unwrap_or_default())
}
fn retryable(e: &Error) -> bool {
    matches!(
        e,
        Error::Timeout(_)
            | Error::Interrupted
            | Error::Network("body" | "request" | "transient connect")
            | Error::Http(408 | 429 | 500 | 502 | 503 | 504)
    )
}
async fn wait(delay: Duration, token: &CancellationToken) -> Result<(), Error> {
    tokio::select! {biased;
        _=token.cancelled()=>Err(Error::Cancelled),
        _=tokio::time::sleep(delay)=>Ok(()),
    }
}
impl Transport {
    /// A scheduling hint only. Admission rechecks the limits atomically.
    pub fn can_add_worker(&self, url: &Url, scheduled: usize) -> bool {
        let Some(name) = url.host_str() else {
            return false;
        };
        let state = lock(&self.manager.0.state);
        let task = lock(&self.monitor.0);
        scheduled < usize::from(task.stats.limit)
            && state.active < self.manager.0.global
            && state
                .hosts
                .get(name)
                .is_none_or(|h| h.active < self.manager.0.host && h.wait().is_none())
    }
    pub fn monitor(&self) -> NetworkMonitor {
        self.monitor.clone()
    }
    async fn acquire(
        &self,
        url: &Url,
        worker: Option<usize>,
        token: &CancellationToken,
    ) -> Result<Guard, Error> {
        let queued = Instant::now();
        let name = url.host_str().ok_or(Error::InvalidSource)?;
        let manager = &self.manager.0;
        loop {
            if token.is_cancelled() {
                return Err(Error::Cancelled);
            }
            let changed = manager.changed.notified();
            let delay = {
                let mut state = lock(&manager.state);
                if state.hosts.len() >= 1024 && !state.hosts.contains_key(name) {
                    state
                        .hosts
                        .retain(|_, h| h.active > 0 || h.wait().is_some());
                    if state.hosts.len() >= 1024 {
                        return Err(Error::Busy);
                    }
                }
                let global = state.active;
                let host = state.hosts.entry(name.to_owned()).or_default();
                if let Some((delay, status)) = host.wait() {
                    if delay > MAX_WAIT {
                        return Err(Error::Http(status));
                    }
                    Some(delay)
                } else {
                    let mut task = lock(&self.monitor.0);
                    if global < manager.global
                        && host.active < manager.host
                        && task.stats.active_requests < task.stats.limit
                    {
                        let started = Instant::now();
                        if worker.is_some() {
                            host.rate.start(started);
                        }
                        host.active += 1;
                        state.active += 1;
                        task.stats.admission_wait += started.duration_since(queued);
                        task.start(worker, started);
                        return Ok(Guard {
                            manager: self.manager.clone(),
                            monitor: self.monitor.clone(),
                            worker,
                            started,
                            h2: false,
                            host: name.to_owned(),
                        });
                    }
                    None
                }
            };
            if let Some(d) = delay {
                wait(d, token).await?
            } else {
                tokio::select! {_=token.cancelled()=>return Err(Error::Cancelled),_=changed=>{}}
            }
        }
    }
    pub async fn retry(
        &self,
        error: Error,
        attempt: u32,
        token: &CancellationToken,
    ) -> Result<(), Error> {
        if !retryable(&error) || !self.monitor.reserve_retry() {
            return Err(error);
        }
        let base = 100u64 << attempt.min(5);
        wait(
            Duration::from_millis(rand::random_range(base / 2..=base)),
            token,
        )
        .await
    }
    pub(crate) async fn exchange(
        &self,
        request: RequestBuilder,
        url: &Url,
        worker: Option<usize>,
        token: &CancellationToken,
    ) -> Result<Exchange, Error> {
        let mut attempt = 0;
        loop {
            let mut guard = self.acquire(url, worker, token).await?;
            let req = request.try_clone().ok_or(Error::InvalidSource)?;
            let result = tokio::select! {biased;
                _=token.cancelled()=>return Err(Error::Cancelled),
                r=req.send()=>r.map_err(classify)
            };
            let error = match result {
                Ok(response) => {
                    let can_wait = guard.headers(&response);
                    let error = Error::Http(response.status().as_u16());
                    if !can_wait || !retryable(&error) {
                        return Ok(Exchange { response, guard });
                    }
                    error
                }
                Err(e) => {
                    guard.failed();
                    e
                }
            };
            drop(guard);
            self.retry(error, attempt, token).await?;
            attempt += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retry_after_and_failure_policy() {
        assert_eq!(parse_after(" 120 "), Some(Duration::from_secs(120)));
        assert_eq!(
            parse_after("Sun, 06 Nov 1994 08:49:37 GMT"),
            Some(Duration::ZERO)
        );
        assert_eq!(parse_after("invalid"), None);
        let date = httpdate::fmt_http_date(SystemTime::now() + Duration::from_secs(30));
        assert!(parse_after(&date).unwrap() > Duration::from_secs(27));
        for code in [401, 403, 404, 412, 416, 501] {
            assert!(!retryable(&Error::Http(code)))
        }
        for code in [408, 429, 500, 502, 503, 504] {
            assert!(retryable(&Error::Http(code)))
        }
        assert!(!retryable(&Error::Network("connect/TLS")));
    }
}
