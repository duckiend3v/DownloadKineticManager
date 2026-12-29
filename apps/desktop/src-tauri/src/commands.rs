use crate::{
    manager::{AddDownloadRequest, DownloadManager, DownloadSnapshot, SpeedPoint},
    settings::DesktopSettings,
};
use download_engine::EngineStatus;
use std::path::PathBuf;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

#[tauri::command]
pub fn engine_status(manager: tauri::State<'_, DownloadManager>) -> EngineStatus {
    let snapshot = manager.engine_status();
    tracing::info!(
        uptime_ms = snapshot.uptime_ms,
        version = snapshot.version,
        "engine status requested"
    );
    snapshot
}

#[tauri::command]
pub async fn list_downloads(
    manager: tauri::State<'_, DownloadManager>,
) -> Result<Vec<DownloadSnapshot>, String> {
    Ok(manager.list_downloads().await)
}

#[tauri::command]
pub async fn get_aggregate_history(
    manager: tauri::State<'_, DownloadManager>,
) -> Result<Vec<SpeedPoint>, String> {
    Ok(manager.aggregate_history().await)
}

#[tauri::command]
pub async fn get_download_details(
    manager: tauri::State<'_, DownloadManager>,
    id: u64,
) -> Result<DownloadSnapshot, String> {
    manager.get_details(id).await
}

#[tauri::command]
pub async fn add_download(
    manager: tauri::State<'_, DownloadManager>,
    request: AddDownloadRequest,
) -> Result<DownloadSnapshot, String> {
    manager.add_download(request).await
}

#[tauri::command]
pub async fn pause_download(
    manager: tauri::State<'_, DownloadManager>,
    id: u64,
) -> Result<(), String> {
    manager.pause(id).await
}

#[tauri::command]
pub async fn resume_download(
    manager: tauri::State<'_, DownloadManager>,
    id: u64,
    url: Option<String>,
) -> Result<(), String> {
    manager.resume(id, url).await
}

#[tauri::command]
pub async fn cancel_download(
    manager: tauri::State<'_, DownloadManager>,
    id: u64,
    delete_partial: bool,
) -> Result<(), String> {
    manager.cancel(id, delete_partial).await
}

#[tauri::command]
pub async fn retry_download(
    manager: tauri::State<'_, DownloadManager>,
    id: u64,
    url: Option<String>,
) -> Result<(), String> {
    manager.resume(id, url).await
}

#[tauri::command]
pub async fn remove_download(
    manager: tauri::State<'_, DownloadManager>,
    id: u64,
) -> Result<(), String> {
    manager.remove(id).await
}

#[tauri::command]
pub async fn pause_all(manager: tauri::State<'_, DownloadManager>) -> Result<(), String> {
    manager.pause_all().await
}

#[tauri::command]
pub async fn resume_all(manager: tauri::State<'_, DownloadManager>) -> Result<(), String> {
    manager.resume_all().await
}

#[tauri::command]
pub async fn clear_completed(manager: tauri::State<'_, DownloadManager>) -> Result<usize, String> {
    manager.clear_completed().await
}

#[tauri::command]
pub async fn reorder_queue(
    manager: tauri::State<'_, DownloadManager>,
    id: u64,
    direction: i8,
) -> Result<(), String> {
    manager.reorder_queue(id, direction).await
}

#[tauri::command]
pub async fn get_settings(
    manager: tauri::State<'_, DownloadManager>,
) -> Result<DesktopSettings, String> {
    Ok(manager.get_settings().await)
}

#[tauri::command]
pub async fn update_settings(
    manager: tauri::State<'_, DownloadManager>,
    settings: DesktopSettings,
) -> Result<DesktopSettings, String> {
    manager.update_settings(settings).await
}

#[tauri::command]
pub async fn open_details_window(
    app: AppHandle,
    manager: tauri::State<'_, DownloadManager>,
    id: u64,
) -> Result<(), String> {
    let details = manager.get_details(id).await?;
    show_details(&app, id, &details.file_name)
}

