#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod batch;
mod browser;
mod commands;
mod complete;
mod confirm;
mod features;
mod install;
mod manager;
mod media;
mod network;
mod organize;
mod schedule;
mod secrets;
mod settings;
mod tray;
mod update;

use manager::DownloadManager;
use tauri::{Manager, WindowEvent};

/// Held for the app's lifetime; dropping it releases the profile lock.
struct DesktopLock(#[allow(dead_code)] std::fs::File);

fn main() -> tauri::Result<()> {
    tracing_subscriber::fmt().json().init();
    // Called by the installers' uninstall step; never starts the app.
    if std::env::args().any(|a| a == "--uninstall") {
        let purge = std::env::args().any(|a| a == "--purge");
        if let Err(e) = install::uninstall(purge) {
            tracing::error!(error = %e, "uninstall cleanup incomplete");
            std::process::exit(1);
        }
        return Ok(());
    }
    let minimized = std::env::args().any(|a| a == "--minimized");
    tauri::Builder::default()
        // Registered first: a second launch hands over to the running app,
        // which shows its window, and then exits before any setup runs.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            tray::show_main(app);
        }))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--minimized"]),
        ))
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(update::Pending::default())
        .setup(move |app| {
            // The data directory lock still guards against any other process
            // using the same profile (e.g. a copy started from another path).
            let Some(instance) = browser::instance()? else {
                return Err("DKM is already running with this profile".into());
            };
            app.manage(DesktopLock(instance));
            let handle = app.handle().clone();
            let manager = tauri::async_runtime::block_on(DownloadManager::init(handle))
                .map_err(std::io::Error::other)?;
            let lang = tauri::async_runtime::block_on(manager.get_settings()).language;
            browser::listen(manager.clone());
            // Keep the browsers pointed at this copy's native host. Off the
            // UI thread: it touches the registry and the disk.
            std::thread::spawn(|| {
                let host = std::env::current_exe()
                    .map(|e| e.with_file_name("dkm-native.exe"))
                    .map_err(|e| e.to_string());
                match host.and_then(|h| install::Integration::current()?.register(&h)) {
                    Ok(done) => tracing::info!(browsers = done.len(), "native host registered"),
                    Err(e) => tracing::warn!(error = %e, "native host not registered"),
                }
            });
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
            commands::check_update,
            commands::install_update,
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
            commands::preview_import_text,
            commands::arm_shutdown,
            commands::cancel_shutdown,
            commands::autostart_enabled,
            confirm::pending_browser_downloads,
            confirm::confirm_browser_download,
            confirm::discard_browser_download,
            complete::finished_downloads,
            complete::dismiss_finished,
        ])
        .run(tauri::generate_context!())
}
