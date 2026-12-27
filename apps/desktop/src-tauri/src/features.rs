//! Phase 14 behavior of the download manager: per-download options and
//! secrets, checksum verification, automatic retries, the schedule, the
//! confirmed shutdown, clipboard offers, imports and exports, and desktop
//! integration (autostart, notifications, opening files).
use crate::{
    batch,
    manager::{AddDownloadRequest, DownloadManager, DownloadNotification, DownloadSnapshot},
    network::{self, HeaderSetting, TaskOptions},
    organize::{self, Duplicate},
    schedule, secrets,
    settings::{self, DesktopSettings},
};
use download_engine::{RunExtras, SpeedLimit, checksum::Checksum};
use http_transport::diagnose::{self, Report};
use shared_types::DownloadError;
use std::{
    path::{Path, PathBuf},
    sync::atomic::Ordering,
    time::Duration,
};
use tauri::{Emitter, Manager};
use tokio_util::sync::CancellationToken;

pub fn mismatch_text(o: &TaskOptions) -> String {
    let alg = o
        .checksum
        .as_deref()
        .and_then(|c| Checksum::parse(c).ok())
        .map_or("checksum", |c| c.algorithm.name());
    format!("Checksum mismatch ({alg}); the file was kept for inspection")
}

/// Split a request into persisted options and the secrets to store securely.
pub fn task_options(
    req: &AddDownloadRequest,
    checksum: Option<&Checksum>,
) -> Result<(TaskOptions, Vec<(String, String)>), String> {
    let text = |v: &Option<String>| v.as_deref().map(str::trim).unwrap_or("").to_owned();
    let mode = req
        .proxy_mode
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty() && *m != "global")
        .map(str::to_owned);
    let password = text(&req.proxy_password);
    let mut secret_values = Vec::new();
    if mode.as_deref() == Some("manual") && !password.is_empty() {
        secret_values.push((String::from("\0proxy"), password));
    }
    let mut headers = Vec::new();
    for h in req.headers.iter().flatten() {
        let (name, _) = http_transport::check_header(&h.name, &h.value)
            .map_err(|e| format!("{}: {e}", h.name))?;
        // An empty saved value means "stored securely", so it cannot be a value.
        if h.value.trim().is_empty() {
            return Err(format!("{}: enter a value or remove the header", h.name));
        }
        if http_transport::is_sensitive(&name) {
            secret_values.push((name.to_string(), h.value.trim().to_owned()));
            headers.push(HeaderSetting {
                name: name.to_string(),
                value: String::new(),
            });
        } else {
            headers.push(HeaderSetting {
                name: name.to_string(),
                value: h.value.trim().to_owned(),
            });
        }
    }
    let o = TaskOptions {
        proxy_password_saved: secret_values.iter().any(|(n, _)| n == "\0proxy"),
        proxy_mode: mode,
        proxy_url: text(&req.proxy_url),
        proxy_user: text(&req.proxy_user),
        user_agent: req
            .user_agent
            .as_deref()
            .map(str::trim)
            .filter(|u| !u.is_empty())
            .map(str::to_owned),
        headers,
        speed_limit_kib: req.speed_limit_kib.unwrap_or(0),
        checksum: checksum.map(ToString::to_string),
        verified: None,
    };
    o.validate()?;
    Ok((o, secret_values))
}

/// Delay before automatic retry `attempt` (1-based): the configured delay,
/// doubled per attempt up to one hour, so failing downloads back off
/// instead of hitting the server at a fixed rate together.
fn retry_delay(base_secs: u32, attempt: u8) -> Duration {
    let factor = 1u64 << u32::from(attempt.saturating_sub(1)).min(10);
    Duration::from_secs((u64::from(base_secs) * factor).min(3600))
}

fn retryable(e: &DownloadError) -> bool {
    matches!(
        e,
        DownloadError::Timeout(_)
            | DownloadError::Network(_)
            | DownloadError::Interrupted
            | DownloadError::WorkerFailed
            | DownloadError::Http(408 | 425 | 429 | 500 | 502 | 503 | 504)
    )
}

impl DownloadManager {
    pub(crate) fn start_background(&self) {
        let m = self.clone();
        tauri::async_runtime::spawn(async move { m.schedule_loop().await });
        let m = self.clone();
        tauri::async_runtime::spawn(async move { m.clipboard_loop().await });
        let m = self.clone();
        tauri::async_runtime::spawn(async move {
            loop {
                m.pump.notified().await;
                m.pump_queue().await;
            }
        });
    }

