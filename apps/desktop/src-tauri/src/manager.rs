use crate::{
    media::MediaJobs,
    network::{HeaderSetting, OptionsStore},
    organize::{self, Duplicate},
    secrets::Secrets,
    settings::{self, DesktopSettings},
    tray,
};
use download_engine::{
    ConnectionManager, Control, DiskConfig, DownloadTask, DynamicConfig, Engine, EngineStatus,
    JobDetails, NetworkMonitor, Progress, SegmentProgress, Store, redact_url, safe_component,
};
use download_engine::{SpeedLimit, checksum::Checksum};
use serde::{Deserialize, Serialize};
use shared_types::{DownloadConfig, DownloadError, NetworkConfig};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    num::{NonZeroU16, NonZeroU64},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::{Mutex, Notify, RwLock, oneshot, watch};
use url::Url;

const MAX_HISTORY_POINTS: usize = 120;
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeedPoint {
    pub ts_ms: u64,
    pub bps: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadSnapshot {
    pub id: u64,
    pub file_name: String,
    pub destination: String,
    pub source_redacted: Option<String>,
    pub state: String,
    pub written: u64,
    pub total: Option<u64>,
    pub current_bps: Option<f64>,
    pub avg_bps: Option<f64>,
    pub eta_seconds: Option<f64>,
    pub elapsed_ms: u64,
    pub active_workers: u16,
    pub worker_limit: u16,
    pub max_workers: u16,
    pub retries: u16,
    pub retry_budget: u16,
    pub retry_rate: f64,
    pub needs_url: bool,
    pub error: Option<String>,
    pub sha256: Option<String>,
    pub segments: Vec<SegmentProgress>,
    pub speed_history: Vec<SpeedPoint>,
    pub queue_position: Option<usize>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressBatch {
    pub ts_ms: u64,
    pub aggregate_bps: f64,
    pub aggregate_point: SpeedPoint,
    pub items: Vec<DownloadSnapshot>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadNotification {
    pub id: u64,
    pub file_name: String,
    pub kind: String,
    pub message: String,
}

/// Media jobs that reached Completed or Failed since `seen` was last
/// updated (a job first seen already finished counts too, as it was added
/// and finished between two looks). Updates `seen`.
/// Smallest file split without ETag or Last-Modified when the setting is on.
const UNVALIDATED_MIN: u64 = 8 * 1024 * 1024;

pub(crate) fn media_ended(
    seen: &mut HashMap<u64, String>,
    now: &[DownloadSnapshot],
) -> Vec<DownloadSnapshot> {
    now.iter()
        .filter(|s| {
            seen.insert(s.id, s.state.clone()).as_deref() != Some(s.state.as_str())
                && matches!(s.state.as_str(), "Completed" | "Failed")
        })
        .cloned()
        .collect()
}

/// Notifications for media jobs that just ended, as the settings allow.
pub(crate) fn media_notes(
    ended: &[DownloadSnapshot],
    cfg: &crate::settings::DesktopSettings,
) -> Vec<DownloadNotification> {
    let vi = cfg.language == "vi";
    let mut notes = Vec::new();
    for s in ended {
        let note = |kind: &str, message: String| DownloadNotification {
            id: s.id,
            file_name: s.file_name.clone(),
            kind: kind.into(),
            message,
        };
        match s.state.as_str() {
            "Completed" if cfg.notify_on_complete => notes.push(note(
                "completed",
                if vi {
                    "Tải xuống hoàn tất"
                } else {
                    "Download completed"
                }
                .into(),
            )),
            "Failed" if cfg.notify_on_error => notes.push(note(
                "error",
                s.error.clone().unwrap_or_else(|| {
                    if vi {
                        "Tải xuống thất bại"
                    } else {
                        "Download failed"
                    }
                    .into()
                }),
            )),
            _ => {}
        }
    }
    notes
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AddDownloadRequest {
    pub url: String,
    pub directory: Option<String>,
    pub file_name: Option<String>,
    pub workers: Option<u16>,
    pub adaptive: Option<bool>,
    pub dynamic: Option<bool>,
    pub max_retries: Option<u16>,
    pub expected_sha256: Option<String>,
    pub start_immediately: Option<bool>,
    /// `algorithm:hex` or bare hex (MD5, SHA-1, SHA-256, SHA-512).
    pub checksum: Option<String>,
    /// "global" (default), "system", "direct" or "manual".
    pub proxy_mode: Option<String>,
    pub proxy_url: Option<String>,
    pub proxy_user: Option<String>,
    /// Saved to Windows Credential Manager, never persisted elsewhere.
    pub proxy_password: Option<String>,
    pub user_agent: Option<String>,
    /// Authorization and Cookie values go to secure storage.
    pub headers: Option<Vec<HeaderSetting>>,
    pub speed_limit_kib: Option<u64>,
    pub duplicate: Option<Duplicate>,
    /// Required to replace an existing file.
    pub confirm_overwrite: Option<bool>,
    /// Add without queueing (batch import "add paused"). Not settable over IPC.
    #[serde(skip)]
    pub(crate) add_paused: bool,
}

pub(crate) struct ActiveRun {
    pub(crate) control: Control,
    progress_rx: watch::Receiver<Option<Progress>>,
    segments_rx: watch::Receiver<Vec<SegmentProgress>>,
    monitor: Option<NetworkMonitor>,
    started: Instant,
    delete_on_cancel: bool,
    pub(crate) speed: SpeedLimit,
}

pub(crate) struct ManagedJob {
    pub(crate) snapshot: DownloadSnapshot,
    volatile_url: Option<String>,
    dynamic: bool,
    pub(crate) active: Option<ActiveRun>,
    pub(crate) auto_retries: u8,
}

pub(crate) struct Inner {
    next_id: u64,
    pub(crate) jobs: HashMap<u64, ManagedJob>,
    pub(crate) queue: VecDeque<u64>,
    pub(crate) reserved_destinations: HashSet<String>,
    aggregate_history: VecDeque<SpeedPoint>,
    /// Paused by the schedule, resumed when its window opens.
    pub(crate) schedule_held: HashSet<u64>,
    /// Failed downloads waiting for their automatic retry.
    pub(crate) retry_waiting: HashSet<u64>,
}

#[derive(Clone)]
pub struct DownloadManager {
    pub(crate) data_dir: PathBuf,
    pub(crate) store: Store,
    pub(crate) settings: Arc<RwLock<DesktopSettings>>,
    connections: ConnectionManager,
    engine: Arc<RwLock<Engine>>,
    status_engine: Arc<Engine>,
    pub(crate) inner: Arc<Mutex<Inner>>,
    pub(crate) notify: Arc<Notify>,
    pub(crate) app: AppHandle,
    quitting: Arc<AtomicBool>,
    /// Set while an update installs: nothing new starts from the queue.
    updating: Arc<AtomicBool>,
    pub(crate) media: MediaJobs,
    pub(crate) secrets: Secrets,
    pub(crate) options: OptionsStore,
    /// Shared by every engine this manager builds.
    pub(crate) global_speed: SpeedLimit,
    /// Set only after the user confirmed "shut down when done".
    pub(crate) shutdown_armed: Arc<AtomicBool>,
    /// Wakes the background pump (used where calling pump_queue directly
    /// would make the future types recursive).
    pub(crate) pump: Arc<Notify>,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn dest_key(path: &Path) -> String {
    #[cfg(windows)]
    {
        path.to_string_lossy().to_lowercase()
    }
    #[cfg(not(windows))]
    {
        path.to_string_lossy().into_owned()
    }
}

fn validate_max_retries(retries: u16) -> Result<u16, String> {
    if retries > 20 {
        return Err("Max retries must be between 0 and 20".into());
    }
    Ok(retries)
}

fn parse_sha256(raw: Option<&str>) -> Result<Option<[u8; 32]>, String> {
    let Some(s) = raw.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    if s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Expected SHA-256 digest of exactly 64 hexadecimal digits".into());
    }
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16)
            .map_err(|_| "Invalid hexadecimal SHA-256 digest".to_owned())?;
    }
    Ok(Some(out))
}

pub(crate) fn derive_file_name(url: &Url, requested: Option<&str>) -> Result<String, String> {
    if let Some(name) = requested.map(str::trim).filter(|s| !s.is_empty()) {
        if !safe_component(name) {
            return Err(
                "Invalid file name. Avoid path separators, reserved names, and control characters."
                    .into(),
            );
        }
        return Ok(name.to_owned());
    }
    let candidate = url
        .path_segments()
        .and_then(|mut s| s.next_back())
        .filter(|s| !s.is_empty())
        .unwrap_or("download.bin");
    if safe_component(candidate) {
        return Ok(candidate.to_owned());
    }
    Ok("download.bin".into())
}

fn unique_destination_avoiding(dir: &Path, file_name: &str, reserved: &HashSet<String>) -> PathBuf {
    let first = dir.join(file_name);
    if !first.exists() && !reserved.contains(&dest_key(&first)) {
        return first;
    }
    let stem = Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("download");
    let ext = Path::new(file_name)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    for n in 1..=9999 {
        let next = if ext.is_empty() {
            format!("{stem} ({n})")
        } else {
            format!("{stem} ({n}).{ext}")
        };
        let path = dir.join(next);
        if !path.exists() && !reserved.contains(&dest_key(&path)) {
            return path;
        }
    }
    dir.join(format!("{stem}-{}", now_ms()))
}

fn build_shared_engine(
    connections: &ConnectionManager,
    s: &DesktopSettings,
    speed: &SpeedLimit,
) -> Result<Engine, String> {
    let disk = DiskConfig {
        block_bytes: s.block_kib * 1024,
        memory_bytes: s.memory_mib * 1024 * 1024,
        preallocate: s.preallocate,
    };
    let jobs = NonZeroU16::new(s.max_concurrent_downloads).ok_or("Invalid concurrency")?;
    Engine::default()
        .with_disk(disk)
        .map_err(|e| format!("Invalid disk settings: {e}"))
        .map(|engine| {
            engine
                .with_connections(connections.clone(), jobs)
                .with_speed_limit(speed.clone())
        })
}

fn from_details(d: JobDetails) -> DownloadSnapshot {
    let state = if d.needs_url && d.state == "Pending" {
        "UrlRequired".to_owned()
    } else {
        d.state
    };
    DownloadSnapshot {
        id: d.id,
        file_name: d.file_name,
        destination: d.destination,
        source_redacted: d.source_redacted,
        state,
        written: d.written,
        total: d.total,
        current_bps: None,
        avg_bps: None,
        eta_seconds: None,
        elapsed_ms: 0,
        active_workers: 0,
        worker_limit: d.config.max_segments.get(),
        max_workers: d.config.max_segments.get(),
        retries: 0,
        retry_budget: d.config.max_retries,
        retry_rate: 0.0,
        needs_url: d.needs_url,
        error: None,
        sha256: d.sha256,
        segments: d.segments,
        speed_history: Vec::new(),
        queue_position: None,
        created_at: d.created_at,
        updated_at: d.updated_at,
    }
}

impl Inner {
    /// Downloads that are not done yet: queued, running, waiting for an
    /// automatic retry, or paused by the schedule until its window opens.
    pub(crate) fn has_pending_work(&self) -> bool {
        !self.queue.is_empty()
            || !self.retry_waiting.is_empty()
            || self.jobs.values().any(|j| j.active.is_some())
            || self.schedule_held.iter().any(|id| {
                self.jobs.get(id).is_some_and(|j| {
                    !matches!(
                        j.snapshot.state.as_str(),
                        "Completed" | "Cancelled" | "Failed"
                    )
                })
            })
    }
}

fn refresh_queue_positions(inner: &mut Inner) {
    for job in inner.jobs.values_mut() {
        job.snapshot.queue_position = None;
    }
    for (idx, id) in inner.queue.iter().enumerate() {
        if let Some(job) = inner.jobs.get_mut(id) {
            job.snapshot.queue_position = Some(idx + 1);
        }
    }
}

fn hex_digest(bytes: [u8; 32]) -> String {
    let mut out = String::with_capacity(64);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn is_active_state(state: &str) -> bool {
    matches!(state, "Probing" | "Downloading" | "Pausing" | "Verifying")
}

fn active_metrics(items: &[DownloadSnapshot]) -> (usize, f64) {
    let mut active = 0usize;
    let mut bps = 0.0f64;
    for i in items {
        if is_active_state(&i.state) {
            active += 1;
            bps += i.current_bps.unwrap_or(0.0);
        }
    }
    (active, bps)
}

impl DownloadManager {
    pub async fn init(app: AppHandle) -> Result<Self, String> {
        let (data_dir, loaded, db_path) = tokio::task::spawn_blocking(|| {
            let dir = settings::resolve_data_dir()?;
            let cfg = settings::load_settings(&dir)?;
            let preferred = dir.join("dkm.sqlite");
            let legacy = dir.join("velocitydm.sqlite");
            let db_path = if !preferred.exists() && legacy.exists() {
                legacy
            } else {
                preferred
            };
            Ok::<_, String>((dir, cfg, db_path))
        })
        .await
        .map_err(|_| "Initialization task panicked".to_owned())??;

        let store = Store::open(db_path)
            .await
            .map_err(|e| format!("Failed to open download store: {e}"))?;
        let details = store
            .list_details()
            .await
            .map_err(|e| format!("Failed to load persisted downloads: {e}"))?;

        let mut jobs = HashMap::new();
        let mut reserved_destinations = HashSet::new();
        let media = MediaJobs::open(data_dir.join("media.sqlite")).await?;
        let mut next_id = (store.last_reserved_id().await.map_err(|e| e.to_string())? + 1)
            .max(media.max_id().await + 1);
        for d in details {
            next_id = next_id.max(d.id + 1);
            let snap = from_details(d);
            reserved_destinations.insert(dest_key(Path::new(&snap.destination)));
            jobs.insert(
                snap.id,
                ManagedJob {
                    snapshot: snap,
                    volatile_url: None,
                    dynamic: loaded.dynamic_segmentation,
                    active: None,
                    auto_retries: 0,
                },
            );
        }

        let max_global = NonZeroU16::new(64).expect("valid global cap");
        let max_host = NonZeroU16::new(64).expect("valid host cap");
        let connections = ConnectionManager::new(max_global, max_host)
            .map_err(|e| format!("Failed to initialize connection manager: {e}"))?;
        let global_speed = SpeedLimit::default();
        global_speed
            .set(loaded.network.speed_limit_kib * 1024)
            .map_err(|e| e.to_string())?;
        let shared_engine = build_shared_engine(&connections, &loaded, &global_speed)?;
        let options_path = data_dir.join("options.sqlite");
        let options = tokio::task::spawn_blocking(move || OptionsStore::open(options_path))
            .await
            .map_err(|_| "Initialization task panicked".to_owned())??;
        // A checksum mismatch is recorded with the options; show it again.
        for job in jobs.values_mut() {
            let id = job.snapshot.id;
            let o = options.clone();
            if let Ok(Ok(Some(opts))) = tokio::task::spawn_blocking(move || o.get(id)).await
                && opts.verified == Some(false)
            {
                job.snapshot.state = "Failed".into();
                job.snapshot.error = Some(crate::features::mismatch_text(&opts));
            }
        }

        let manager = Self {
            data_dir,
            store,
            settings: Arc::new(RwLock::new(loaded)),
            connections,
            engine: Arc::new(RwLock::new(shared_engine)),
            status_engine: Arc::new(Engine::default()),
            inner: Arc::new(Mutex::new(Inner {
                next_id,
                jobs,
                queue: VecDeque::new(),
                reserved_destinations,
                aggregate_history: VecDeque::with_capacity(MAX_HISTORY_POINTS),
                schedule_held: HashSet::new(),
                retry_waiting: HashSet::new(),
            })),
            notify: Arc::new(Notify::new()),
            app,
            quitting: Arc::new(AtomicBool::new(false)),
            updating: Arc::new(AtomicBool::new(false)),
            media,
            secrets: Secrets::app(),
            options,
            global_speed,
            shutdown_armed: Arc::new(AtomicBool::new(false)),
            pump: Arc::new(Notify::new()),
        };
        manager.start_background();

        let watcher = manager.clone();
        tauri::async_runtime::spawn(async move {
            // Media jobs settle outside settle_run; announce their end here.
            let mut seen: HashMap<u64, String> = watcher
                .media
                .snapshots()
                .await
                .into_iter()
                .map(|s| (s.id, s.state))
                .collect();
            loop {
                watcher.media.changed().await;
                watcher.emit_changed().await;
                let cfg = watcher.get_settings().await;
                let now = watcher.media.snapshots().await;
                let ended = media_ended(&mut seen, &now);
                for s in ended.iter().filter(|s| s.state == "Completed") {
                    crate::complete::announce(&watcher, s).await;
                }
                for note in media_notes(&ended, &cfg) {
                    watcher.announce(note);
                }
                watcher.notify.notify_waiters();
            }
        });

        let broadcaster = manager.clone();
        tauri::async_runtime::spawn(async move {
            broadcaster.progress_loop().await;
        });

        Ok(manager)
    }

    pub fn engine_status(&self) -> EngineStatus {
        self.status_engine.status()
    }

    pub fn is_quitting(&self) -> bool {
        self.quitting.load(Ordering::Acquire)
    }

    pub async fn shutdown_gracefully(&self) {
        if self.quitting.swap(true, Ordering::AcqRel) {
            return;
        }
        let _ = self.pause_all().await;
        let _ = self.wait_idle().await;
        self.app.exit(0);
    }

    /// Before an update installs: pause every transfer, media job included,
    /// and wait until each has saved its checkpoint. Returns the jobs it
    /// paused. If one is still running at the deadline the update must not
    /// install: everything paused is resumed and an error returned.
    pub async fn quiesce_for_update(&self) -> Result<Vec<u64>, String> {
        self.updating.store(true, Ordering::Release);
        let mut ids: Vec<u64> = {
            let inner = self.inner.lock().await;
            inner
                .jobs
                .iter()
                .filter(|(_, j)| j.active.is_some())
                .map(|(&id, _)| id)
                .chain(inner.queue.iter().copied())
                .collect()
        };
        ids.extend(self.media.running_ids().await);
        ids.sort_unstable();
        ids.dedup();
        let _ = self.pause_all().await;
        if self.wait_idle().await {
            Ok(ids)
        } else {
            self.resume_after_update(ids).await;
            Err("Downloads did not stop in time; the update was not installed".into())
        }
    }

    /// The install did not start: lift the hold and restart what was paused.
    pub async fn resume_after_update(&self, ids: Vec<u64>) {
        self.updating.store(false, Ordering::Release);
        for id in ids {
            if let Err(e) = self.resume(id, None).await {
                tracing::warn!(id, error = %e, "could not resume after failed update");
            }
        }
        self.notify.notify_waiters();
    }

    /// Wait until no transfer or media job runs, at most `SHUTDOWN_TIMEOUT`.
    /// Returns whether everything stopped.
    async fn wait_idle(&self) -> bool {
        self.notify.notify_waiters();
        let deadline = tokio::time::Instant::now() + SHUTDOWN_TIMEOUT;
        loop {
            let notified = self.notify.notified();
            let active = self
                .inner
                .lock()
                .await
                .jobs
                .values()
                .filter(|j| j.active.is_some())
                .count();
            if active + self.media.running().await == 0 {
                return true;
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                tracing::warn!(active, "timeout reached with active transfers");
                return false;
            }
        }
    }

    pub(crate) async fn ffmpeg_dir(&self) -> Option<PathBuf> {
        self.get_settings().await.ffmpeg_dir.map(PathBuf::from)
    }

    pub(crate) async fn allocate_id(&self) -> u64 {
        let mut inner = self.inner.lock().await;
        let id = inner.next_id;
        inner.next_id += 1;
        id
    }

    pub async fn get_settings(&self) -> DesktopSettings {
        self.settings.read().await.clone()
    }

    pub async fn update_settings(&self, next: DesktopSettings) -> Result<DesktopSettings, String> {
        let prev = self.get_settings().await;
        let engine_changed = prev.block_kib != next.block_kib
            || prev.memory_mib != next.memory_mib
            || prev.preallocate != next.preallocate
            || prev.max_concurrent_downloads != next.max_concurrent_downloads;
        next.validate()?;
        let maybe_engine = if engine_changed {
            Some(build_shared_engine(
                &self.connections,
                &next,
                &self.global_speed,
            )?)
        } else {
            None
        };

        let data_dir = self.data_dir.clone();
        let validated = next.clone();
        tokio::task::spawn_blocking(move || settings::save_settings(&data_dir, &validated))
            .await
            .map_err(|_| "Settings task panicked".to_owned())??;
        {
            let mut guard = self.settings.write().await;
            *guard = next.clone();
        }
        if let Some(new_engine) = maybe_engine {
            let mut eng = self.engine.write().await;
            *eng = new_engine;
        }
        let _ = self.global_speed.set(next.network.speed_limit_kib * 1024);
        self.apply_desktop_settings(&prev, &next);
        if prev.language != next.language {
            tray::update_tray_language(&self.app, &next.language);
            let (active, bps) = {
                let inner = self.inner.lock().await;
                let mut count = 0usize;
                let mut rate = 0.0f64;
                for j in inner.jobs.values() {
                    if is_active_state(&j.snapshot.state) {
                        count += 1;
                        rate += j.snapshot.current_bps.unwrap_or(0.0);
                    }
                }
                (count, rate)
            };
            self.update_tray_tooltip(&next.language, active, bps);
        }
        let _ = self.app.emit("settings:changed", &next);
        self.notify.notify_waiters();
        self.pump_queue().await;
        Ok(next)
    }

    pub async fn list_downloads(&self) -> Vec<DownloadSnapshot> {
        let inner = self.inner.lock().await;
        let mut items: Vec<DownloadSnapshot> =
            inner.jobs.values().map(|j| j.snapshot.clone()).collect();
        drop(inner);
        items.extend(self.media.snapshots().await);
        items.sort_by(|a, b| b.id.cmp(&a.id));
        items
    }

    pub async fn aggregate_history(&self) -> Vec<SpeedPoint> {
        self.inner
            .lock()
            .await
            .aggregate_history
            .iter()
            .copied()
            .collect()
    }

    pub async fn get_details(&self, id: u64) -> Result<DownloadSnapshot, String> {
        if let Some(s) = self.media.get(id).await {
            return Ok(s);
        }
        let inner = self.inner.lock().await;
        inner
            .jobs
            .get(&id)
            .map(|j| j.snapshot.clone())
            .ok_or_else(|| "Download not found".into())
    }

    pub async fn add_download(&self, req: AddDownloadRequest) -> Result<DownloadSnapshot, String> {
        self.enqueue(req, None).await
    }
    pub(crate) async fn enqueue(
        &self,
        req: AddDownloadRequest,
        token: Option<String>,
    ) -> Result<DownloadSnapshot, String> {
        let s = self.get_settings().await;
        let raw_url = req.url.trim();
        let parsed = Url::parse(raw_url).map_err(|_| "Enter a valid HTTP or HTTPS URL")?;
        if !matches!(parsed.scheme(), "http" | "https")
            || !parsed.has_host()
            || !parsed.username().is_empty()
            || parsed.password().is_some()
        {
            return Err("URL must use HTTP or HTTPS without embedded credentials".into());
        }
        let checksum = match req
            .checksum
            .as_deref()
            .map(str::trim)
            .filter(|c| !c.is_empty())
        {
            Some(c) => Some(Checksum::parse(c).map_err(|e| format!("Checksum: {e}"))?),
            None => None,
        };
        let expected = match checksum.as_ref() {
            Some(c) => c.sha256(),
            None => parse_sha256(req.expected_sha256.as_deref())?,
        };
        let file_name = derive_file_name(&parsed, req.file_name.as_deref())?;
        let (task_opts, secret_values) = crate::features::task_options(&req, checksum.as_ref())?;
        let dir = match req
            .directory
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
        {
            Some(d) => PathBuf::from(d),
            None => organize::folder_for(
                Path::new(&s.download_dir),
                &file_name,
                &s.categories,
                s.organize_by_category,
            ),
        };
        if !dir.is_absolute() {
            return Err("Destination folder must be an absolute path".into());
        }

        let workers_val = req.workers.unwrap_or(s.default_workers);
        let workers = NonZeroU16::new(workers_val).ok_or("Workers must be between 1 and 64")?;
        if workers.get() > DownloadConfig::MAX_WORKERS {
            return Err("Workers must be between 1 and 64".into());
        }
        let adaptive = req.adaptive.unwrap_or(s.adaptive_concurrency);
        let dynamic = req.dynamic.unwrap_or(s.dynamic_segmentation);
        let max_retries = validate_max_retries(req.max_retries.unwrap_or(s.max_retries))?;
        let network = NetworkConfig::new(
            Duration::from_millis(DownloadConfig::CONNECT_MS),
            Duration::from_millis(DownloadConfig::IDLE_MS),
            workers,
            workers,
        )
        .map_err(|e| e.to_string())?
        .with_adaptive(adaptive);
        let config = DownloadConfig {
            network,
            max_segments: workers,
            max_retries,
        };

        // Last check before anything is reserved: Replace deletes the
        // existing file, so every other input must already be valid.
        let duplicate = req.duplicate.unwrap_or(s.duplicate);
        self.apply_duplicate_policy(
            &dir.join(&file_name),
            duplicate,
            req.confirm_overwrite.unwrap_or(false),
        )
        .await?;

        let (id, destination, reserved_key) = {
            let mut attempt = 0;
            loop {
                attempt += 1;
                let known = self.inner.lock().await.reserved_destinations.clone();
                let dir_clone = dir.clone();
                let name_clone = file_name.clone();
                let candidate = tokio::task::spawn_blocking(move || {
                    std::fs::create_dir_all(&dir_clone)
                        .map_err(|e| format!("Failed to create destination folder: {e}"))?;
                    Ok::<_, String>(unique_destination_avoiding(&dir_clone, &name_clone, &known))
                })
                .await
                .map_err(|_| "Destination resolution task panicked".to_owned())??;

                let key = dest_key(&candidate);
                let mut inner = self.inner.lock().await;
                if inner.reserved_destinations.insert(key.clone()) {
                    let id = inner.next_id;
                    inner.next_id += 1;
                    break (id, candidate, key);
                }
                if attempt >= 16 {
                    return Err("Could not reserve a unique destination path".into());
                }
            }
        };

        let actual_name = destination
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&file_name)
            .to_owned();

        let task = match DownloadTask::new(
            NonZeroU64::new(id).ok_or("Invalid task ID")?,
            raw_url,
            destination.clone(),
            config,
        ) {
            Ok(t) => t,
            Err(e) => {
                self.inner
                    .lock()
                    .await
                    .reserved_destinations
                    .remove(&reserved_key);
                return Err(e.to_string());
            }
        };
        if let Err(e) = self.save_task_options(id, task_opts, secret_values).await {
            self.inner
                .lock()
                .await
                .reserved_destinations
                .remove(&reserved_key);
            return Err(e);
        }
        if let Err(e) = self
            .store
            .insert_reserved(&task, expected, if token.is_some() { 0 } else { 10 }, token)
            .await
        {
            self.inner
                .lock()
                .await
                .reserved_destinations
                .remove(&reserved_key);
            self.forget_task_options(id).await;
            return Err(format!("Failed to register download: {e}"));
        }

        let now_sec = (now_ms() / 1000) as i64;
        let has_query = parsed.query().is_some() || parsed.fragment().is_some();
        let snap = DownloadSnapshot {
            id,
            file_name: actual_name,
            destination: destination.to_string_lossy().into_owned(),
            source_redacted: Some(redact_url(raw_url)),
            state: "Queued".to_owned(),
            written: 0,
            total: None,
            current_bps: None,
            avg_bps: None,
            eta_seconds: None,
            elapsed_ms: 0,
            active_workers: 0,
            worker_limit: workers.get(),
            max_workers: workers.get(),
            retries: 0,
            retry_budget: max_retries,
            retry_rate: 0.0,
            needs_url: false,
            error: None,
            sha256: expected.map(hex_digest),
            segments: Vec::new(),
            speed_history: Vec::new(),
            queue_position: None,
            created_at: now_sec,
            updated_at: now_sec,
        };

        {
            let mut inner = self.inner.lock().await;
            inner.jobs.insert(
                id,
                ManagedJob {
                    snapshot: snap,
                    volatile_url: has_query.then(|| raw_url.to_owned()),
                    dynamic,
                    active: None,
                    auto_retries: 0,
                },
            );
            if req.add_paused {
                if let Some(job) = inner.jobs.get_mut(&id) {
                    job.snapshot.state = "Paused".to_owned();
                }
            } else if req.start_immediately.unwrap_or(true) {
                inner.queue.push_front(id);
            } else {
                inner.queue.push_back(id);
            }
            refresh_queue_positions(&mut inner);
        }

        tracing::info!(task_id = id, workers = workers.get(), "download queued");
        self.emit_changed().await;
        self.pump_queue().await;

        self.get_details(id).await
    }

    pub async fn pause(&self, id: u64) -> Result<(), String> {
        if self.media.owns(id).await {
            return self.media.pause(id).await;
        }
        let mut changed = false;
        {
            let mut inner = self.inner.lock().await;
            let active_control = inner
                .jobs
                .get(&id)
                .ok_or("Download not found")?
                .active
                .as_ref()
                .map(|a| a.control.clone());
            if let Some(control) = active_control {
                control.pause();
                if let Some(job) = inner.jobs.get_mut(&id) {
                    job.snapshot.state = "Pausing".to_owned();
                }
                changed = true;
            } else if inner.queue.contains(&id) {
                inner.queue.retain(|q| *q != id);
                if let Some(job) = inner.jobs.get_mut(&id) {
                    job.snapshot.state = "Paused".to_owned();
                    job.snapshot.queue_position = None;
                }
                refresh_queue_positions(&mut inner);
                changed = true;
            }
        }
        if changed {
            self.emit_changed().await;
            self.pump_queue().await;
        }
        Ok(())
    }

    pub async fn resume(&self, id: u64, url: Option<String>) -> Result<(), String> {
        if self.media.owns(id).await {
            return self.media.resume(id, self.ffmpeg_dir().await).await;
        }
        let clean_url = url.map(|u| u.trim().to_owned()).filter(|u| !u.is_empty());
        if let Some(u) = &clean_url {
            let parsed = Url::parse(u).map_err(|_| "Enter a valid HTTP or HTTPS URL")?;
            if !matches!(parsed.scheme(), "http" | "https")
                || !parsed.has_host()
                || !parsed.username().is_empty()
                || parsed.password().is_some()
            {
                return Err("URL must use HTTP or HTTPS without embedded credentials".into());
            }
        }
        {
            let mut inner = self.inner.lock().await;
            let job = inner.jobs.get_mut(&id).ok_or("Download not found")?;
            if job.active.is_some() {
                return Err("Download is already active".into());
            }
            if matches!(job.snapshot.state.as_str(), "Completed" | "Cancelled") {
                return Err("Cannot resume a completed or cancelled download".into());
            }
            if let Some(u) = clean_url {
                job.snapshot.source_redacted = Some(redact_url(&u));
                job.volatile_url = Some(u);
                job.snapshot.needs_url = false;
            } else if job.snapshot.needs_url && job.volatile_url.is_none() {
                return Err("A fresh URL is required to resume this download".into());
            }
            job.snapshot.error = None;
            job.snapshot.state = "Queued".to_owned();
            if !inner.queue.contains(&id) {
                inner.queue.push_front(id);
            }
            refresh_queue_positions(&mut inner);
        }
        self.emit_changed().await;
        self.pump_queue().await;
        Ok(())
    }

    pub async fn cancel(&self, id: u64, delete_partial: bool) -> Result<(), String> {
        if self.media.owns(id).await {
            // Media temporaries are useless without the job, so they always go.
            return self.media.cancel(id).await;
        }
        let was_active = {
            let mut inner = self.inner.lock().await;
            let job = inner.jobs.get_mut(&id).ok_or("Download not found")?;
            if let Some(active) = &mut job.active {
                active.delete_on_cancel = delete_partial;
                active.control.cancel(delete_partial);
                true
            } else {
                inner.queue.retain(|q| *q != id);
                refresh_queue_positions(&mut inner);
                false
            }
        };
        if !was_active {
            self.store
                .cancel(id, delete_partial)
                .await
                .map_err(|e| format!("Failed to cancel download: {e}"))?;
            let mut inner = self.inner.lock().await;
            let mut removed_key = None;
            if let Some(job) = inner.jobs.get_mut(&id) {
                job.snapshot.state = "Cancelled".to_owned();
                job.snapshot.current_bps = None;
                job.snapshot.active_workers = 0;
                job.snapshot.queue_position = None;
                job.snapshot.updated_at = (now_ms() / 1000) as i64;
                if delete_partial {
                    job.snapshot.written = 0;
                    job.snapshot.segments.clear();
                    removed_key = Some(dest_key(Path::new(&job.snapshot.destination)));
                }
            }
            if let Some(key) = removed_key {
                inner.reserved_destinations.remove(&key);
            }
            drop(inner);
            self.emit_changed().await;
        }
        Ok(())
    }

    pub async fn remove(&self, id: u64) -> Result<(), String> {
        if self.media.owns(id).await {
            return self.media.remove(id).await;
        }
        {
            let inner = self.inner.lock().await;
            let job = inner.jobs.get(&id).ok_or("Download not found")?;
            if job.active.is_some()
                || !matches!(
                    job.snapshot.state.as_str(),
                    "Completed" | "Cancelled" | "Failed"
                )
            {
                return Err("Only completed, failed, or cancelled downloads can be removed".into());
            }
        }
        self.store
            .remove(id)
            .await
            .map_err(|e| format!("Failed to remove download record: {e}"))?;
        self.forget_task_options(id).await;
        let mut inner = self.inner.lock().await;
        if let Some(removed) = inner.jobs.remove(&id) {
            inner
                .reserved_destinations
                .remove(&dest_key(Path::new(&removed.snapshot.destination)));
        }
        inner.queue.retain(|q| *q != id);
        refresh_queue_positions(&mut inner);
        drop(inner);
        self.emit_changed().await;
        Ok(())
    }

    pub async fn pause_all(&self) -> Result<(), String> {
        self.media.pause_all().await;
        let ids: Vec<u64> = {
            let mut inner = self.inner.lock().await;
            let mut list = Vec::new();
            for (&id, job) in &mut inner.jobs {
                if let Some(active) = &job.active {
                    active.control.pause();
                    job.snapshot.state = "Pausing".to_owned();
                    list.push(id);
                }
            }
            let queued_ids: Vec<u64> = inner.queue.drain(..).collect();
            for id in queued_ids {
                if let Some(job) = inner.jobs.get_mut(&id) {
                    job.snapshot.state = "Paused".to_owned();
                    job.snapshot.queue_position = None;
                }
            }
            list
        };
        tracing::info!(paused = ids.len(), "paused all downloads");
        self.emit_changed().await;
        Ok(())
    }

    pub async fn resume_all(&self) -> Result<(), String> {
        self.media.resume_all(self.ffmpeg_dir().await).await;
        {
            let mut inner = self.inner.lock().await;
            let mut candidates: Vec<u64> = inner
                .jobs
                .iter()
                .filter(|(id, j)| {
                    j.active.is_none()
                        && matches!(j.snapshot.state.as_str(), "Paused" | "Failed")
                        && (!j.snapshot.needs_url || j.volatile_url.is_some())
                        && !inner.queue.contains(id)
                })
                .map(|(id, _)| *id)
                .collect();
            candidates.sort();
            for id in candidates {
                if let Some(job) = inner.jobs.get_mut(&id) {
                    job.snapshot.error = None;
                    job.snapshot.state = "Queued".to_owned();
                    inner.queue.push_back(id);
                }
            }
            refresh_queue_positions(&mut inner);
        }
        self.emit_changed().await;
        self.pump_queue().await;
        Ok(())
    }

    pub async fn clear_completed(&self) -> Result<usize, String> {
        let media = self.media.clear_completed().await;
        let ids: Vec<u64> = {
            let inner = self.inner.lock().await;
            inner
                .jobs
                .iter()
                .filter(|(_, j)| j.active.is_none() && j.snapshot.state == "Completed")
                .map(|(id, _)| *id)
                .collect()
        };
        let mut removed = 0usize;
        for id in ids {
            if self.store.remove(id).await.is_ok() {
                self.forget_task_options(id).await;
                let mut inner = self.inner.lock().await;
                if let Some(job) = inner.jobs.remove(&id) {
                    inner
                        .reserved_destinations
                        .remove(&dest_key(Path::new(&job.snapshot.destination)));
                }
                removed += 1;
            }
        }
        if removed > 0 {
            self.emit_changed().await;
        }
        Ok(removed + media)
    }

    pub async fn reorder_queue(&self, id: u64, direction: i8) -> Result<(), String> {
        let mut inner = self.inner.lock().await;
        let Some(pos) = inner.queue.iter().position(|q| *q == id) else {
            return Err("Download is not in the queue".into());
        };
        let target = if direction < 0 {
            pos.saturating_sub(1)
        } else {
            (pos + 1).min(inner.queue.len().saturating_sub(1))
        };
        if target != pos {
            inner.queue.swap(pos, target);
            refresh_queue_positions(&mut inner);
        }
        drop(inner);
        self.emit_changed().await;
        Ok(())
    }

    pub(crate) async fn pump_queue(&self) {
        if self.is_quitting() || self.updating.load(Ordering::Acquire) {
            return;
        }
        let s = self.get_settings().await;
        if !s.schedule.open_now() {
            return;
        }
        let base_engine = self.engine.read().await.clone();
        let cap = usize::from(s.max_concurrent_downloads.max(1));
        let mut started_jobs = Vec::new();
        {
            let mut inner = self.inner.lock().await;
            let active_count = inner.jobs.values().filter(|j| j.active.is_some()).count();
            let slots = cap.saturating_sub(active_count);
            for _ in 0..slots {
                let Some(id) = inner.queue.pop_front() else {
                    break;
                };
                let Some(job) = inner.jobs.get_mut(&id) else {
                    continue;
                };
                if job.active.is_some() {
                    continue;
                }
                let engine = if job.dynamic {
                    base_engine.clone().with_dynamic(DynamicConfig::default())
                } else {
                    base_engine.clone()
                }
                .with_unvalidated_ranges(s.split_without_validators.then_some(UNVALIDATED_MIN));
                let control = Control::default();
                let (ptx, prx) = watch::channel(None);
                let (stx, srx) = watch::channel(job.snapshot.segments.clone());
                let (mtx, mrx) = oneshot::channel();
                let url = job.volatile_url.clone();
                let speed = SpeedLimit::default();
                job.snapshot.state = "Downloading".to_owned();
                job.snapshot.error = None;
                job.snapshot.queue_position = None;
                job.active = Some(ActiveRun {
                    control: control.clone(),
                    progress_rx: prx,
                    segments_rx: srx,
                    monitor: None,
                    started: Instant::now(),
                    delete_on_cancel: false,
                    speed: speed.clone(),
                });
                started_jobs.push((id, engine, url, control, ptx, stx, mtx, mrx, speed));
            }
            refresh_queue_positions(&mut inner);
        }

        if started_jobs.is_empty() {
            return;
        }
        self.notify.notify_waiters();
        self.emit_changed().await;

        for (id, engine, url, control, ptx, stx, mtx, mrx, speed) in started_jobs {
            let mgr = self.clone();
            let mgr_mon = self.clone();
            tauri::async_runtime::spawn(async move {
                if let Ok(monitor) = mrx.await {
                    let mut inner = mgr_mon.inner.lock().await;
                    if let Some(active) = inner.jobs.get_mut(&id).and_then(|j| j.active.as_mut()) {
                        active.monitor = Some(monitor);
                    }
                }
            });
            // Boxed to keep the spawned future's type small.
            let run: std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> =
                Box::pin(async move {
                    let extras = match mgr.run_extras(id, speed).await {
                        Ok(extras) => extras,
                        Err(message) => {
                            mgr.fail_before_run(id, message).await;
                            return;
                        }
                    };
                    let result = mgr
                        .store
                        .run_with_telemetry(&engine, id, url, control, ptx, stx, mtx, extras)
                        .await;
                    mgr.finish_run(id, result).await;
                });
            tauri::async_runtime::spawn(run);
        }
    }

    pub(crate) async fn settle_run(
        &self,
        id: u64,
        result: Result<download_engine::Receipt, DownloadError>,
    ) {
        let mut notif: Option<DownloadNotification> = None;
        let mut finished: Option<DownloadSnapshot> = None;
        let cfg = self.get_settings().await;
        let notify_enabled = cfg.notify_on_complete;
        let notify_errors = cfg.notify_on_error;
        let is_vi = cfg.language == "vi";
        {
            let mut inner = self.inner.lock().await;
            let mut removed_key = None;
            if let Some(job) = inner.jobs.get_mut(&id) {
                let elapsed_ms = job.active.as_ref().map_or(job.snapshot.elapsed_ms, |a| {
                    a.started.elapsed().as_millis() as u64
                });
                let delete_on_cancel = job.active.as_ref().is_some_and(|a| a.delete_on_cancel);
                let final_segments = job.active.as_ref().map(|a| a.segments_rx.borrow().clone());
                let final_monitor = job
                    .active
                    .as_ref()
                    .and_then(|a| a.monitor.as_ref().map(NetworkMonitor::snapshot));
                job.active = None;
                job.snapshot.elapsed_ms = elapsed_ms;
                job.snapshot.current_bps = None;
                job.snapshot.eta_seconds = None;
                job.snapshot.active_workers = 0;
                job.snapshot.updated_at = (now_ms() / 1000) as i64;
                if let Some(m) = final_monitor {
                    job.snapshot.retries = m.retries;
                    job.snapshot.retry_rate = m.retry_rate;
                    job.snapshot.worker_limit = m.limit;
                }
                if let Some(segs) = final_segments
                    && !segs.is_empty()
                {
                    job.snapshot.segments = segs;
                }
                match result {
                    Ok(receipt) => {
                        let written = receipt.progress.bytes.written();
                        job.snapshot.state = "Completed".to_owned();
                        job.snapshot.written = written;
                        job.snapshot.total = receipt.progress.bytes.total().or(Some(written));
                        job.snapshot.avg_bps = receipt.progress.bytes_per_second;
                        job.snapshot.sha256 = Some(hex_digest(receipt.sha256));
                        job.snapshot.retries = receipt.retries;
                        job.snapshot.error = None;
                        job.snapshot.needs_url = false;
                        finished = Some(job.snapshot.clone());
                        if notify_enabled {
                            notif = Some(DownloadNotification {
                                id,
                                file_name: job.snapshot.file_name.clone(),
                                kind: "completed".into(),
                                message: if is_vi {
                                    "Tải xuống hoàn tất và đã xác minh SHA-256".into()
                                } else {
                                    "Download completed and SHA-256 verified".into()
                                },
                            });
                        }
                    }
                    Err(DownloadError::Paused) => {
                        job.snapshot.state = "Paused".to_owned();
                        job.snapshot.error = None;
                    }
                    Err(DownloadError::Cancelled) => {
                        job.snapshot.state = "Cancelled".to_owned();
                        job.snapshot.error = None;
                        if delete_on_cancel {
                            job.snapshot.written = 0;
                            job.snapshot.segments.clear();
                            removed_key = Some(dest_key(Path::new(&job.snapshot.destination)));
                        }
                    }
                    Err(DownloadError::UrlRequired) => {
                        job.snapshot.state = "UrlRequired".to_owned();
                        job.snapshot.needs_url = true;
                        job.snapshot.error = Some(if is_vi {
                            "Liên kết đã hết hạn. Vui lòng gia hạn URL để tiếp tục.".into()
                        } else {
                            "Authorization expired. Renew the URL to resume.".into()
                        });
                        if notify_errors {
                            notif = Some(DownloadNotification {
                                id,
                                file_name: job.snapshot.file_name.clone(),
                                kind: "warning".into(),
                                message: if is_vi {
                                    "URL đã hết hạn — cần gia hạn".into()
                                } else {
                                    "URL expired — renewal required".into()
                                },
                            });
                        }
                    }
                    Err(err) => {
                        job.snapshot.state = "Failed".to_owned();
                        job.snapshot.error = Some(err.to_string());
                        if notify_errors {
                            notif = Some(DownloadNotification {
                                id,
                                file_name: job.snapshot.file_name.clone(),
                                kind: "error".into(),
                                message: err.to_string(),
                            });
                        }
                    }
                }
            }
            if let Some(key) = removed_key {
                inner.reserved_destinations.remove(&key);
            }
        }
        self.emit_changed().await;
        if let Some(done) = finished {
            crate::complete::announce(self, &done).await;
        }
        if let Some(note) = notif {
            self.announce(note);
        }
        self.notify.notify_waiters();
    }

    /// Windows notification, in-app toast and a taskbar flash.
    fn announce(&self, note: DownloadNotification) {
        self.os_notify(&note);
        let _ = self.app.emit("downloads:notification", note);
        if let Some(win) = self.app.get_webview_window("main")
            && !win.is_focused().unwrap_or(true)
        {
            let _ = win.request_user_attention(Some(tauri::UserAttentionType::Informational));
        }
    }

    pub(crate) async fn emit_changed(&self) {
        let lang = self.get_settings().await.language;
        let items = self.list_downloads().await;
        let (active, bps) = active_metrics(&items);
        self.update_tray_tooltip(&lang, active, bps);
        let _ = self.app.emit("downloads:changed", items);
    }

    fn update_tray_tooltip(&self, lang: &str, active: usize, bps: f64) {
        if let Some(tray) = self.app.tray_by_id(tray::TRAY_ID) {
            let text = tray::format_tray_tooltip(lang, active, bps);
            let _ = tray.set_tooltip(Some(text));
        }
    }

    async fn progress_loop(&self) {
        loop {
            // Read settings before locking inner to keep lock ordering strictly acyclic.
            let cfg = self.get_settings().await;
            let cap = usize::from(cfg.max_concurrent_downloads.max(1));
            let interval = cfg.tick_interval();
            let lang = cfg.language;

            // Register notification listener before checking state to prevent lost wakeups.
            let notified = self.notify.notified();
            let (has_active, can_start_queued) = {
                let inner = self.inner.lock().await;
                let active = inner.jobs.values().filter(|j| j.active.is_some()).count();
                (
                    active > 0 || self.media.running().await > 0,
                    !self.is_quitting() && !inner.queue.is_empty() && active < cap,
                )
            };
            if can_start_queued {
                self.pump_queue().await;
                continue;
            }
            if !has_active {
                if self.is_quitting() {
                    break;
                }
                // Zero polling when no download is active.
                notified.await;
                continue;
            }

            let wake = self.notify.notified();
            tokio::select! {
                _ = tokio::time::sleep(interval) => {},
                _ = wake => continue,
            }

            let ts_ms = now_ms();
            let media = self.media.tick(ts_ms).await;
            let (batch, active_count, aggregate_bps) = {
                let mut inner = self.inner.lock().await;
                let mut aggregate_bps: f64 = media.iter().filter_map(|m| m.current_bps).sum();
                let mut active_count = media.len();
                let mut changed = media;
                for job in inner.jobs.values_mut() {
                    let Some(active) = job.active.as_ref() else {
                        continue;
                    };
                    active_count += 1;
                    if let Some(p) = *active.progress_rx.borrow() {
                        job.snapshot.written = p.bytes.written();
                        job.snapshot.total = p.bytes.total();
                        job.snapshot.current_bps = p.current_bytes_per_second;
                        job.snapshot.avg_bps = p.bytes_per_second;
                        job.snapshot.eta_seconds = p.eta_seconds;
                    }
                    let segs = active.segments_rx.borrow().clone();
                    if !segs.is_empty() {
                        job.snapshot.segments = segs;
                    }
                    if let Some(monitor) = active.monitor.as_ref() {
                        let m = monitor.snapshot();
                        job.snapshot.active_workers = m.active_workers;
                        job.snapshot.worker_limit = m.limit;
                        job.snapshot.retries = m.retries;
                        job.snapshot.retry_rate = m.retry_rate;
                    }
                    job.snapshot.elapsed_ms = active.started.elapsed().as_millis() as u64;
                    let bps = job.snapshot.current_bps.unwrap_or(0.0);
                    aggregate_bps += bps;
                    job.snapshot.speed_history.push(SpeedPoint { ts_ms, bps });
                    if job.snapshot.speed_history.len() > MAX_HISTORY_POINTS {
                        let extra = job.snapshot.speed_history.len() - MAX_HISTORY_POINTS;
                        job.snapshot.speed_history.drain(0..extra);
                    }
                    changed.push(job.snapshot.clone());
                }
                if changed.is_empty() {
                    continue;
                }
                let point = SpeedPoint {
                    ts_ms,
                    bps: aggregate_bps,
                };
                inner.aggregate_history.push_back(point);
                while inner.aggregate_history.len() > MAX_HISTORY_POINTS {
                    inner.aggregate_history.pop_front();
                }
                (
                    ProgressBatch {
                        ts_ms,
                        aggregate_bps,
                        aggregate_point: point,
                        items: changed,
                    },
                    active_count,
                    aggregate_bps,
                )
            };
            self.update_tray_tooltip(&lang, active_count, aggregate_bps);
            let _ = self.app.emit("downloads:progress", batch);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(id: u64, state: &str) -> ManagedJob {
        ManagedJob {
            snapshot: DownloadSnapshot {
                id,
                file_name: "f.bin".into(),
                destination: "C:\\f.bin".into(),
                source_redacted: None,
                state: state.into(),
                written: 0,
                total: None,
                current_bps: None,
                avg_bps: None,
                eta_seconds: None,
                elapsed_ms: 0,
                active_workers: 0,
                worker_limit: 1,
                max_workers: 1,
                retries: 0,
                retry_budget: 0,
                retry_rate: 0.0,
                needs_url: false,
                error: None,
                sha256: None,
                segments: Vec::new(),
                speed_history: Vec::new(),
                queue_position: None,
                created_at: 0,
                updated_at: 0,
            },
            volatile_url: None,
            dynamic: false,
            active: None,
            auto_retries: 0,
        }
    }

    #[test]
    fn pending_work_covers_retries_and_schedule_holds() {
        let mut inner = Inner {
            next_id: 3,
            jobs: HashMap::from([(1, job(1, "Failed")), (2, job(2, "Paused"))]),
            queue: VecDeque::new(),
            reserved_destinations: HashSet::new(),
            aggregate_history: VecDeque::new(),
            schedule_held: HashSet::new(),
            retry_waiting: HashSet::new(),
        };
        // A failed and a manually paused download are not pending.
        assert!(!inner.has_pending_work());
        // A failed download waiting for its automatic retry is.
        inner.retry_waiting.insert(1);
        assert!(inner.has_pending_work());
        inner.retry_waiting.clear();
        // So is one the schedule paused, until it ends or is removed.
        inner.schedule_held.insert(2);
        assert!(inner.has_pending_work());
        inner.jobs.get_mut(&2).unwrap().snapshot.state = "Cancelled".into();
        assert!(!inner.has_pending_work());
        inner.jobs.remove(&2);
        assert!(!inner.has_pending_work());
        inner.queue.push_back(1);
        assert!(inner.has_pending_work());
    }

    #[test]
    fn derives_safe_file_names() {
        let u = Url::parse("https://example.test/releases/app-1.0.zip?token=abc").unwrap();
        assert_eq!(derive_file_name(&u, None).unwrap(), "app-1.0.zip");
        assert_eq!(
            derive_file_name(&u, Some("custom.zip")).unwrap(),
            "custom.zip"
        );
        assert!(derive_file_name(&u, Some("../evil.exe")).is_err());
        assert!(derive_file_name(&u, Some("CON.txt")).is_err());
    }

    #[test]
    fn parses_optional_sha256_strictly() {
        assert_eq!(parse_sha256(None).unwrap(), None);
        assert_eq!(parse_sha256(Some("  ")).unwrap(), None);
        assert_eq!(
            parse_sha256(Some(&"a".repeat(64))).unwrap(),
            Some([0xaa; 32])
        );
        assert!(parse_sha256(Some("short")).is_err());
        assert!(parse_sha256(Some(&"z".repeat(64))).is_err());
    }

    #[test]
    fn validates_max_retries_bounds() {
        assert_eq!(validate_max_retries(0).unwrap(), 0);
        assert_eq!(validate_max_retries(20).unwrap(), 20);
        assert!(validate_max_retries(21).is_err());
    }

    #[test]
    fn unique_destination_avoids_existing_and_reserved_paths() {
        let dir = std::env::temp_dir().join(format!(
            "dkm-dest-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mut reserved = HashSet::new();
        let existing = dir.join("archive.zip");
        std::fs::write(&existing, b"data").unwrap();
        reserved.insert(dest_key(&dir.join("archive (1).zip")));

        let chosen = unique_destination_avoiding(&dir, "archive.zip", &reserved);
        assert_eq!(chosen, dir.join("archive (2).zip"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn ended_notes(
        seen: &mut HashMap<u64, String>,
        now: &[DownloadSnapshot],
        cfg: &crate::settings::DesktopSettings,
    ) -> Vec<DownloadNotification> {
        media_notes(&media_ended(seen, now), cfg)
    }

    #[test]
    fn media_jobs_announce_their_end_once() {
        let snap = |id, state: &str| job(id, state).snapshot;
        let mut cfg = crate::settings::DesktopSettings::default_for("C:\\D".into());
        cfg.language = "vi".into();
        let mut seen: HashMap<u64, String> = HashMap::from([(1, "Completed".into())]);
        // Already finished before DKM looked: no note.
        assert!(ended_notes(&mut seen, &[snap(1, "Completed")], &cfg).is_empty());
        assert!(ended_notes(&mut seen, &[snap(2, "Downloading")], &cfg).is_empty());
        let done = ended_notes(&mut seen, &[snap(2, "Completed")], &cfg);
        assert_eq!(done.len(), 1);
        assert_eq!(
            (done[0].kind.as_str(), done[0].message.as_str()),
            ("completed", "Tải xuống hoàn tất")
        );
        assert!(
            ended_notes(&mut seen, &[snap(2, "Completed")], &cfg).is_empty(),
            "once"
        );
        // Added and finished between two looks still counts.
        assert_eq!(
            ended_notes(&mut seen, &[snap(3, "Failed")], &cfg)[0].kind,
            "error"
        );
        cfg.notify_on_complete = false;
        assert!(ended_notes(&mut seen, &[snap(4, "Completed")], &cfg).is_empty());
    }
}
