use crate::manager::{AddDownloadRequest, DownloadManager};
use dkm_native::{Delivery, Mailbox, Op, Request, Result, authorized, decode, error};
use download_engine::Reservation;
use serde_json::{Value, json};
use std::{fs::File, time::Duration};
use uuid::Uuid;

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
            .redirect(reqwest::redirect::Policy::none())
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

async fn validate_get(client: &reqwest::Client, url: &str, r: &Request) -> Result<()> {
    let mut get = client.get(url).header("Accept-Encoding", "identity");
    if let Some(tag) = &r.etag {
        get = get.header("If-Match", tag)
    }
    let res = get
        .send()
        .await
        .map_err(|e| if e.is_timeout() { "timeout" } else { "network" })?;
    let h = res.headers();
    if res.status() != 200
        || h.contains_key("content-encoding")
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
    if let Some(tag) = &r.etag
        && (h.get_all("etag").iter().count() != 1
            || h.get("etag").and_then(|v| v.to_str().ok()) != Some(tag)
            || res.content_length() != r.expected_bytes
            || h.contains_key("vary")
            || !h
                .get("content-disposition")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| {
                    v.split(';')
                        .next()
                        .unwrap_or("")
                        .eq_ignore_ascii_case("attachment")
                }))
    {
        return Err("changed");
    }
    Ok(())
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
            tokio::time::timeout(d.remaining(), validate_get(client, url, r))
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
    let task = match row.task {
        Some(id) => id,
        None => {
            m.enqueue(
                AddDownloadRequest {
                    url: row.url,
                    ..Default::default()
                },
                Some(row.token),
            )
            .await
            .map_err(|_| "queue")?
            .id
        }
    };
    Ok(json!(task))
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
        Op::Prepare | Op::AddDownload | Op::AddBatchDownloads | Op::CaptureMedia
    ) {
        let payload = json!([
            format!("{:?}", r.op),
            r.url,
            r.urls,
            r.etag,
            r.expected_bytes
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
        Op::Handshake => {
            ack["capabilities"] = json!([
                "prepare",
                "commit",
                "release",
                "addDownload",
                "addBatchDownloads",
                "captureMedia",
                "getDownloadStatus"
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
