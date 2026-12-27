//! Downloads taken over from the browser that wait for the user to confirm
//! the file name and folder, as IDM does. The request, including the
//! browser's cookie, stays here; the window only receives the URL, the
//! suggested name and folder, and a token.
use crate::manager::{AddDownloadRequest, DownloadManager, DownloadSnapshot, derive_file_name};
use serde::Serialize;
use std::{
    path::Path,
    sync::Mutex,
    time::{Duration, Instant},
};
use tauri::Emitter;

/// Most offers waiting at once; beyond it downloads start without asking,
/// so a flood of captures never loses one.
pub const MAX_WAITING: usize = 16;
/// An unanswered offer is dropped after this long.
const EXPIRE: Duration = Duration::from_secs(30 * 60);

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Offer {
    pub token: String,
    pub url: String,
    pub file_name: String,
    pub directory: String,
}

struct Waiting {
    offer: Offer,
    since: Instant,
    request: AddDownloadRequest,
}

static WAITING: Mutex<Vec<Waiting>> = Mutex::new(Vec::new());

fn waiting() -> std::sync::MutexGuard<'static, Vec<Waiting>> {
    let mut w = WAITING.lock().unwrap_or_else(|e| e.into_inner());
    w.retain(|x| x.since.elapsed() < EXPIRE);
    w
}

/// Whether the reservation `token` is already waiting for the user; a
/// replayed commit must not start it behind the dialog's back.
pub fn is_waiting(token: &str) -> bool {
    waiting().iter().any(|x| x.offer.token == token)
}

/// Keep `request` for the user to confirm. Returns false when it cannot
/// wait (too many already), and the caller then starts it at once.
pub fn hold(offer: Offer, request: AddDownloadRequest) -> bool {
    let mut w = waiting();
    if w.iter().any(|x| x.offer.token == offer.token) {
        return true;
    }
    if w.len() >= MAX_WAITING {
        return false;
    }
    w.push(Waiting {
        offer,
        since: Instant::now(),
        request,
    });
    true
}

fn take(token: &str) -> Option<AddDownloadRequest> {
    let mut w = waiting();
    let i = w.iter().position(|x| x.offer.token == token)?;
    Some(w.remove(i).request)
}

/// Build the offer shown to the user: the name the server suggested (or
/// the URL's last segment) and the folder DKM would use for it.
pub fn offer_for(
    m_settings: &crate::settings::DesktopSettings,
    token: &str,
    request: &AddDownloadRequest,
) -> Result<Offer, String> {
    let url = url::Url::parse(&request.url).map_err(|_| "url".to_owned())?;
    let file_name = derive_file_name(&url, request.file_name.as_deref())?;
    let directory = crate::organize::folder_for(
        Path::new(&m_settings.download_dir),
        &file_name,
        &m_settings.categories,
        m_settings.organize_by_category,
    );
    Ok(Offer {
        token: token.to_owned(),
        url: request.url.clone(),
        file_name,
        directory: directory.to_string_lossy().into_owned(),
    })
}

/// Hold the download and bring DKM forward with the dialog. False when it
/// must start without asking.
pub async fn ask(m: &DownloadManager, token: &str, request: AddDownloadRequest) -> bool {
    let settings = m.get_settings().await;
    if !settings.confirm_browser_downloads {
        return false;
    }
    let Ok(offer) = offer_for(&settings, token, &request) else {
        return false;
    };
    if !hold(offer.clone(), request) {
        return false;
    }
    crate::tray::show_main(&m.app);
    let _ = m.app.emit("browser:confirm", &offer);
    true
}

#[tauri::command]
pub fn pending_browser_downloads() -> Vec<Offer> {
    waiting().iter().map(|x| x.offer.clone()).collect()
}

#[tauri::command]
pub async fn confirm_browser_download(
    manager: tauri::State<'_, DownloadManager>,
    token: String,
    file_name: String,
    directory: String,
    start: bool,
) -> Result<DownloadSnapshot, String> {
    let mut request = take(&token).ok_or("This download is no longer waiting")?;
    let name = file_name.trim();
    let dir = directory.trim();
    if !name.is_empty() {
        request.file_name = Some(name.to_owned());
    }
    if !dir.is_empty() {
        request.directory = Some(dir.to_owned());
    }
    request.start_immediately = Some(start);
    let keep = request.clone();
    match manager.enqueue(request, Some(token.clone())).await {
        Ok(task) => Ok(task),
        Err(e) => {
            // A bad name or folder: keep it waiting so the user can fix it.
            let offer = Offer {
                token,
                url: keep.url.clone(),
                file_name: name.to_owned(),
                directory: dir.to_owned(),
            };
            hold(offer, keep);
            Err(e)
        }
    }
}

#[tauri::command]
pub fn discard_browser_download(token: String) {
    drop(take(&token));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer(token: &str) -> Offer {
        Offer {
            token: token.into(),
            url: "https://example.com/a.zip".into(),
            file_name: "a.zip".into(),
            directory: "C:\\Downloads".into(),
        }
    }

    #[test]
    fn offers_wait_once_are_bounded_and_taken_once() {
        let id = uuid::Uuid::new_v4().to_string();
        let req = AddDownloadRequest {
            url: "https://example.com/a.zip".into(),
            ..Default::default()
        };
        assert!(hold(offer(&id), req.clone()));
        assert!(hold(offer(&id), req.clone()), "a replay keeps one entry");
        assert!(is_waiting(&id));
        assert_eq!(
            pending_browser_downloads()
                .iter()
                .filter(|o| o.token == id)
                .count(),
            1
        );
        assert_eq!(take(&id).map(|r| r.url), Some(req.url.clone()));
        assert!(take(&id).is_none());
        assert!(!is_waiting(&id));
        let mut held = Vec::new();
        while held.len() <= MAX_WAITING {
            let t = uuid::Uuid::new_v4().to_string();
            if !hold(offer(&t), req.clone()) {
                break;
            }
            held.push(t);
        }
        assert!(pending_browser_downloads().len() <= MAX_WAITING);
        for t in held {
            discard_browser_download(t);
        }
    }

    #[test]
    fn the_offer_uses_the_server_name_and_category_folder() {
        let mut s = crate::settings::DesktopSettings::default_for("C:\\Downloads".into());
        s.organize_by_category = true;
        let req = AddDownloadRequest {
            url: "https://example.com/x/1bda7580?sig=1".into(),
            file_name: Some("DKM_0.3.1_browser-extension.zip".into()),
            ..Default::default()
        };
        let o = offer_for(&s, "t", &req).unwrap();
        assert_eq!(o.file_name, "DKM_0.3.1_browser-extension.zip");
        assert!(o.directory.starts_with("C:\\Downloads"));
        assert_ne!(
            o.directory, "C:\\Downloads",
            "zip goes to its category folder"
        );
    }
}
