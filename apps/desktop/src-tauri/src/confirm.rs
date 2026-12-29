//! Downloads taken over from the browser that wait for the user to confirm
//! the file name and folder, as IDM does. The request, including the
//! browser's cookie, stays here; the window only receives the URL, the
//! suggested name and folder, and a token.
use crate::manager::{AddDownloadRequest, DownloadManager, derive_file_name};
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

/// A video assembled by the media engine, kept with everything needed to
/// start it once the user confirms.
#[derive(Clone)]
pub struct MediaJob {
    pub key: String,
    pub url: url::Url,
    pub catalog: media_engine::Catalog,
    pub selection: media_engine::Selection,
}

#[derive(Clone)]
enum Pending {
    File(AddDownloadRequest),
    Media(MediaJob),
}

struct Waiting {
    offer: Offer,
    since: Instant,
    request: Pending,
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
    hold_pending(offer, Pending::File(request))
}

fn hold_pending(offer: Offer, request: Pending) -> bool {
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

fn take(token: &str) -> Option<Pending> {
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

/// The label of the small window that asks, as IDM's "Download File Info"
/// does; the main window stays where it is (often hidden in the tray).
pub const WINDOW: &str = "confirm";

/// Show the asking window, creating it the first time. It hides itself
/// once no offer waits and is reused, so an offer never races a closing
/// window. False when it cannot be shown.
fn show_window(app: &tauri::AppHandle) -> bool {
    show_small(app, WINDOW, "Download file — DKM", 560.0, 300.0)
}

/// Show (or create) a small always-on-top window `label` that renders
/// `index.html?window=<label>`, leaving the main window where it is.
pub fn show_small(app: &tauri::AppHandle, label: &str, title: &str, w: f64, h: f64) -> bool {
    use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};
    if let Some(win) = app.get_webview_window(label) {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
        return true;
    }
    let url = WebviewUrl::App(format!("index.html?window={label}").into());
    let built = WebviewWindowBuilder::new(app, label, url)
        .title(title)
        .decorations(false)
        .background_color(tauri::window::Color(11, 15, 25, 255))
        .inner_size(w, h)
        .min_inner_size(w - 100.0, h - 20.0)
        .resizable(true)
        .always_on_top(true)
        .center()
        .focused(true)
        .build();
    if let Err(e) = built {
        tracing::warn!(error = %e, label, "could not open a dialog window");
        return false;
    }
    true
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
    // Nobody could answer an offer without its window: start it instead.
    if !show_window(&m.app) {
        drop(take(&offer.token));
        return false;
    }
    let _ = m.app.emit("browser:confirm", &offer);
    true
}

/// The name a media job is offered under: its title with the extension
/// the media engine normally produces, so the category folder is the one
/// for video (or music when only the sound is kept).
pub fn media_file_name(title: &str, audio_only: bool) -> String {
    let stem = media_engine::job::safe_stem(title.trim());
    let stem = if stem.trim().is_empty() {
        "media".to_owned()
    } else {
        stem
    };
    format!("{stem}.{}", if audio_only { "m4a" } else { "mp4" })
}

/// Hold a media job for the user, as [`ask`] does for a file.
pub async fn ask_media(m: &DownloadManager, job: MediaJob, title: &str) -> bool {
    let settings = m.get_settings().await;
    if !settings.confirm_browser_downloads {
        return false;
    }
    let file_name = media_file_name(title, job.selection.audio_only);
    let directory = crate::organize::folder_for(
        Path::new(&settings.download_dir),
        &file_name,
        &settings.categories,
        settings.organize_by_category,
    );
    let offer = Offer {
        token: job.key.clone(),
        url: job.url.to_string(),
        file_name,
        directory: directory.to_string_lossy().into_owned(),
    };
    if !hold_pending(offer.clone(), Pending::Media(job)) {
        return false;
    }
    // Nobody could answer an offer without its window: start it instead.
    if !show_window(&m.app) {
        drop(take(&offer.token));
        return false;
    }
    let _ = m.app.emit("browser:confirm", &offer);
    true
}

async fn start_media(
    manager: &DownloadManager,
    job: MediaJob,
    name: &str,
    dir: &str,
) -> Result<u64, String> {
    let settings = manager.get_settings().await;
    let dest = std::path::PathBuf::from(if dir.is_empty() {
        settings.download_dir.as_str()
    } else {
        dir
    });
    if !dest.is_absolute() {
        return Err("Choose a full folder path".into());
    }
    // The engine picks the container itself; the name gives only the stem.
    let stem = Path::new(name)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "media".into());
    let id = manager.allocate_id().await;
    let cancel = tokio_util::sync::CancellationToken::new();
    manager
        .media
        .add(
            id,
            Some(job.key),
            &job.url,
            &job.catalog,
            job.selection,
            &stem,
            &dest,
            settings.ffmpeg_dir.as_deref().map(Path::new),
            &cancel,
        )
        .await
        .map_err(|e| e.to_string())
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
) -> Result<(), String> {
    let pending = take(&token).ok_or("This download is no longer waiting")?;
    let name = file_name.trim();
    let dir = directory.trim();
    let mut request = match pending {
        Pending::File(r) => r,
        Pending::Media(job) => {
            // Media jobs always start: the engine has no paused-and-queued
            // state to wait in.
            let _ = start;
            let keep = job.clone();
            return match start_media(&manager, job, name, dir).await {
                Ok(id) => {
                    progress_window(&manager, id).await;
                    Ok(())
                }
                Err(e) => {
                    let offer = Offer {
                        token,
                        url: keep.url.to_string(),
                        file_name: name.to_owned(),
                        directory: dir.to_owned(),
                    };
                    hold_pending(offer, Pending::Media(keep));
                    Err(e)
                }
            };
        }
    };
    if !name.is_empty() {
        request.file_name = Some(name.to_owned());
    }
    if !dir.is_empty() {
        request.directory = Some(dir.to_owned());
    }
    request.start_immediately = Some(start);
    let keep = request.clone();
    match manager.enqueue(request, Some(token.clone())).await {
        Ok(s) => {
            if start {
                progress_window(&manager, s.id).await;
            }
            Ok(())
        }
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

/// After Start, show the download's own progress window, as IDM does,
/// when the settings allow it.
async fn progress_window(manager: &DownloadManager, id: u64) {
    if !manager.get_settings().await.show_progress_window {
        return;
    }
    if let Ok(s) = manager.get_details(id).await
        && let Err(e) = crate::commands::show_details(&manager.app, id, &s.file_name)
    {
        tracing::warn!(error = %e, "could not open the progress window");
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
        assert!(matches!(take(&id), Some(Pending::File(r)) if r.url == req.url));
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

    #[test]
    fn media_is_offered_as_video_or_music_by_extension() {
        assert_eq!(
            media_file_name("Tin công nghệ: AI?", false),
            "Tin công nghệ_ AI_.mp4"
        );
        assert_eq!(media_file_name("song", true), "song.m4a");
        assert_eq!(media_file_name("  ", false), "media.mp4");
        let mut s = crate::settings::DesktopSettings::default_for("C:\\Downloads".into());
        s.organize_by_category = true;
        let video = crate::organize::folder_for(
            Path::new(&s.download_dir),
            &media_file_name("clip", false),
            &s.categories,
            true,
        );
        let plain =
            crate::organize::folder_for(Path::new(&s.download_dir), "a.zip", &s.categories, true);
        assert_ne!(video, plain, "a video goes to its own category folder");
    }
}
