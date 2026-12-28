use crate::manager::{AddDownloadRequest, DownloadManager};
use crate::network::HeaderSetting;
use dkm_native::{Auth, Delivery, Mailbox, Op, Request, Result, authorized, decode, error};
use download_engine::Reservation;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    sync::Mutex,
    time::{Duration, Instant},
};
use uuid::Uuid;

/// Browser cookies between `prepare` and `commit`, keyed by reservation
/// token (ADR-027). Memory only: they reach disk solely through Windows
/// Credential Manager when the task is created.
const HELD: usize = 64;
const HOLD_FOR: Duration = Duration::from_secs(600);
/// What commit needs from prepare: the browser identity and the file name
/// the server suggested.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Held {
    auth: Auth,
    name: Option<String>,
}
static PENDING: Mutex<Vec<(String, Instant, Held)>> = Mutex::new(Vec::new());

fn hold(token: &str, value: Held) {
    if value == Held::default() {
        return;
    }
    let mut held = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    held.retain(|(t, at, _)| t != token && at.elapsed() < HOLD_FOR);
    if held.len() >= HELD {
        held.remove(0);
    }
    held.push((token.to_owned(), Instant::now(), value));
}
fn take(token: &str) -> Held {
    let mut held = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    held.retain(|(_, at, _)| at.elapsed() < HOLD_FOR);
    match held.iter().position(|(t, _, _)| t == token) {
        Some(i) => held.remove(i).2,
        None => Held::default(),
    }
}

/// Where a task gets its browser identity: User-Agent plus Cookie (kept in
/// Credential Manager by the manager) and Referer headers.
fn apply(req: &mut AddDownloadRequest, held: Held) {
    let auth = held.auth;
    req.file_name = held.name;
    req.user_agent = auth.user_agent;
    let mut headers = vec![];
    if let Some(c) = auth.cookie {
        headers.push(HeaderSetting {
            name: "Cookie".into(),
            value: c,
        });
    }
    if let Some(r) = auth.referer {
        headers.push(HeaderSetting {
            name: "Referer".into(),
            value: r,
        });
    }
    if !headers.is_empty() {
        req.headers = Some(headers);
    }
}

/// Redirects for validation: at most 10, never from HTTPS to HTTP. reqwest
/// drops Cookie and Authorization when a redirect leaves the origin.
fn redirects() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        let downgrade = attempt
            .previous()
            .last()
            .is_some_and(|p| p.scheme() == "https" && attempt.url().scheme() != "https");
        if attempt.previous().len() >= 10 || downgrade {
            attempt.error("redirect refused")
        } else {
            attempt.follow()
        }
    })
}

pub fn instance() -> std::io::Result<Option<File>> {
    let dir = crate::settings::resolve_data_dir().map_err(std::io::Error::other)?;
    let f = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join("desktop.lock"))?;
    match f.try_lock() {
        Ok(()) => Ok(Some(f)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(e)) => Err(e),
    }
}