/// Show the window of one download (progress, pause, cancel), on its own
/// so the main window can stay in the tray.
pub fn show_details(app: &AppHandle, id: u64, file_name: &str) -> Result<(), String> {
    let label = format!("details-{id}");
    if let Some(existing) = app.get_webview_window(&label) {
        let _ = existing.show();
        let _ = existing.set_focus();
        return Ok(());
    }
    let url = WebviewUrl::App(format!("index.html?window=details&id={id}").into());
    WebviewWindowBuilder::new(app, &label, url)
        .title(format!("{file_name} — DKM"))
        .decorations(false)
        .background_color(tauri::window::Color(11, 15, 25, 255))
        .inner_size(720.0, 620.0)
        .min_inner_size(520.0, 440.0)
        .build()
        .map_err(|e| format!("Failed to open details window: {e}"))?;
    Ok(())
}

#[tauri::command]
pub async fn reveal_in_folder(
    manager: tauri::State<'_, DownloadManager>,
    id: u64,
) -> Result<(), String> {
    let details = manager.get_details(id).await?;
    if details.state != "Completed" {
        return Err("Only completed downloads can be revealed".into());
    }
    let dest = PathBuf::from(details.destination);
    tokio::task::spawn_blocking(move || {
        let canonical = dest
            .canonicalize()
            .map_err(|_| "Downloaded file no longer exists on disk".to_owned())?;
        let meta = std::fs::metadata(&canonical)
            .map_err(|_| "Downloaded file is unavailable".to_owned())?;
        if !meta.is_file() {
            return Err("Downloaded destination is not a regular file".into());
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // Explorer neither understands `\\?\` verbatim paths nor the
            // quoting Rust applies to a whole `/select,<path>` argument, and
            // falls back to Documents. Windows file names cannot contain `"`,
            // so quoting the plain path ourselves is unambiguous.
            let plain = explorer_path(&canonical.to_string_lossy());
            std::process::Command::new("explorer.exe")
                .raw_arg(format!("/select,\"{plain}\""))
                .spawn()
                .map_err(|e| format!("Failed to open Explorer: {e}"))?;
            Ok(())
        }
        #[cfg(not(windows))]
        {
            let _ = canonical;
            Err("Reveal in folder is implemented for Windows".into())
        }
    })
    .await
    .map_err(|_| "Reveal task panicked".to_owned())?
}

/// Turns a canonical Windows path back into the form Explorer accepts:
/// `\\?\C:\x` becomes `C:\x` and `\\?\UNC\host\share` becomes `\\host\share`.
#[cfg_attr(not(windows), allow(dead_code))]
fn explorer_path(path: &str) -> String {
    if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = path.strip_prefix(r"\\?\") {
        rest.to_owned()
    } else {
        path.to_owned()
    }
}

#[tauri::command]
pub async fn quit_app(manager: tauri::State<'_, DownloadManager>) -> Result<(), String> {
    manager.shutdown_gracefully().await;
    Ok(())
}

#[tauri::command]
pub async fn open_download(
    manager: tauri::State<'_, DownloadManager>,
    id: u64,
    confirmed: bool,
) -> Result<(), String> {
    manager.open_download(id, confirmed).await
}

#[tauri::command]
pub async fn set_task_speed(
    manager: tauri::State<'_, DownloadManager>,
    id: u64,
    kib: u64,
) -> Result<(), String> {
    manager.set_task_speed(id, kib).await
}

#[tauri::command]
pub async fn get_task_speed(
    manager: tauri::State<'_, DownloadManager>,
    id: u64,
) -> Result<u64, String> {
    manager.task_speed(id).await
}

#[tauri::command]
pub async fn set_proxy_password(
    manager: tauri::State<'_, DownloadManager>,
    password: Option<String>,
) -> Result<crate::settings::DesktopSettings, String> {
    manager.set_proxy_password(password).await
}

