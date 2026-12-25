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
    let label = format!("details-{id}");
    if let Some(existing) = app.get_webview_window(&label) {
        let _ = existing.show();
        let _ = existing.set_focus();
        return Ok(());
    }
    let url = WebviewUrl::App(format!("index.html?window=details&id={id}").into());
    WebviewWindowBuilder::new(&app, &label, url)
        .title(format!("{} — DKM", details.file_name))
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
            std::process::Command::new("explorer.exe")
                .arg(format!("/select,{}", canonical.to_string_lossy()))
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

#[tauri::command]
pub async fn quit_app(manager: tauri::State<'_, DownloadManager>) -> Result<(), String> {
    manager.shutdown_gracefully().await;
    Ok(())
}