pub fn listen(manager: DownloadManager) {
    // One blocking consumer serializes retries and bounds concurrent validation.
    tauri::async_runtime::spawn_blocking(move || {
        let client = reqwest::Client::builder()
            .redirect(redirects())
            .timeout(Duration::from_secs(3))
            .build();
        let Ok(client) = client else {
            tracing::error!("browser validation client unavailable");
            return;
        };
        while !manager.is_quitting() {
            if let Ok(mail) = Mailbox::open()
                && let Ok(root) = dkm_native::root()
                && let Ok(lock) = File::options()
                    .create(true)
                    .truncate(false)
                    .read(true)
                    .write(true)
                    .open(root.join("running.lock"))
                && lock.try_lock().is_ok()
            {
                while !manager.is_quitting() && root.join("host.json").is_file() {
                    match mail.next_request() {
                        Ok(Some(d)) => {
                            let value = if authorized(&d.origin) {
                                match decode(&d.body) {
                                    Ok(r) => tauri::async_runtime::block_on(dispatch(
                                        &manager, &client, &d, &r,
                                    ))
                                    .unwrap_or_else(|e| error(&r.id, e)),
                                    Err(e) => error("", e),
                                }
                            } else {
                                error("", "origin")
                            };
                            if mail.respond(&d.key, value).is_err() {
                                break;
                            }
                        }
                        Ok(None) => std::thread::sleep(Duration::from_millis(60)),
                        Err(_) => break,
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    });
}

/// The engine downloads a gzip-coded file and expands it (ADR-031); any
/// other coding would be saved as the wrong bytes, so the browser keeps it.
fn gzip_or_identity(v: &[u8]) -> bool {
    let v = v.trim_ascii();
    [&b"gzip"[..], b"x-gzip", b"identity"]
        .iter()
        .any(|c| v.eq_ignore_ascii_case(c))
}

/// Validate the download and return the file name the server suggests
/// (`Content-Disposition`, else the final URL's last segment), already
/// checked to be one safe path component.
async fn validate_get(client: &reqwest::Client, url: &str, r: &Request) -> Result<Option<String>> {
    let mut get = client.get(url).header("Accept-Encoding", "identity");
    if let Some(tag) = &r.etag {
        get = get.header("If-Match", tag)
    }
    if let Some(c) = &r.cookie {
        get = get.header("Cookie", c)
    }
    if let Some(v) = &r.referer {
        get = get.header("Referer", v)
    }
    if let Some(ua) = &r.user_agent {
        get = get.header("User-Agent", ua)
    }
    let res = get
        .send()
        .await
        .map_err(|e| if e.is_timeout() { "timeout" } else { "network" })?;
    let h = res.headers();
    if res.status() != 200
        || !h
            .get_all("content-encoding")
            .iter()
            .all(|v| gzip_or_identity(v.as_bytes()))
        || h.get_all("content-encoding").iter().count() > 1
        || h.contains_key("content-range")
        || h.contains_key("www-authenticate")
    {
        return Err("representation");
    }
    let mime = h
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if matches!(mime.as_str(), "text/html" | "application/xhtml+xml")
        || (r.op == Op::CaptureMedia && !mime.starts_with("video/") && !mime.starts_with("audio/"))
    {
        return Err("unsupported");
    }
    // The browser's size must match when both sides know it; a strong
    // ETag the browser saw must still be the server's.
    if let (Some(want), Some(got)) = (r.expected_bytes, res.content_length())
        && want != got
    {
        return Err("changed");
    }
    if let Some(tag) = &r.etag
        && (h.get_all("etag").iter().count() != 1
            || h.get("etag").and_then(|v| v.to_str().ok()) != Some(tag)
            || res.content_length() != r.expected_bytes)
    {
        return Err("changed");
    }
    let disposition = h.get("content-disposition").and_then(|v| v.to_str().ok());
    Ok(http_transport::suggested_name(res.url(), disposition))
}
async fn one(
    m: &DownloadManager,
    client: &reqwest::Client,
    d: &Delivery,
    r: &Request,
    key: String,
    url: Option<&str>,
) -> Result<Value> {
    let mut prior = m
        .store
        .reservation(key.clone())
        .await
        .map_err(|_| "storage")?;
    if r.op == Op::GetDownloadStatus {
        let entry = prior.ok_or("missing")?;
        let state = match entry.task {
            Some(id) => m
                .get_details(id)
                .await
                .map(|s| s.state)
                .unwrap_or_else(|_| "Removed".into()),
            None => "Reserved".into(),
        };
        return Ok(json!({"state":state,"task":entry.task}));
    }
    let mut name = None;
    if let Some(url) = url {
        if let Some(ref row) = prior {
            if row.url != url || row.size != r.expected_bytes || row.tag != r.etag {
                return Err("conflict");
            }
            if row.task.is_some() && r.op == Op::Prepare {
                return Err("committed");
            }
        }
        if prior.is_none() || r.op == Op::Prepare {
            name = tokio::time::timeout(d.remaining(), validate_get(client, url, r))
                .await
                .map_err(|_| "timeout")??;
            if r.op == Op::Prepare {
                let folder = m.get_settings().await.download_dir;
                tokio::task::spawn_blocking(move || {
                    let dir = std::path::Path::new(&folder);
                    if !dir.is_absolute() {
                        return Err("destination");
                    }
                    std::fs::create_dir_all(dir).map_err(|_| "destination")?;
                    let probe = dir.join(format!(".dkm-{}.tmp", Uuid::new_v4()));
                    drop(File::create_new(&probe).map_err(|_| "destination")?);
                    std::fs::remove_file(probe).map_err(|_| "destination")
                })
                .await
                .map_err(|_| "destination")??;
            }
            if d.expired() || m.is_quitting() {
                return Err("timeout");
            }
        }
        if prior.is_none() {
            let row = Reservation {
                url: url.into(),
                token: Uuid::new_v4().to_string(),
                tag: r.etag.clone(),
                size: r.expected_bytes,
                task: None,
            };
            m.store
                .reserve(key, row.clone())
                .await
                .map_err(|_| "storage")?;
            hold(
                &row.token,
                Held {
                    auth: r.auth(),
                    name: name.clone(),
                },
            );
            prior = Some(row);
        }
    }
    let row = prior.ok_or("missing")?;
    if r.op == Op::Prepare {
        return Ok(json!({"v":1,"id":r.id,"status":"ready","reservation":row.token}));
    }
    if r.op == Op::Commit && r.reservation.as_ref() != Some(&row.token) {
        return Err("token");
    }
    if d.expired() || m.is_quitting() {
        return Err("timeout");
    }
    // A replayed commit while the dialog is open must not start it.
    if row.task.is_none() && crate::confirm::is_waiting(&row.token) {
        return Ok(Value::Null);
    }
    let task = match row.task {
        Some(id) => id,
        None => {
            let mut req = AddDownloadRequest {
                url: row.url,
                ..Default::default()
            };
            // addDownload carries its identity itself; commit finds the
            // one held at prepare.
            apply(
                &mut req,
                if r.op == Op::Commit {
                    take(&row.token)
                } else {
                    Held {
                        auth: r.auth(),
                        name,
                    }
                },
            );
            // A single download the user started in the browser waits for
            // the file name and folder (ADR-030); the extension only needs
            // to know DKM accepted it. Batches start as before.
            if matches!(r.op, Op::Commit | Op::AddDownload | Op::CaptureMedia)
                && crate::confirm::ask(m, &row.token, req.clone()).await
            {
                return Ok(Value::Null);
            }
            m.enqueue(req, Some(row.token))
                .await
                .map_err(|_| "queue")?
                .id
        }
    };
    Ok(json!(task))
}
/// Most choices one reply carries, keeping frames well under the limit.
const MAX_CHOICES: usize = 48;

/// The URL a media job is recorded under: the manifest, or the first track.
fn media_url(r: &Request) -> Result<url::Url> {
    let s = match &r.tracks {
        Some(t) => t.first().map(|t| t.url.as_str()),
        None => r.url.as_deref(),
    };
    url::Url::parse(s.ok_or("url")?).map_err(|_| "url")
}

async fn catalog(m: &DownloadManager, d: &Delivery, r: &Request) -> Result<media_engine::Catalog> {
    let cancel = tokio_util::sync::CancellationToken::new();
    let work = async {
        match &r.tracks {
            Some(tracks) => {
                let mut refs = vec![];
                for t in tracks {
                    let url = url::Url::parse(&t.url).map_err(|_| media_engine::MediaError::Url)?;
                    let auth =
                        media_engine::fetch::Auth::new(t.cookie.as_deref(), t.referer.as_deref())?;
                    refs.push(media_engine::tracks::TrackRef {
                        url,
                        auth: Some(std::sync::Arc::new(auth)),
                    });
                }
                let dir = m.get_settings().await.ffmpeg_dir;
                // Answer before the reply deadline with whatever was
                // identified in time.
                let budget = d
                    .remaining()
                    .saturating_sub(std::time::Duration::from_millis(900));
                m.media
                    .inspect_tracks(
                        &refs,
                        dir.as_deref().map(std::path::Path::new),
                        budget,
                        &cancel,
                    )
                    .await
            }
            None => {
                let url = media_url(r).map_err(|_| media_engine::MediaError::Url)?;
                m.media.inspect(&url, &cancel).await
            }
        }
    };
    match tokio::time::timeout(d.remaining(), work).await {
        Ok(Ok(c)) => Ok(c),
        Ok(Err(e)) => Err(e.code()),
        Err(_) => {
            cancel.cancel();
            Err("timeout")
        }
    }
}

async fn inspect_media(m: &DownloadManager, d: &Delivery, r: &Request) -> Result<Value> {
    let mut c = catalog(m, d, r).await?;
    c.choices.truncate(MAX_CHOICES);
    serde_json::to_value(&c).map_err(|_| "media")
}

async fn add_media(m: &DownloadManager, d: &Delivery, r: &Request, key: String) -> Result<Value> {
    if let Some(task) = m.media.task_for(&key).await {
        return Ok(json!(task));
    }
    // A retry while the dialog is open must not ask twice or start it.
    if crate::confirm::is_waiting(&key) {
        return Ok(Value::Null);
    }
    let c = catalog(m, d, r).await?;
    let sel = r.selection.clone().ok_or("selection")?;
    let selection = media_engine::Selection {
        video: sel.video,
        audio: sel.audio,
        audio_only: sel.audio_only,
    };
    c.select(&selection).map_err(|e| e.code())?;
    let url = media_url(r)?;
    if d.expired() || m.is_quitting() {
        return Err("timeout");
    }
    let settings = m.get_settings().await;
    let dest = std::path::PathBuf::from(&settings.download_dir);
    if !dest.is_absolute() {
        return Err("destination");
    }
    let title = r
        .title
        .as_deref()
        .filter(|t| !t.trim().is_empty())
        .unwrap_or("media");
    let job = crate::confirm::MediaJob {
        key: key.clone(),
        url: url.clone(),
        catalog: c.clone(),
        selection: selection.clone(),
    };
    if crate::confirm::ask_media(m, job, title).await {
        return Ok(Value::Null);
    }
    let id = m.allocate_id().await;
    let cancel = tokio_util::sync::CancellationToken::new();
    // Planning may outlive the reply deadline; a retried request with the
    // same ID then finds the job through its request key.
    m.media
        .add(
            id,
            Some(key),
            &url,
            &c,
            selection,
            title,
            &dest,
            settings.ffmpeg_dir.as_deref().map(std::path::Path::new),
            &cancel,
        )
        .await
        .map(|task| json!(task))
        .map_err(|e| e.code())
}

async fn dispatch(
    m: &DownloadManager,
    client: &reqwest::Client,
    d: &Delivery,
    r: &Request,
) -> Result<Value> {
    if d.expired() || m.is_quitting() {
        return Err("timeout");
    }
    let key = format!("{}{}", d.origin, r.id);
    if matches!(
        r.op,
        Op::Prepare | Op::AddDownload | Op::AddBatchDownloads | Op::CaptureMedia | Op::AddMedia
    ) {
        let payload = json!([
            format!("{:?}", r.op),
            r.url,
            r.urls,
            r.etag,
            r.expected_bytes,
            r.selection,
            r.title,
            // Bind cookies by digest so none reach the request store.
            r.cookie
                .as_deref()
                .map(|c| format!("{:x}", Sha256::digest(c.as_bytes()))),
            r.referer,
            r.user_agent
        ])
        .to_string();
        if !m
            .store
            .bind_request(key.clone(), payload.into_bytes())
            .await
            .map_err(|_| "storage")?
        {
            return Err("conflict");
        }
    }
    let mut ack = json!({"v":1,"id":r.id,"status":"accepted"});
    match r.op {
        Op::Release => {
            m.store
                .release_reservation(key, r.reservation.clone().ok_or("token")?)
                .await
                .map_err(|_| "storage")?;
        }
        Op::Ping => ack["status"] = json!("online"),
        Op::InspectMedia => ack["media"] = inspect_media(m, d, r).await?,
        Op::AddMedia => ack["task"] = add_media(m, d, r, key).await?,
        Op::Handshake => {
            ack["capabilities"] = json!([
                "prepare",
                "commit",
                "release",
                "addDownload",
                "addBatchDownloads",
                "captureMedia",
                "getDownloadStatus",
                "inspectMedia",
                "addMedia"
            ])
        }
        Op::AddBatchDownloads => {
            let mut results = Vec::new();
            for (i, u) in r.urls.as_ref().ok_or("batch")?.iter().enumerate() {
                let item = one(m, client, d, r, format!("{key}/{i}"), Some(u)).await;
                results.push(match item {
                    Ok(task) => json!({"task":task}),
                    Err(e) => json!({"error":e}),
                });
                if d.expired() {
                    return Err("timeout");
                }
            }
            if results.iter().any(|item| item.get("error").is_some()) {
                ack["status"] = json!(if results.iter().all(|item| item.get("error").is_some()) {
                    "error"
                } else {
                    "partial"
                });
                ack["code"] = json!("batchItems");
            }
            ack["results"] = Value::Array(results);
        }
        _ => {
            let value = one(m, client, d, r, key, r.url.as_deref()).await?;
            match r.op {
                Op::Prepare => return Ok(value),
                Op::Commit => {}
                Op::GetDownloadStatus => ack["download"] = value,
                _ => ack["task"] = value,
            }
        }
    }
    Ok(ack)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// Serves one canned response per connection and returns its URL.
    async fn serve(head: &'static str) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                let mut buf = [0; 2048];
                let _ = s.read(&mut buf).await;
                let _ = s
                    .write_all(format!("{head}\r\nConnection: close\r\n\r\nabcdefg").as_bytes())
                    .await;
            }
        });
        format!("http://{addr}/file.bin")
    }
    fn request(op: &str, etag: Option<&str>) -> Request {
        let mut v = json!({"v":1,"id":Uuid::new_v4().to_string(),"op":op,"url":"http://h/f"});
        if let Some(t) = etag {
            v["etag"] = json!(t);
            v["expectedBytes"] = json!(7);
        }
        decode(v.to_string().as_bytes()).unwrap()
    }
    fn client() -> reqwest::Client {
        reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap()
    }

    #[tokio::test]
    async fn plain_binary_get_is_admitted() {
        let url =
            serve("HTTP/1.1 200 OK\r\nContent-Type: application/zip\r\nContent-Length: 7").await;
        assert_eq!(
            validate_get(&client(), &url, &request("addDownload", None)).await,
            Ok(Some("file.bin".into()))
        );
    }

    #[tokio::test]
    async fn gzip_coded_files_are_admitted_for_the_engine_to_expand() {
        let url = serve(
            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Encoding: gzip\r\nContent-Length: 7",
        )
        .await;
        assert_eq!(
            validate_get(&client(), &url, &request("addDownload", None)).await,
            Ok(Some("file.bin".into()))
        );
    }

    #[tokio::test]
    async fn pages_redirects_auth_and_encoded_bodies_are_rejected() {
        for head in [
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: 7",
            "HTTP/1.1 302 Found\r\nLocation: /x\r\nContent-Length: 7",
            "HTTP/1.1 200 OK\r\nWWW-Authenticate: Basic\r\nContent-Length: 7",
            "HTTP/1.1 200 OK\r\nContent-Encoding: br\r\nContent-Length: 7",
            "HTTP/1.1 200 OK\r\nContent-Encoding: gzip, br\r\nContent-Length: 7",
            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-6/7\r\nContent-Length: 7",
        ] {
            let url = serve(head).await;
            let r = validate_get(&client(), &url, &request("addDownload", None)).await;
            assert!(r.is_err(), "{head}");
        }
        let url =
            serve("HTTP/1.1 200 OK\r\nContent-Type: application/zip\r\nContent-Length: 7").await;
        assert_eq!(
            validate_get(&client(), &url, &request("captureMedia", None)).await,
            Err("unsupported")
        );
    }

    #[tokio::test]
    async fn pinned_prepare_requires_matching_validators() {
        let ok = "HTTP/1.1 200 OK\r\nETag: \"v1\"\r\nContent-Disposition: attachment\r\nContent-Length: 7";
        let url = serve(ok).await;
        assert_eq!(
            validate_get(&client(), &url, &request("prepare", Some("\"v1\""))).await,
            Ok(Some("file.bin".into()))
        );
        // Since ADR-027 neither attachment nor the absence of Vary is needed.
        let plain =
            serve("HTTP/1.1 200 OK\r\nETag: \"v1\"\r\nVary: Cookie\r\nContent-Length: 7").await;
        assert_eq!(
            validate_get(&client(), &plain, &request("prepare", Some("\"v1\""))).await,
            Ok(Some("file.bin".into()))
        );
        for head in [
            "HTTP/1.1 200 OK\r\nETag: \"v2\"\r\nContent-Disposition: attachment\r\nContent-Length: 7",
            "HTTP/1.1 200 OK\r\nETag: \"v1\"\r\nContent-Length: 8",
        ] {
            let url = serve(head).await;
            assert_eq!(
                validate_get(&client(), &url, &request("prepare", Some("\"v1\""))).await,
                Err("changed"),
                "{head}"
            );
        }
    }

    /// A Drive-like origin: `/start` redirects (same origin) to `/file`,
    /// which needs the cookie and answers HTML without it. Requests are
    /// recorded so the test can check what was sent.
    async fn drive() -> (String, std::sync::Arc<Mutex<Vec<String>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let seen = std::sync::Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                let mut buf = vec![0; 4096];
                let n = s.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                log.lock().unwrap().push(req.clone());
                let head = if req.starts_with("GET /start?") {
                    "HTTP/1.1 302 Found\r\nLocation: /file?id=1&confirm=t\r\nContent-Length: 0"
                        .to_owned()
                } else if req.contains("\r\ncookie: SID=ok\r\n") {
                    "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"report.csv\"; filename*=UTF-8''b%C3%A1o%20c%C3%A1o.csv\r\nContent-Length: 7"
                        .to_owned()
                } else {
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 7".to_owned()
                };
                let _ = s
                    .write_all(format!("{head}\r\nConnection: close\r\n\r\nabcdefg").as_bytes())
                    .await;
            }
        });
        (format!("http://{addr}"), seen)
    }
    fn with_auth(op: &str, url: &str, cookie: Option<&str>) -> Request {
        let mut v = json!({"v":1,"id":Uuid::new_v4().to_string(),"op":op,"url":url,
            "referer":"https://drive.example/view","userAgent":"Mozilla/5.0 Test"});
        if let Some(c) = cookie {
            v["cookie"] = json!(c);
        }
        decode(v.to_string().as_bytes()).unwrap()
    }
    fn following() -> reqwest::Client {
        reqwest::Client::builder()
            .redirect(redirects())
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap()
    }

    #[tokio::test]
    async fn signed_links_with_cookies_follow_redirects_and_are_admitted() {
        let (base, seen) = drive().await;
        let url = format!("{base}/start?id=1&export=download");
        let r = with_auth("prepare", &url, Some("SID=ok"));
        // The server's name wins over the URL's last segment (`file`).
        assert_eq!(
            validate_get(&following(), &url, &r).await,
            Ok(Some("báo cáo.csv".into()))
        );
        let log = seen.lock().unwrap().join("\n---\n");
        assert!(log.contains("GET /file?id=1&confirm=t"), "{log}");
        assert!(log.contains("referer: https://drive.example/view"), "{log}");
        assert!(log.contains("user-agent: Mozilla/5.0 Test"), "{log}");
        // Without the cookie the site answers a page: never admitted, so
        // the browser keeps its download.
        let r = with_auth("prepare", &url, None);
        assert_eq!(
            validate_get(&following(), &url, &r).await,
            Err("unsupported")
        );
    }

    #[tokio::test]
    async fn redirect_loops_are_bounded() {
        let policy = following();
        // The HTTPS-to-HTTP rule needs a TLS origin and is covered by
        // review only; the redirect limit is checked here.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                let mut buf = [0; 2048];
                let _ = s.read(&mut buf).await;
                let _ = s
                    .write_all(b"HTTP/1.1 302 Found\r\nLocation: /again\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .await;
            }
        });
        let url = format!("http://{addr}/loop");
        let r = with_auth("prepare", &url, None);
        assert_eq!(validate_get(&policy, &url, &r).await, Err("network"));
    }

    #[test]
    fn held_cookies_are_taken_once_and_bounded() {
        let auth = Auth {
            cookie: Some("SID=held".into()),
            referer: None,
            user_agent: Some("UA".into()),
        };
        let token = Uuid::new_v4().to_string();
        let held = Held {
            auth,
            name: Some("báo cáo.csv".into()),
        };
        hold(&token, held.clone());
        assert_eq!(take(&token), held);
        assert_eq!(take(&token), Held::default());
        for _ in 0..HELD + 5 {
            hold(&Uuid::new_v4().to_string(), held.clone());
        }
        assert!(PENDING.lock().unwrap().len() <= HELD);
        let mut req = AddDownloadRequest::default();
        apply(&mut req, held);
        assert_eq!(req.file_name.as_deref(), Some("báo cáo.csv"));
        let headers = req.headers.unwrap();
        assert_eq!(headers[0].name, "Cookie");
        assert_eq!(req.user_agent.as_deref(), Some("UA"));
    }
}