    pub(crate) async fn save_task_options(
        &self,
        id: u64,
        opts: TaskOptions,
        secret_values: Vec<(String, String)>,
    ) -> Result<(), String> {
        let store = self.options.clone();
        let accounts: Vec<String> = secret_values
            .iter()
            .map(|(name, _)| {
                if name == "\0proxy" {
                    secrets::task_proxy(id)
                } else {
                    secrets::task_header(id, name)
                }
            })
            .collect();
        let saved = self
            .secrets
            .run(move |s| {
                let result = accounts
                    .iter()
                    .zip(&secret_values)
                    .try_for_each(|(account, (_, value))| s.set(account, value))
                    .and_then(|()| store.put(id, &opts));
                if result.is_err() {
                    // Nothing refers to these secrets now; never leave them behind.
                    for account in &accounts {
                        if s.delete(account).is_err() {
                            tracing::warn!(task_id = id, "could not remove a saved secret");
                        }
                    }
                }
                result
            })
            .await;
        if saved.is_err() {
            self.forget_task_options(id).await;
        }
        saved
    }

    pub(crate) async fn forget_task_options(&self, id: u64) {
        let store = self.options.clone();
        if let Err(e) = self.secrets.run(move |s| store.remove(id, s)).await {
            tracing::warn!(task_id = id, error = %e, "could not remove download options");
        }
    }

    async fn task_options_of(&self, id: u64) -> Result<Option<TaskOptions>, String> {
        let store = self.options.clone();
        tokio::task::spawn_blocking(move || store.get(id))
            .await
            .map_err(|_| "Options task failed".to_owned())?
    }

    /// The profile (with secrets) and live speed limit for one run.
    pub(crate) async fn run_extras(&self, id: u64, speed: SpeedLimit) -> Result<RunExtras, String> {
        let global = self.get_settings().await.network;
        let opts = self.task_options_of(id).await?;
        if let Some(o) = &opts {
            speed
                .set(o.speed_limit_kib * 1024)
                .map_err(|e| e.to_string())?;
        }
        let profile = self
            .secrets
            .run(move |s| network::resolve(&global, opts.as_ref(), id, s))
            .await?;
        Ok(RunExtras {
            profile,
            speed_limit: speed,
        })
    }

    pub(crate) async fn fail_before_run(&self, id: u64, message: String) {
        self.settle_run(id, Err(DownloadError::InvalidSetting("network settings")))
            .await;
        if let Some(job) = self.inner.lock().await.jobs.get_mut(&id) {
            job.snapshot.error = Some(message);
        }
        self.emit_changed().await;
    }

    /// Settle a finished run: verify a non-SHA-256 checksum, retry transient
    /// failures automatically, and shut down when armed and idle.
    pub(crate) async fn finish_run(
        &self,
        id: u64,
        result: Result<download_engine::Receipt, DownloadError>,
    ) {
        let mut mismatch = None;
        if result.is_ok()
            && let Ok(Some(mut o)) = self.task_options_of(id).await
            && let Some(sum) = o.checksum.as_deref().and_then(|c| Checksum::parse(c).ok())
            && sum.sha256().is_none()
        {
            let dest = self.get_details(id).await.map(|d| d.destination);
            let checked = match dest {
                Ok(d) => sum
                    .verify(Path::new(&d), &CancellationToken::new())
                    .await
                    .map_err(|e| format!("The checksum could not be verified: {e}")),
                Err(e) => Err(format!("The checksum could not be verified: {e}")),
            };
            match checked {
                Ok(ok) => {
                    o.verified = Some(ok);
                    let store = self.options.clone();
                    let saved = o.clone();
                    let _ = tokio::task::spawn_blocking(move || store.put(id, &saved)).await;
                    if !ok {
                        mismatch = Some(mismatch_text(&o));
                    }
                }
                // A read error is not a mismatch; report it as it is.
                Err(text) => mismatch = Some(text),
            }
        }
        let retry = matches!(&result, Err(e) if retryable(e));
        if let Some(text) = mismatch {
            self.settle_run(id, Err(DownloadError::Integrity)).await;
            if let Some(job) = self.inner.lock().await.jobs.get_mut(&id) {
                job.snapshot.error = Some(text);
            }
            self.emit_changed().await;
        } else {
            let done = result.is_ok();
            self.settle_run(id, result).await;
            if done && let Some(job) = self.inner.lock().await.jobs.get_mut(&id) {
                job.auto_retries = 0;
            }
        }
        if retry {
            self.schedule_auto_retry(id).await;
        }
        self.check_shutdown().await;
    }

