//! Signed application updates through the Tauri updater.
//!
//! The plugin fetches `latest.json` from the configured HTTPS endpoint,
//! compares versions (semver, newer only) and verifies the package's
//! minisign signature against the public key in tauri.conf.json before any
//! install. On top of that this module:
//! - refuses a package URL that is not HTTPS and caps its size;
//! - downloads while transfers keep running, then pauses them and waits for
//!   their checkpoints before the installer starts;
//! - resumes exactly the transfers it paused when the install fails.
use crate::manager::DownloadManager;
use serde::Serialize;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};
use tokio::sync::Mutex;

const CHECK_TIMEOUT: Duration = Duration::from_secs(30);
/// Whole-package download limit; installers are tens of MiB.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(30 * 60);
const MAX_PACKAGE: u64 = 512 * 1024 * 1024;
const PROGRESS: &str = "update://progress";
/// The portable zip ships this file beside dkm.exe.
pub const PORTABLE_MARKER: &str = "dkm-portable.txt";

/// Portable copies are replaced by hand: their exe carries whichever
/// installer type was bundled last, and they have no installer to run.
fn portable() -> bool {
    std::env::current_exe()
        .map(|e| e.with_file_name(PORTABLE_MARKER).is_file())
        .unwrap_or(false)
        || tauri::utils::platform::bundle_type().is_none()
}

/// The update found by the last check, kept for install.
#[derive(Default)]
pub struct Pending(Mutex<Option<Update>>);

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub current_version: String,
    pub version: String,
    pub notes: Option<String>,
    pub date: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase", tag = "phase")]
enum Progress {
    Downloading { downloaded: u64, total: Option<u64> },
    Verified,
    Pausing,
    Installing,
    Failed { message: String },
}

fn emit(app: &AppHandle, p: Progress) {
    let _ = app.emit(PROGRESS, p);
}

/// Check the endpoint. `None` when this build is current.
pub async fn check(app: &AppHandle) -> Result<Option<UpdateInfo>, String> {
    if portable() {
        return Err(
            "The portable copy does not update itself. Download the new portable zip or use the installer."
                .into(),
        );
    }
    let updater = app
        .updater_builder()
        .timeout(CHECK_TIMEOUT)
        .build()
        .map_err(|e| format!("Updater unavailable: {e}"))?;
    let found = updater
        .check()
        .await
        .map_err(|e| format!("Could not check for updates: {e}"))?;
    let info = found.as_ref().map(|u| UpdateInfo {
        current_version: u.current_version.clone(),
        version: u.version.clone(),
        notes: u.body.clone(),
        date: u.date.map(|d| d.to_string()),
    });
    *app.state::<Pending>().0.lock().await = found;
    Ok(info)
}

/// Accept only an HTTPS package URL: the signature protects the bytes, TLS
/// protects which bytes are fetched and keeps the transfer private.
fn package_url_allowed(url: &url::Url) -> bool {
    url.scheme() == "https" || cfg!(debug_assertions) && is_loopback(url)
}
fn is_loopback(url: &url::Url) -> bool {
    matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"))
}

/// Download, verify, pause transfers, install. On Windows a successful
/// install exits the app; returning means it failed.
pub async fn install(app: &AppHandle, manager: &DownloadManager) -> Result<(), String> {
    let mut update = app
        .state::<Pending>()
        .0
        .lock()
        .await
        .take()
        .ok_or("No update is pending; check for updates first")?;
    let result = run(app, manager, &mut update).await;
    if let Err(message) = &result {
        tracing::warn!(error = %message, "update failed");
        emit(
            app,
            Progress::Failed {
                message: message.clone(),
            },
        );
        // Keep it so the user can retry without checking again.
        *app.state::<Pending>().0.lock().await = Some(update);
    }
    result
}

async fn run(
    app: &AppHandle,
    manager: &DownloadManager,
    update: &mut Update,
) -> Result<(), String> {
    if !package_url_allowed(&update.download_url) {
        return Err("The update package is not served over HTTPS".into());
    }
    update.timeout = Some(DOWNLOAD_TIMEOUT);
    let (over_tx, mut over_rx) = tokio::sync::watch::channel(false);
    let mut downloaded = 0u64;
    let mut last = std::time::Instant::now();
    let progress_app = app.clone();
    let download = update.download(
        |chunk, total| {
            downloaded += chunk as u64;
            if downloaded > MAX_PACKAGE || total.is_some_and(|t| t > MAX_PACKAGE) {
                let _ = over_tx.send(true);
            }
            if last.elapsed() >= Duration::from_millis(200) || total == Some(downloaded) {
                last = std::time::Instant::now();
                emit(&progress_app, Progress::Downloading { downloaded, total });
            }
        },
        || {},
    );
    // `download` verifies the signature before it returns the bytes.
    let bytes = tokio::select! {
        r = download => r.map_err(|e| format!("Update download failed: {e}"))?,
        _ = over_rx.wait_for(|v| *v) => return Err("The update package is too large".into()),
    };
    emit(app, Progress::Verified);

    emit(app, Progress::Pausing);
    let paused = manager.quiesce_for_update().await?;
    emit(app, Progress::Installing);
    let update = update.clone();
    let installed = tokio::task::spawn_blocking(move || update.install(bytes))
        .await
        .map_err(|e| format!("Installer task failed: {e}"))
        .and_then(|r| r.map_err(|e| format!("Could not start the installer: {e}")));
    if let Err(e) = installed {
        manager.resume_after_update(paused).await;
        return Err(e);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_packages_are_accepted() {
        let ok = url::Url::parse("https://github.com/o/r/releases/download/v1/a.exe").unwrap();
        assert!(package_url_allowed(&ok));
        let plain = url::Url::parse("http://example.com/a.exe").unwrap();
        assert!(!package_url_allowed(&plain));
        let file = url::Url::parse("file:///C:/a.exe").unwrap();
        assert!(!package_url_allowed(&file));
    }

    #[test]
    fn progress_serializes_with_phase_tags() {
        let v = serde_json::to_value(Progress::Downloading {
            downloaded: 5,
            total: Some(10),
        })
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!({"phase":"downloading","downloaded":5,"total":10})
        );
        let v = serde_json::to_value(Progress::Failed {
            message: "x".into(),
        })
        .unwrap();
        assert_eq!(v, serde_json::json!({"phase":"failed","message":"x"}));
    }
}