#[tauri::command]
pub async fn diagnose_network(
    manager: tauri::State<'_, DownloadManager>,
    url: String,
    network: crate::network::NetworkSettings,
    password: Option<String>,
) -> Result<http_transport::diagnose::Report, String> {
    manager.diagnose(url, network, password).await
}

fn chosen(path: String) -> Result<std::path::PathBuf, String> {
    let p = std::path::PathBuf::from(path);
    if !p.is_absolute() {
        return Err("Choose an absolute path".into());
    }
    Ok(p)
}

#[tauri::command]
pub async fn export_settings(
    manager: tauri::State<'_, DownloadManager>,
    path: String,
) -> Result<(), String> {
    manager.export_settings(chosen(path)?).await
}

#[tauri::command]
pub async fn import_settings(
    manager: tauri::State<'_, DownloadManager>,
    path: String,
) -> Result<crate::settings::DesktopSettings, String> {
    manager.import_settings(chosen(path)?).await
}

#[tauri::command]
pub async fn export_history(
    manager: tauri::State<'_, DownloadManager>,
    path: String,
    csv: bool,
) -> Result<usize, String> {
    manager.export_history(chosen(path)?, csv).await
}

#[tauri::command]
pub async fn preview_import(
    manager: tauri::State<'_, DownloadManager>,
    path: String,
) -> Result<crate::batch::ImportPreview, String> {
    manager.preview_import(chosen(path)?).await
}

/// Largest dropped list accepted, as text.
pub const MAX_DROPPED_TEXT: usize = 4 * 1024 * 1024;

/// Preview links dropped on the window, or the text of a dropped TXT or
/// CSV file, the same way as an imported file.
#[tauri::command]
pub fn preview_import_text(text: String, csv: bool) -> Result<crate::batch::ImportPreview, String> {
    if text.len() > MAX_DROPPED_TEXT {
        return Err("The dropped list is larger than 4 MiB".into());
    }
    Ok(crate::batch::parse_import(&text, csv))
}

#[tauri::command]
pub async fn import_downloads(
    manager: tauri::State<'_, DownloadManager>,
    rows: Vec<crate::batch::ImportRow>,
    start: bool,
) -> Result<Vec<crate::batch::ImportIssue>, String> {
    manager.import_rows(rows, start).await
}

#[tauri::command]
pub async fn arm_shutdown(
    manager: tauri::State<'_, DownloadManager>,
    enabled: bool,
    confirmed: bool,
) -> Result<(), String> {
    manager.arm_shutdown(enabled, confirmed).await
}

#[tauri::command]
pub async fn cancel_shutdown(manager: tauri::State<'_, DownloadManager>) -> Result<(), String> {
    manager.cancel_shutdown().await
}

#[tauri::command]
pub fn autostart_enabled(app: tauri::AppHandle) -> bool {
    use tauri_plugin_autostart::ManagerExt;
    app.autolaunch().is_enabled().unwrap_or(false)
}

#[tauri::command]
pub async fn check_update(
    app: tauri::AppHandle,
) -> Result<Option<crate::update::UpdateInfo>, String> {
    crate::update::check(&app).await
}

#[tauri::command]
pub async fn install_update(
    app: tauri::AppHandle,
    manager: tauri::State<'_, DownloadManager>,
) -> Result<(), String> {
    crate::update::install(&app, &manager).await
}

#[cfg(test)]
mod explorer_path_tests {
    use super::explorer_path;

    #[test]
    fn verbatim_prefixes_are_removed_for_explorer() {
        assert_eq!(
            explorer_path(r"\\?\D:\Downloads\a b, c.zip"),
            r"D:\Downloads\a b, c.zip"
        );
        assert_eq!(
            explorer_path(r"\\?\UNC\nas\share\f.zip"),
            r"\\nas\share\f.zip"
        );
        assert_eq!(explorer_path(r"D:\x.zip"), r"D:\x.zip");
    }
}