    async fn schedule_auto_retry(&self, id: u64) {
        let s = self.get_settings().await;
        let attempt = {
            let mut inner = self.inner.lock().await;
            let Some(job) = inner.jobs.get_mut(&id) else {
                return;
            };
            if job.snapshot.state != "Failed" || job.auto_retries >= s.auto_retry_attempts {
                return;
            }
            job.auto_retries += 1;
            let attempt = job.auto_retries;
            // Counts as pending work, so an armed shutdown waits for it.
            inner.retry_waiting.insert(id);
            attempt
        };
        let delay = retry_delay(s.auto_retry_delay_secs, attempt);
        tracing::info!(
            task_id = id,
            attempt,
            delay_s = delay.as_secs(),
            "automatic retry scheduled"
        );
        let m = self.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(delay).await;
            let requeued = !m.is_quitting() && m.requeue(id).await;
            m.inner.lock().await.retry_waiting.remove(&id);
            if requeued {
                m.emit_changed().await;
                m.pump.notify_one();
            } else {
                // The retry was dropped (removed, resumed or quitting).
                m.check_shutdown().await;
            }
        });
    }

    /// Put a failed download back in the queue; true when it was requeued.
    async fn requeue(&self, id: u64) -> bool {
        let mut inner = self.inner.lock().await;
        let Some(job) = inner.jobs.get_mut(&id) else {
            return false;
        };
        if job.snapshot.state != "Failed" || job.active.is_some() {
            return false;
        }
        job.snapshot.error = None;
        job.snapshot.state = "Queued".into();
        if !inner.queue.contains(&id) {
            inner.queue.push_back(id);
        }
        true
    }

    pub(crate) async fn apply_duplicate_policy(
        &self,
        target: &Path,
        policy: Duplicate,
        confirmed: bool,
    ) -> Result<(), String> {
        let key = target.to_string_lossy().to_lowercase();
        let reserved = self.inner.lock().await.reserved_destinations.contains(&key);
        let path = target.to_owned();
        let exists = tokio::task::spawn_blocking(move || path.exists())
            .await
            .unwrap_or(true);
        let name = target
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        match organize::duplicate_action(policy, &name, exists, reserved, confirmed)? {
            organize::DuplicateAction::Proceed => Ok(()),
            organize::DuplicateAction::Replace => {
                let path = target.to_owned();
                tokio::task::spawn_blocking(move || std::fs::remove_file(path))
                    .await
                    .map_err(|_| "File task failed".to_owned())?
                    .map_err(|e| format!("Could not replace {name}: {e}"))
            }
        }
    }

    /// Change a download's speed limit, live when it is running.
    pub async fn set_task_speed(&self, id: u64, kib: u64) -> Result<(), String> {
        network::check_speed(kib)?;
        let mut o = self.task_options_of(id).await?.unwrap_or_default();
        o.speed_limit_kib = kib;
        let store = self.options.clone();
        tokio::task::spawn_blocking(move || store.put(id, &o))
            .await
            .map_err(|_| "Options task failed".to_owned())??;
        if let Some(active) = self
            .inner
            .lock()
            .await
            .jobs
            .get(&id)
            .and_then(|j| j.active.as_ref())
        {
            active.speed.set(kib * 1024).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub async fn task_speed(&self, id: u64) -> Result<u64, String> {
        Ok(self
            .task_options_of(id)
            .await?
            .map_or(0, |o| o.speed_limit_kib))
    }

    /// Save (or with None, delete) the global proxy password.
    pub async fn set_proxy_password(
        &self,
        password: Option<String>,
    ) -> Result<DesktopSettings, String> {
        let saved = password.as_deref().is_some_and(|p| !p.is_empty());
        self.secrets
            .run(move |s| match password.filter(|p| !p.is_empty()) {
                Some(p) => s.set(secrets::GLOBAL_PROXY, &p),
                None => s.delete(secrets::GLOBAL_PROXY),
            })
            .await?;
        let mut next = self.get_settings().await;
        next.network.proxy_password_saved = saved;
        self.update_settings(next).await
    }

    /// Diagnose `url` with the given (unsaved) network settings, using the
    /// saved password when `use_saved_password` and none is typed.
    pub async fn diagnose(
        &self,
        url: String,
        net: network::NetworkSettings,
        password: Option<String>,
    ) -> Result<Report, String> {
        net.validate()?;
        let pw = match password.filter(|p| !p.is_empty()) {
            Some(p) => Some(p),
            None if net.proxy_password_saved => {
                self.secrets.run(|s| s.get(secrets::GLOBAL_PROXY)).await?
            }
            None => None,
        };
        let mut n = net;
        n.proxy_password_saved = false;
        let profile = {
            let mut p = network::resolve(&n, None, 0, &crate::secrets::Secrets::new("unused"))?;
            if let (Some(pw), http_transport::ProxyMode::Manual(_)) = (pw, &p.proxy) {
                p.proxy = http_transport::ProxyMode::Manual(
                    http_transport::Proxy::new(&n.proxy_url, Some(&n.proxy_user), Some(&pw))
                        .map_err(|e| e.to_string())?,
                );
            }
            p
        };
        Ok(diagnose::diagnose(
            &url,
            &profile,
            None,
            Duration::from_secs(10),
            &CancellationToken::new(),
        )
        .await)
    }

    pub async fn export_settings(&self, path: PathBuf) -> Result<(), String> {
        let text = settings::export_settings(&self.get_settings().await)?;
        write_file(path, text).await
    }

    pub async fn import_settings(&self, path: PathBuf) -> Result<DesktopSettings, String> {
        let text = read_file(path, 1024 * 1024).await?;
        let imported = settings::import_settings(&text)?;
        self.update_settings(imported).await
    }

    pub async fn export_history(&self, path: PathBuf, csv: bool) -> Result<usize, String> {
        let rows: Vec<batch::HistoryRow> = self
            .list_downloads()
            .await
            .into_iter()
            .map(|d: DownloadSnapshot| batch::HistoryRow {
                id: d.id,
                file_name: d.file_name,
                destination: d.destination,
                source: d.source_redacted.unwrap_or_default(),
                state: d.state,
                size: d.total,
                sha256: d.sha256,
                created_at: d.created_at,
                updated_at: d.updated_at,
            })
            .collect();
        let n = rows.len();
        write_file(path, batch::export_history(&rows, csv)?).await?;
        Ok(n)
    }

    pub async fn preview_import(&self, path: PathBuf) -> Result<batch::ImportPreview, String> {
        let csv = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("csv"));
        let text = read_file(path, batch::MAX_IMPORT_BYTES).await?;
        Ok(batch::parse_import(&text, csv))
    }

    /// Queue the previewed rows. Each failure is reported with its line.
    pub async fn import_rows(
        &self,
        rows: Vec<batch::ImportRow>,
        start: bool,
    ) -> Result<Vec<batch::ImportIssue>, String> {
        if rows.len() > batch::MAX_ROWS {
            return Err("Too many rows".into());
        }
        let mut issues = Vec::new();
        for r in rows {
            let req = AddDownloadRequest {
                url: r.url,
                directory: r.directory,
                file_name: r.file_name,
                checksum: r.checksum,
                start_immediately: Some(start),
                add_paused: !start,
                ..Default::default()
            };
            if let Err(message) = self.enqueue(req, None).await {
                issues.push(batch::ImportIssue {
                    line: r.line,
                    message,
                });
            }
        }
        Ok(issues)
    }

    /// Open a completed download with its default application. Programs and
    /// scripts are never opened without the user's explicit confirmation.
    pub async fn open_download(&self, id: u64, confirmed: bool) -> Result<(), String> {
        use tauri_plugin_opener::OpenerExt;
        let d = self.get_details(id).await?;
        if d.state != "Completed" {
            return Err("Only completed downloads can be opened".into());
        }
        let path = PathBuf::from(&d.destination);
        if organize::is_executable(&path) && !confirmed {
            return Err("confirm-executable".into());
        }
        let p = path.clone();
        if !tokio::task::spawn_blocking(move || p.is_file())
            .await
            .unwrap_or(false)
        {
            return Err("The file no longer exists".into());
        }
        self.app
            .opener()
            .open_path(path.to_string_lossy(), None::<&str>)
            .map_err(|e| format!("Could not open the file: {e}"))
    }

    /// Arm "shut down when all downloads finish". The UI must confirm first.
    pub async fn arm_shutdown(&self, enabled: bool, confirmed: bool) -> Result<(), String> {
        if enabled && !confirmed {
            return Err("Shutting down requires confirmation".into());
        }
        // Arming only waits for running work to end; it never shuts down an
        // idle machine, so there must be something to wait for.
        if enabled && !self.has_pending_work().await {
            return Err("Nothing is downloading; shutdown was not scheduled".into());
        }
        self.shutdown_armed.store(enabled, Ordering::Release);
        let _ = self.app.emit("shutdown:armed", enabled);
        Ok(())
    }

    /// Disarm, and cancel a Windows shutdown that is already counting down.
    pub async fn cancel_shutdown(&self) -> Result<(), String> {
        self.shutdown_armed.store(false, Ordering::Release);
        let _ = self.app.emit("shutdown:armed", false);
        let program = schedule::shutdown_program()?;
        let _ = tokio::process::Command::new(program)
            .args(schedule::abort_args())
            .status()
            .await;
        Ok(())
    }

    async fn has_pending_work(&self) -> bool {
        let busy = self.inner.lock().await.has_pending_work();
        busy || self.media.running().await > 0
    }

    async fn check_shutdown(&self) {
        if !self.shutdown_armed.load(Ordering::Acquire) || self.is_quitting() {
            return;
        }
        if self.has_pending_work().await {
            return;
        }
        if !self.shutdown_armed.swap(false, Ordering::AcqRel) {
            return;
        }
        let Ok(program) = schedule::shutdown_program() else {
            return;
        };
        tracing::info!(
            grace_s = schedule::SHUTDOWN_GRACE_SECS,
            "all downloads finished; shutting down"
        );
        match tokio::process::Command::new(program)
            .args(schedule::shutdown_args())
            .status()
            .await
        {
            Ok(status) if status.success() => {
                let _ = self
                    .app
                    .emit("shutdown:started", schedule::SHUTDOWN_GRACE_SECS);
            }
            Ok(status) => tracing::warn!(code = ?status.code(), "shutdown command failed"),
            Err(e) => tracing::warn!(error = %e, "shutdown command failed"),
        }
    }

    /// Pause downloads when the schedule window closes; resume them when it opens.
    async fn schedule_loop(&self) {
        let mut was_open = self.get_settings().await.schedule.open_now();
        loop {
            tokio::time::sleep(Duration::from_secs(20)).await;
            if self.is_quitting() {
                return;
            }
            let open = self.get_settings().await.schedule.open_now();
            if open == was_open {
                continue;
            }
            was_open = open;
            if open {
                let held: Vec<u64> = self.inner.lock().await.schedule_held.drain().collect();
                tracing::info!(resumed = held.len(), "schedule window opened");
                for id in held {
                    let _ = self.resume(id, None).await;
                }
                self.pump_queue().await;
            } else {
                let mut inner = self.inner.lock().await;
                let running: Vec<u64> = inner
                    .jobs
                    .iter()
                    .filter_map(|(id, j)| j.active.as_ref().map(|a| (*id, a.control.clone())))
                    .map(|(id, c)| {
                        c.pause();
                        id
                    })
                    .collect();
                tracing::info!(paused = running.len(), "schedule window closed");
                inner.schedule_held.extend(running);
                drop(inner);
                self.emit_changed().await;
            }
            let _ = self.app.emit("schedule:changed", open);
        }
    }

    /// Offer downloads for links copied to the clipboard. Opt-in; nothing is
    /// started without the user accepting the offer.
    async fn clipboard_loop(&self) {
        use tauri_plugin_clipboard_manager::ClipboardExt;
        // None until the first read, so text already copied is never offered.
        let mut last: Option<String> = None;
        loop {
            tokio::time::sleep(Duration::from_millis(1500)).await;
            if self.is_quitting() {
                return;
            }
            let s = self.get_settings().await;
            if !s.clipboard_watch {
                last = None;
                continue;
            }
            // Reading the clipboard can block while another app holds it.
            let app = self.app.clone();
            let Ok(Ok(text)) =
                tokio::task::spawn_blocking(move || app.clipboard().read_text()).await
            else {
                continue;
            };
            if last.as_deref() == Some(text.as_str()) {
                continue;
            }
            let exts: Vec<String> = s
                .categories
                .iter()
                .flat_map(|c| c.extensions.clone())
                .collect();
            let found = batch::clipboard_url(&text, &exts);
            // Clipboard content is never logged.
            if last.is_some()
                && let Some(url) = found
            {
                let _ = self.app.emit("clipboard:url", url);
            }
            last = Some(text);
        }
    }

    pub(crate) fn apply_desktop_settings(&self, prev: &DesktopSettings, next: &DesktopSettings) {
        use tauri_plugin_autostart::ManagerExt;
        if prev.launch_at_startup != next.launch_at_startup {
            let a = self.app.autolaunch();
            let r = if next.launch_at_startup {
                a.enable()
            } else {
                a.disable()
            };
            if let Err(e) = r {
                tracing::warn!(error = %e, "could not change startup registration");
            }
        }
    }

    pub(crate) fn os_notify(&self, note: &DownloadNotification) {
        use tauri_plugin_notification::NotificationExt;
        let focused = self
            .app
            .get_webview_window("main")
            .and_then(|w| w.is_focused().ok())
            .unwrap_or(false);
        if focused {
            return;
        }
        let _ = self
            .app
            .notification()
            .builder()
            .title(&note.file_name)
            .body(&note.message)
            .show();
    }
}

