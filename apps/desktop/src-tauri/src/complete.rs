//! The "Download complete" window, as IDM shows one: every finished
//! download (file or media) is listed in a small window of its own with
//! Open, Open folder and Close, without bringing the main window forward.
//! `showCompleteDialog` turns it off.
use crate::manager::{DownloadManager, DownloadSnapshot};
use serde::Serialize;
use std::sync::Mutex;
use tauri::Emitter;

/// Most finished downloads the window keeps; older ones drop off.
const MAX: usize = 16;

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Finished {
    pub id: u64,
    pub file_name: String,
    pub destination: String,
    pub size: Option<u64>,
}

static FINISHED: Mutex<Vec<Finished>> = Mutex::new(Vec::new());

fn list() -> std::sync::MutexGuard<'static, Vec<Finished>> {
    FINISHED.lock().unwrap_or_else(|e| e.into_inner())
}

/// Remember `item` (once) and keep at most [`MAX`], newest last.
fn push(item: Finished) {
    let mut l = list();
    l.retain(|x| x.id != item.id);
    l.push(item);
    let extra = l.len().saturating_sub(MAX);
    l.drain(..extra);
}

/// Announce a finished download in the complete window, if enabled.
pub async fn announce(m: &DownloadManager, s: &DownloadSnapshot) {
    if !m.get_settings().await.show_complete_dialog {
        return;
    }
    // The progress window gives way to "Download complete", as in IDM.
    if let Some(win) = tauri::Manager::get_webview_window(&m.app, &format!("details-{}", s.id)) {
        let _ = win.close();
    }
    push(Finished {
        id: s.id,
        file_name: s.file_name.clone(),
        destination: s.destination.clone(),
        size: s.total.or(Some(s.written)).filter(|n| *n > 0),
    });
    if crate::confirm::show_small(&m.app, WINDOW, "Download complete — DKM", 520.0, 230.0) {
        let _ = m.app.emit("downloads:finished", s.id);
    } else {
        list().retain(|x| x.id != s.id);
    }
}

pub const WINDOW: &str = "complete";

#[tauri::command]
pub fn finished_downloads() -> Vec<Finished> {
    list().clone()
}

#[tauri::command]
pub fn dismiss_finished(id: u64) {
    list().retain(|x| x.id != id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finished_downloads_are_listed_once_bounded_and_dismissed() {
        let base = 9_000_000;
        let item = |id| Finished {
            id,
            file_name: format!("{id}.zip"),
            destination: "C:\\D".into(),
            size: Some(1),
        };
        push(item(base));
        push(item(base));
        assert_eq!(
            finished_downloads().iter().filter(|f| f.id == base).count(),
            1
        );
        for i in 1..=MAX as u64 + 3 {
            push(item(base + i));
        }
        let now = finished_downloads();
        assert!(now.len() <= MAX);
        assert!(!now.iter().any(|f| f.id == base), "oldest dropped");
        dismiss_finished(base + MAX as u64 + 3);
        assert!(
            !finished_downloads()
                .iter()
                .any(|f| f.id == base + MAX as u64 + 3)
        );
        for i in 0..=MAX as u64 + 3 {
            dismiss_finished(base + i);
        }
    }
}
