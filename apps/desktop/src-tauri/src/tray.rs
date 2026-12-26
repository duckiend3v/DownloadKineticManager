use crate::manager::DownloadManager;
use tauri::{
    AppHandle, Emitter, Manager, Wry,
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};

pub const TRAY_ID: &str = "dkm-tray";

pub fn show_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

pub fn format_tray_tooltip(lang: &str, active: usize, bps: f64) -> String {
    if lang == "vi" {
        if active > 0 {
            format!("DKM — {} đang tải ({:.1} MB/s)", active, bps / 1_000_000.0)
        } else {
            "DKM — Đang rảnh".to_owned()
        }
    } else if active > 0 {
        format!("DKM — {} active ({:.1} MB/s)", active, bps / 1_000_000.0)
    } else {
        "DKM — Idle".to_owned()
    }
}

fn build_tray_menu(app: &AppHandle, lang: &str) -> tauri::Result<Menu<Wry>> {
    let (show_lbl, new_lbl, pause_lbl, resume_lbl, quit_lbl) = if lang == "vi" {
        (
            "Mở DKM",
            "Tải xuống mới",
            "Tạm dừng tất cả",
            "Tiếp tục tất cả",
            "Thoát",
        )
    } else {
        (
            "Show DKM",
            "New download",
            "Pause all",
            "Resume all",
            "Quit",
        )
    };
    let show = MenuItem::with_id(app, "show", show_lbl, true, None::<&str>)?;
    let new_dl = MenuItem::with_id(app, "new", new_lbl, true, None::<&str>)?;
    let pause_all = MenuItem::with_id(app, "pause_all", pause_lbl, true, None::<&str>)?;
    let resume_all = MenuItem::with_id(app, "resume_all", resume_lbl, true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", quit_lbl, true, None::<&str>)?;
    Menu::with_items(app, &[&show, &new_dl, &pause_all, &resume_all, &quit])
}

pub fn update_tray_language(app: &AppHandle, lang: &str) {
    if let Some(tray) = app.tray_by_id(TRAY_ID)
        && let Ok(menu) = build_tray_menu(app, lang)
    {
        let _ = tray.set_menu(Some(menu));
    }
}

pub fn setup_tray(app: &AppHandle, lang: &str) -> tauri::Result<()> {
    let menu = build_tray_menu(app, lang)?;

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .menu(&menu)
        .tooltip(format_tray_tooltip(lang, 0, 0.0))
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_main(app),
            "new" => {
                show_main(app);
                let _ = app.emit("ui:open-new-download", ());
            }
            "pause_all" => {
                let mgr = app.state::<DownloadManager>().inner().clone();
                tauri::async_runtime::spawn(async move {
                    let _ = mgr.pause_all().await;
                });
            }
            "resume_all" => {
                let mgr = app.state::<DownloadManager>().inner().clone();
                tauri::async_runtime::spawn(async move {
                    let _ = mgr.resume_all().await;
                });
            }
            "quit" => {
                let mgr = app.state::<DownloadManager>().inner().clone();
                tauri::async_runtime::spawn(async move {
                    mgr.shutdown_gracefully().await;
                });
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }
    builder.build(app)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_bilingual_tray_tooltips() {
        assert_eq!(format_tray_tooltip("en", 0, 0.0), "DKM — Idle");
        assert_eq!(
            format_tray_tooltip("en", 2, 12_500_000.0),
            "DKM — 2 active (12.5 MB/s)"
        );
        assert_eq!(format_tray_tooltip("vi", 0, 0.0), "DKM — Đang rảnh");
        assert_eq!(
            format_tray_tooltip("vi", 2, 12_500_000.0),
            "DKM — 2 đang tải (12.5 MB/s)"
        );
    }
}