async fn read_file(path: PathBuf, limit: u64) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        let len = std::fs::metadata(&path).map_err(|e| e.to_string())?.len();
        if len > limit {
            return Err(format!(
                "The file is larger than {} MiB",
                limit / (1024 * 1024)
            ));
        }
        std::fs::read_to_string(&path).map_err(|_| "The file is not readable UTF-8 text".to_owned())
    })
    .await
    .map_err(|_| "File task failed".to_owned())?
}

async fn write_file(path: PathBuf, text: String) -> Result<(), String> {
    if !path.is_absolute() {
        return Err("Choose an absolute path".into());
    }
    tokio::task::spawn_blocking(move || {
        use std::io::Write;
        let tmp = path.with_extension("dkm-tmp");
        let written = (|| {
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
            drop(f);
            std::fs::rename(&tmp, &path)
        })();
        if written.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        written.map_err(|e| e.to_string())
    })
    .await
    .map_err(|_| "File task failed".to_owned())?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn requests_split_secrets_from_persisted_options() {
        let req = AddDownloadRequest {
            url: "https://h/x".into(),
            proxy_mode: Some("manual".into()),
            proxy_url: Some("127.0.0.1:8080".into()),
            proxy_user: Some("u".into()),
            proxy_password: Some("pw".into()),
            headers: Some(vec![
                HeaderSetting {
                    name: "Cookie".into(),
                    value: "sid=1".into(),
                },
                HeaderSetting {
                    name: "X-A".into(),
                    value: "a".into(),
                },
            ]),
            speed_limit_kib: Some(512),
            ..Default::default()
        };
        let (o, secrets) = task_options(&req, None).unwrap();
        assert!(o.proxy_password_saved);
        assert_eq!(o.headers[0].value, "");
        assert_eq!(o.headers[1].value, "a");
        assert_eq!(secrets.len(), 2);
        let json = serde_json::to_string(&o).unwrap();
        assert!(!json.contains("sid=1") && !json.contains("pw"));
        let global = AddDownloadRequest {
            proxy_mode: Some("global".into()),
            ..req.clone()
        };
        assert_eq!(task_options(&global, None).unwrap().0.proxy_mode, None);
        let bad = AddDownloadRequest {
            headers: Some(vec![HeaderSetting {
                name: "Range".into(),
                value: "x".into(),
            }]),
            ..Default::default()
        };
        assert!(task_options(&bad, None).is_err());
        let fast = AddDownloadRequest {
            speed_limit_kib: Some(network::MAX_SPEED_KIB + 1),
            ..Default::default()
        };
        assert!(task_options(&fast, None).is_err());
        // An empty value would be read back as "stored securely" and then
        // fail every run, so it is refused up front.
        let empty = AddDownloadRequest {
            headers: Some(vec![HeaderSetting {
                name: "X-Empty".into(),
                value: "  ".into(),
            }]),
            ..Default::default()
        };
        assert!(task_options(&empty, None).unwrap_err().contains("X-Empty"));
    }
    #[test]
    fn automatic_retries_back_off_up_to_an_hour() {
        assert_eq!(retry_delay(30, 1), Duration::from_secs(30));
        assert_eq!(retry_delay(30, 2), Duration::from_secs(60));
        assert_eq!(retry_delay(30, 4), Duration::from_secs(240));
        assert_eq!(retry_delay(3600, 10), Duration::from_secs(3600));
        assert_eq!(retry_delay(5, 255), Duration::from_secs(3600));
    }
    #[test]
    fn only_transient_errors_are_retried() {
        assert!(retryable(&DownloadError::Timeout("body")));
        assert!(retryable(&DownloadError::Http(503)));
        assert!(!retryable(&DownloadError::Http(404)));
        assert!(!retryable(&DownloadError::Integrity));
        assert!(!retryable(&DownloadError::Cancelled));
        assert!(!retryable(&DownloadError::Disk(
            "write",
            std::io::ErrorKind::StorageFull
        )));
    }
}
