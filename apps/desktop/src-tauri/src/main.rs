#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod batch;
mod browser;
mod commands;
mod features;
mod manager;
mod media;
mod network;
mod organize;
mod schedule;
mod secrets;
mod settings;
mod tray;

use manager::DownloadManager;
use tauri::{Manager, WindowEvent};

fn main() -> tauri::Result<()> {
    tracing_subscriber::fmt().json().init();
    let Some(_instance) = browser::instance().expect("desktop lock") else {
        return Ok(());
    };
    let minimized = std::env::args().any(|a| a == "--minimized");
    tauri::Builder::default()
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--minimized"]),
        ))
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .setup(move |app| {
            let handle = app.handle().clone();
            let manager = tauri::async_runtime::block_on(DownloadManager::init(handle))
                .map_err(std::io::Error::other)?;
            let lang = tauri::async_runtime::block_on(manager.get_settings()).language;
            browser::listen(manager.clone());
            app.manage(manager);
            if let Err(err) = tray::setup_tray(app.handle(), &lang) {
                tracing::warn!(error = %err, "system tray unavailable");
            } else if minimized && let Some(w) = app.get_webview_window("main") {
                // Started with Windows: stay in the tray until opened.
                let _ = w.hide();
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "main"
                && let WindowEvent::Resized(_) = event
                && window.is_minimized().unwrap_or(false)
                && let Some(manager) = window.app_handle().try_state::<DownloadManager>()
                && tauri::async_runtime::block_on(manager.get_settings()).minimize_to_tray
            {
                let _ = window.hide();
                return;
            }
            if window.label() == "main"
                && let WindowEvent::CloseRequested { api, .. } = event
                && let Some(manager) = window.app_handle().try_state::<DownloadManager>()
                && !manager.is_quitting()
            {
                let close_to_tray =
                    tauri::async_runtime::block_on(manager.get_settings()).close_to_tray;
                if close_to_tray {
                    api.prevent_close();
                    let _ = window.hide();
                } else {
                    api.prevent_close();
                    let mgr = manager.inner().clone();
                    tauri::async_runtime::spawn(async move {
                        mgr.shutdown_gracefully().await;
                    });
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::engine_status,
            commands::list_downloads,
            commands::get_aggregate_history,
            commands::get_download_details,
            commands::add_download,
            commands::pause_download,
            commands::resume_download,
            commands::cancel_download,
            commands::retry_download,
            commands::remove_download,
            commands::pause_all,
            commands::resume_all,
            commands::clear_completed,
            commands::reorder_queue,
            commands::get_settings,
            commands::update_settings,
            commands::open_details_window,
            commands::reveal_in_folder,
            commands::quit_app,
            commands::open_download,
            commands::set_task_speed,
            commands::get_task_speed,
            commands::set_proxy_password,
            commands::diagnose_network,
            commands::export_settings,
            commands::import_settings,
            commands::export_history,
            commands::preview_import,
            commands::import_downloads,
            commands::arm_shutdown,
            commands::cancel_shutdown,
            commands::autostart_enabled,
        ])
        .run(tauri::generate_context!())
}
