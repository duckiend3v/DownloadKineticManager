//! Durable job control. Only invoke SQLite and file operations on blocking workers.
use super::{
    DownloadSegment, DownloadTask, Engine, Error, Metadata, Progress, Receipt, SegmentProgress,
    TransferOptions, disk,
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use sha2::{Digest, Sha256};
use shared_types::{DownloadConfig, NetworkConfig};
use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    num::NonZeroU64,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
    time::{Duration, Instant},
};
use tempfile::NamedTempFile;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use url::Url;

type Result<T> = std::result::Result<T, Error>;
type Span = (DownloadSegment, u64);

#[derive(Clone)]
pub struct Store {
    path: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reservation {
    pub url: String,
    pub token: String,
    pub size: Option<u64>,
    pub tag: Option<String>,
    pub task: Option<u64>,
}
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobDetails {
    pub id: u64,
    pub state: String,
    pub destination: String,
    pub file_name: String,
    pub source_redacted: Option<String>,
    pub written: u64,
    pub total: Option<u64>,
    pub needs_url: bool,
    pub sha256: Option<String>,
    pub segments: Vec<SegmentProgress>,
    pub config: DownloadConfig,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Per-run settings that are not persisted with the job: the resolved
/// network profile (which may hold secrets) and the live speed limit.
#[derive(Clone, Debug, Default)]
pub struct RunExtras {
    pub profile: http_transport::Profile,
    pub speed_limit: crate::SpeedLimit,
}

/// Mask userinfo, fragments, and query parameter values for safe display and logs.
pub fn redact_url(raw: &str) -> String {
    let Ok(mut url) = Url::parse(raw) else {
        return "[invalid URL]".into();
    };
    let _ = url.set_username("");
    let _ = url.set_password(None);
    url.set_fragment(None);
    let masked_query = url.query().map(|q| {
        q.split('&')
            .filter(|part| !part.is_empty())
            .map(|part| match part.split_once('=') {
                Some((k, _)) => format!("{k}=***"),
                None => "***".to_owned(),
            })
            .collect::<Vec<_>>()
            .join("&")
    });
    if let Some(q) = masked_query {
        url.set_query(if q.is_empty() { None } else { Some(&q) });
    }
    url.to_string()
}

fn hex_digest(bytes: Vec<u8>) -> Option<String> {
    if bytes.len() != 32 {
        return None;
    }
    let mut out = String::with_capacity(64);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    Some(out)
}

#[derive(Debug, serde::Serialize)]
pub struct JobInfo {
    pub id: u64,
    pub state: String,
    pub written: u64,
    pub total: Option<u64>,
    pub needs_url: bool,
}

#[derive(Clone, Default)]
pub struct Control {
    token: CancellationToken,
    action: Arc<AtomicU8>,
}
impl Control {
    pub fn pause(&self) {
        self.stop(1)
    }
    pub fn cancel(&self, delete_partial: bool) {
        self.stop(if delete_partial { 3 } else { 2 })
    }
    fn stop(&self, action: u8) {
        if self
            .action
            .compare_exchange(0, action, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            self.token.cancel();
        }
    }
}
trait Sql<T> {
    fn db(self) -> Result<T>;
}
impl<T> Sql<T> for rusqlite::Result<T> {
    fn db(self) -> Result<T> {
        self.map_err(|e| match e.sqlite_error_code() {
            Some(rusqlite::ErrorCode::DiskFull) => {
                Error::Disk("database", std::io::ErrorKind::StorageFull)
            }
            Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked) => {
                Error::Busy
            }
            _ => Error::Storage("SQLite operation"),
        })
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|_| Error::WorkerFailed)?
}
fn plain(url: &Url) -> Option<&str> {
    (url.query().is_none() && url.fragment().is_none()).then_some(url.as_str())
}
fn validate(c: DownloadConfig) -> Result<()> {
    let n = c.network;
    NetworkConfig::new(
        n.connect_timeout(),
        n.idle_timeout(),
        n.max_connections(),
        n.per_origin(),
    )?
    .with_pool(n.pool_idle(), n.keepalive())?;
    if c.max_segments.get() > DownloadConfig::MAX_WORKERS {
        return Err(Error::InvalidWorkers);
    }
    Ok(())
}

#[derive(Clone)]
pub(super) struct Job {
    store: Store,
    id: u64,
    _lease: Arc<File>,
}

impl Store {
    fn connect(&self) -> Result<Connection> {
        let db = Connection::open(&self.path).db()?;
        db.busy_timeout(Duration::from_secs(5)).db()?;
        db.execute_batch(
            "PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL; PRAGMA trusted_schema=OFF;",
        )
        .db()?;
        Ok(db)
    }
    fn existing_job(&self, id: u64) -> Result<(Job, Connection)> {
        let db = self.connect()?;
        if !db
            .query_row("SELECT EXISTS(SELECT 1 FROM tasks WHERE id=?)", [id], |r| {
                r.get::<_, bool>(0)
            })
            .db()?
        {
            return Err(Error::Storage("unknown job"));
        }
        Ok((self.lease(id)?, db))
    }
    fn lease(&self, id: u64) -> Result<Job> {
        let mut name = self.path.as_os_str().to_owned();
        name.push(format!(".{id}.lock"));
        let file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(name)
            .map_err(disk("open job lock"))?;
        fs2::FileExt::try_lock_exclusive(&file).map_err(|_| Error::Busy)?;
        Ok(Job {
            store: self.clone(),
            id,
            _lease: Arc::new(file),
        })
    }
    pub async fn open(path: PathBuf) -> Result<Self> {
        blocking(move || {
            let mut store = Self { path };
            let mut db = store.connect()?;
            store.path = store
                .path
                .canonicalize()
                .map_err(disk("resolve database"))?;
            let mode: String = db
                .query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))
                .db()?;
            if mode != "wal" {
                return Err(Error::Storage("WAL unavailable"));
            }
            let tx = db
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .db()?;
            let version = tx
                .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                .db()?;
            match version {
                0 => tx.execute_batch(include_str!("schema.sql")).db()?,
                1 | 2 => {}
                _ => return Err(Error::Storage("unsupported schema")),
            }
            if version < 2 {
                tx.execute_batch(
                    "ALTER TABLE tasks ADD COLUMN file_key TEXT;
                    INSERT INTO migrations(version) VALUES(2);
                    PRAGMA user_version=2;",
                )
                .db()?;
            }
            tx.execute_batch("CREATE TABLE IF NOT EXISTS reservations(
 request TEXT PRIMARY KEY,url TEXT NOT NULL,token TEXT NOT NULL UNIQUE,size INTEGER,tag TEXT,task INTEGER UNIQUE) STRICT;
CREATE TABLE IF NOT EXISTS request_bindings(request TEXT PRIMARY KEY,digest BLOB NOT NULL) STRICT;").db()?;
            tx.commit().db()?;
            let mut previous = 0u64;
            loop {
                let Some(id) = db
                    .query_row(
                        "SELECT min(id) FROM tasks WHERE id>?1 AND state!='Cancelled'",
                        [previous],
                        |r| r.get::<_, Option<u64>>(0),
                    )
                    .db()?
                else {
                    break;
                };
                previous = id;
                match store.lease(id) {
                    Ok(job) => job.reconcile(&mut db)?,
                    Err(Error::Busy) => continue,
                    Err(e) => return Err(e),
                }
            }
            Ok(store)
        })
        .await
    }
    pub async fn list(&self) -> Result<Vec<JobInfo>> {
        let s = self.clone();
        blocking(move || {
            let db = s.connect()?;
            let mut stmt = db
                .prepare(
                    "SELECT id,state,coalesce(written,0),total,
                 state='UrlRequired' OR (source IS NULL AND state IN ('Pending','Paused','Failed'))
                 FROM tasks LEFT JOIN checkpoints ON task=id ORDER BY id",
                )
                .db()?;
            let rows = stmt
                .query_map([], |r| {
                    Ok(JobInfo {
                        id: r.get(0)?,
                        state: r.get(1)?,
                        written: r.get(2)?,
                        total: r.get(3)?,
                        needs_url: r.get(4)?,
                    })
                })
                .db()?;
            rows.collect::<rusqlite::Result<Vec<_>>>().db()
        })
        .await
    }
    /// Bind the request to one canonical payload, including batch order.
    pub async fn bind_request(&self, key: String, payload: Vec<u8>) -> Result<bool> {
        let s = self.clone();
        blocking(move || {
            let db = s.connect()?;
            let digest = Sha256::digest(&payload).to_vec();
            db.execute(
                "INSERT OR IGNORE INTO request_bindings VALUES(?,?)",
                params![key, digest],
            )
            .db()?;
            db.query_row(
                "SELECT digest=? FROM request_bindings WHERE request=?",
                params![digest, key],
                |r| r.get(0),
            )
            .db()
        })
        .await
    }
    pub async fn reservation(&self, key: String) -> Result<Option<Reservation>> {
        let s = self.clone();
        blocking(move || {
            s.connect()?
                .query_row(
                    "SELECT url,token,size,tag,task FROM reservations WHERE request=?",
                    [key],
                    |r| {
                        Ok(Reservation {
                            url: r.get(0)?,
                            token: r.get(1)?,
                            size: r.get(2)?,
                            tag: r.get(3)?,
                            task: r.get(4)?,
                        })
                    },
                )
                .optional()
                .db()
        })
        .await
    }
    pub async fn release_reservation(&self, key: String, token: String) -> Result<()> {
        let s = self.clone();
        blocking(move || {
            let mut db = s.connect()?;
            let tx = db.transaction().db()?;
            if tx
                .execute(
                    "DELETE FROM reservations WHERE request=? AND token=? AND task IS NULL",
                    params![key, token],
                )
                .db()?
                == 1
            {
                tx.execute("DELETE FROM request_bindings WHERE request=?", [key])
                    .db()?;
            }
            tx.commit().db()
        })
        .await
    }
    pub async fn reserve(&self, key: String, r: Reservation) -> Result<()> {
        let s = self.clone();
        blocking(move || {
            let inserted = s.connect()?.execute(
                "INSERT INTO reservations(request,url,token,size,tag)
                 SELECT ?,?,?,?,? WHERE (SELECT count(*) FROM reservations WHERE task IS NULL)<1024",
                params![key,r.url,r.token,r.size,r.tag],
            ).db()?;
            if inserted!=1{return Err(Error::Busy)}
            Ok(())
        }).await
    }
    pub async fn last_reserved_id(&self) -> Result<u64> {
        let s = self.clone();
        blocking(move || {
            s.connect()?
                .query_row("SELECT coalesce(max(task),0) FROM reservations", [], |r| {
                    r.get(0)
                })
                .db()
        })
        .await
    }
    pub async fn insert(
        &self,
        task: &DownloadTask,
        expected: Option<[u8; 32]>,
        redirects: u8,
    ) -> Result<()> {
        self.insert_reserved(task, expected, redirects, None).await
    }
    pub async fn insert_reserved(
        &self,
        task: &DownloadTask,
        expected: Option<[u8; 32]>,
        redirects: u8,
        token: Option<String>,
    ) -> Result<()> {
        let (s, id, url, path, config) = (
            self.clone(),
            task.id().get(),
            task.source().clone(),
            task.destination().to_owned(),
            *task.config(),
        );
        blocking(move || {
            validate(config)?;
            let path = super::validate_path(
                std::path::absolute(path).map_err(disk("resolve destination"))?,
            )?;
            let path = path.to_str().ok_or(Error::InvalidDestination)?;
            let mut db = s.connect()?;
            let tx = db.transaction().db()?;
            tx.execute(
                "INSERT INTO tasks(id,source,destination,state) VALUES(?,?,?,'Pending')",
                params![id, plain(&url), path],
            )
            .db()?;
            tx.execute(
                "INSERT INTO settings VALUES(?,?,?,?)",
                params![
                    id,
                    serde_json::to_string(&config)
                        .map_err(|_| Error::Storage("encode settings"))?,
                    redirects,
                    expected
                ],
            )
            .db()?;
            if let Some(token) = token
                && tx
                    .execute(
                        "UPDATE reservations SET task=? WHERE token=? AND url=? AND task IS NULL",
                        params![id, token, url.as_str()],
                    )
                    .db()?
                    != 1
            {
                return Err(Error::Busy);
            }
            tx.commit().db()
        })
        .await
    }
    pub async fn list_details(&self) -> Result<Vec<JobDetails>> {
        let s = self.clone();
        blocking(move || {
            let db = s.connect()?;
            let mut stmt = db
                .prepare(
                    "SELECT t.id,t.state,t.destination,t.source,coalesce(c.written,0),t.total,
                     t.state='UrlRequired' OR (t.source IS NULL AND t.state IN ('Pending','Paused','Failed')),
                     t.digest,s.config,
                     coalesce((SELECT min(recorded) FROM history h WHERE h.task=t.id),0),
                     coalesce((SELECT max(recorded) FROM history h WHERE h.task=t.id),0)
                     FROM tasks t
                     JOIN settings s ON s.task=t.id
                     LEFT JOIN checkpoints c ON c.task=t.id
                     ORDER BY t.id",
                )
                .db()?;
            let rows = stmt
                .query_map([], |r| {
                    let id: u64 = r.get(0)?;
                    let state: String = r.get(1)?;
                    let destination: String = r.get(2)?;
                    let source: Option<String> = r.get(3)?;
                    let written: u64 = r.get(4)?;
                    let total: Option<u64> = r.get(5)?;
                    let needs_url: bool = r.get(6)?;
                    let digest: Option<Vec<u8>> = r.get(7)?;
                    let cfg_raw: String = r.get(8)?;
                    let created_at: i64 = r.get(9)?;
                    let updated_at: i64 = r.get(10)?;
                    Ok((
                        id,
                        state,
                        destination,
                        source,
                        written,
                        total,
                        needs_url,
                        digest,
                        cfg_raw,
                        created_at,
                        updated_at,
                    ))
                })
                .db()?
                .collect::<rusqlite::Result<Vec<_>>>()
                .db()?;
            drop(stmt);
            let mut seg_stmt = db
                .prepare("SELECT start,stop,cursor FROM segments WHERE task=?1 ORDER BY start")
                .db()?;
            let mut out = Vec::with_capacity(rows.len());
            for (
                id,
                state,
                destination,
                source,
                written,
                total,
                needs_url,
                digest,
                cfg_raw,
                created_at,
                updated_at,
            ) in rows
            {
                let config: DownloadConfig =
                    serde_json::from_str(&cfg_raw).map_err(|_| Error::Storage("decode settings"))?;
                let segments = seg_stmt
                    .query_map([id], |r| {
                        let start: u64 = r.get(0)?;
                        let end: u64 = r.get(1)?;
                        let cursor: u64 = r.get(2)?;
                        Ok(SegmentProgress {
                            start,
                            end,
                            written: cursor.saturating_sub(start),
                        })
                    })
                    .db()?
                    .collect::<rusqlite::Result<Vec<_>>>()
                    .db()?;
                let file_name = Path::new(&destination)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("download")
                    .to_owned();
                out.push(JobDetails {
                    id,
                    state,
                    destination,
                    file_name,
                    source_redacted: source.as_deref().map(redact_url),
                    written,
                    total,
                    needs_url,
                    sha256: digest.and_then(hex_digest),
                    segments,
                    config,
                    created_at,
                    updated_at,
                });
            }
            Ok(out)
        })
        .await
    }
    /// Remove a terminal job record from SQLite without deleting completed files.
    pub async fn remove(&self, id: u64) -> Result<()> {
        let s = self.clone();
        blocking(move || {
            let (j, mut db) = s.existing_job(id)?;
            let state = j.saved(&db)?.state;
            if !matches!(state.as_str(), "Completed" | "Cancelled" | "Failed") {
                return Err(Error::Busy);
            }
            let tx = db.transaction().db()?;
            for sql in [
                "DELETE FROM segments WHERE task=?1",
                "DELETE FROM checkpoints WHERE task=?1",
                "DELETE FROM settings WHERE task=?1",
                "DELETE FROM history WHERE task=?1",
                "DELETE FROM tasks WHERE id=?1",
            ] {
                tx.execute(sql, [id]).db()?;
            }
            tx.commit().db()
        })
        .await
    }
    pub async fn cancel(&self, id: u64, delete: bool) -> Result<()> {
        let s = self.clone();
        blocking(move || {
            let (j, mut db) = s.existing_job(id)?;
            j.reconcile(&mut db)?;
            j.cancel(&db, delete)
        })
        .await
    }
    /// Fresh URL overrides the stored source after expiry. Supply signed URLs on each run.
    pub async fn run(
        &self,
        engine: &Engine,
        id: u64,
        url: Option<String>,
        control: Control,
        updates: watch::Sender<Option<Progress>>,
    ) -> Result<Receipt> {
        self.run_inner(
            engine,
            id,
            url,
            control,
            updates,
            None,
            None,
            RunExtras::default(),
        )
        .await
    }
    #[allow(clippy::too_many_arguments)]
    pub async fn run_with_telemetry(
        &self,
        engine: &Engine,
        id: u64,
        url: Option<String>,
        control: Control,
        updates: watch::Sender<Option<Progress>>,
        segments: watch::Sender<Vec<SegmentProgress>>,
        monitor_tx: tokio::sync::oneshot::Sender<http_transport::NetworkMonitor>,
        extras: RunExtras,
    ) -> Result<Receipt> {
        self.run_inner(
            engine,
            id,
            url,
            control,
            updates,
            Some(segments),
            Some(monitor_tx),
            extras,
        )
        .await
    }
    #[allow(clippy::too_many_arguments)]
    async fn run_inner(
        &self,
        engine: &Engine,
        id: u64,
        url: Option<String>,
        control: Control,
        updates: watch::Sender<Option<Progress>>,
        segments_tx: Option<watch::Sender<Vec<SegmentProgress>>>,
        monitor_tx: Option<tokio::sync::oneshot::Sender<http_transport::NetworkMonitor>>,
        extras: RunExtras,
    ) -> Result<Receipt> {
        let s = self.clone();
        let (job, mut task, options) = blocking(move || {
            let (j, mut db) = s.existing_job(id)?;
            // The writer validates partial prefixes under its exclusive handle.
            // Avoid another full prefix hash here after startup reconciliation.
            if matches!(j.saved(&db)?.state.as_str(), "Finalizing" | "Deleting") {
                j.reconcile(&mut db)?;
            }
            let (src, path, state, settings, redirects, expected) = db
                .query_row(
                    "SELECT source,destination,state,config,redirects,expected
                 FROM tasks JOIN settings ON id=task WHERE id=?",
                    [id],
                    |r| {
                        Ok((
                            r.get::<_, Option<String>>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, String>(3)?,
                            r.get(4)?,
                            r.get(5)?,
                        ))
                    },
                )
                .db()?;
            if matches!(
                state.as_str(),
                "Completed" | "Cancelled" | "Finalizing" | "Deleting"
            ) {
                return Err(Error::Storage("terminal job"));
            }
            if state == "UrlRequired" && url.is_none() {
                return Err(Error::UrlRequired);
            }
            let cfg =
                serde_json::from_str(&settings).map_err(|_| Error::Storage("decode settings"))?;
            validate(cfg)?;
            let task = DownloadTask::new(
                NonZeroU64::new(id).ok_or(Error::Storage("invalid ID"))?,
                &url.or(src).ok_or(Error::UrlRequired)?,
                path.into(),
                cfg,
            )?;
            db.execute(
                "UPDATE tasks SET state='Running',source=? WHERE id=?",
                params![plain(task.source()), id],
            )
            .db()?;
            Ok((
                j,
                task,
                TransferOptions {
                    max_redirects: redirects,
                    expected_sha256: expected,
                    additional_ca_pem: None,
                    profile: extras.profile,
                    speed_limit: extras.speed_limit,
                },
            ))
        })
        .await?;
        let result = engine
            .execute_with_telemetry(
                &mut task,
                options,
                control.token.clone(),
                updates,
                segments_tx,
                monitor_tx,
                Some(job.clone()),
            )
            .await;
        let Err(err) = result else { return result };
        blocking(move || {
            let db = job.store.connect()?;
            let (state, error) = match err {
                Error::Cancelled => match control.action.load(Ordering::Acquire) {
                    2 | 3 => {
                        job.cancel(&db, control.action.load(Ordering::Acquire) == 3)?;
                        return Err(Error::Cancelled);
                    }
                    _ => ("Paused", Error::Paused),
                },
                Error::Http(401 | 403 | 410) => ("UrlRequired", Error::UrlRequired),
                other => ("Failed", other),
            };
            let tx = db.unchecked_transaction().db()?;
            if matches!(error, Error::Integrity) {
                clear(&tx, id)?;
            }
            tx.execute(
                "UPDATE tasks SET state=? WHERE id=? AND state='Running'",
                params![state, id],
            )
            .db()?;
            tx.commit().db()?;
            Err(error)
        })
        .await
    }
}

struct Saved {
    expected: Option<[u8; 32]>,
    file_key: Option<String>,
    path: PathBuf,
    part: Option<PathBuf>,
    state: String,
    total: Option<u64>,
    digest: Option<[u8; 32]>,
    resource: Option<[u8; 32]>,
    etag: Option<String>,
    modified: Option<String>,
    written: u64,
}
fn hash_region(
    file: &mut File,
    start: u64,
    count: u64,
    cancel: &CancellationToken,
) -> Result<Sha256> {
    file.seek(SeekFrom::Start(start))
        .map_err(disk("seek checkpoint"))?;
    let mut hash = Sha256::new();
    let mut remaining = count;
    let mut buf = [0u8; 65536];
    while remaining > 0 {
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let n = remaining.min(buf.len() as u64) as usize;
        file.read_exact(&mut buf[..n])
            .map_err(disk("read checkpoint"))?;
        hash.update(&buf[..n]);
        remaining -= n as u64;
    }
    Ok(hash)
}
// Bind a managed pathname to the file originally opened by the writer.
// A hard link would expose later writes through an unrelated pathname.
fn file_key(file: &File) -> Result<Option<String>> {
    #[cfg(windows)]
    {
        let info = winapi_util::file::information(file).map_err(disk("identify partial"))?;
        Ok(
            (info.number_of_links() == 1 && info.file_attributes() & 0x400 == 0)
                .then(|| format!("{}:{}", info.volume_serial_number(), info.file_index())),
        )
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let info = file.metadata().map_err(disk("identify partial"))?;
        Ok((info.is_file() && info.nlink() == 1).then(|| format!("{}:{}", info.dev(), info.ino())))
    }
}

fn path_key(path: &Path) -> Result<Option<String>> {
    match fs::symlink_metadata(path) {
        Ok(info) if !info.is_file() => return Ok(None),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(disk("inspect managed path")(e)),
        _ => {}
    }
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Metadata-only access works while the writer denies data reads.
        options.access_mode(0);
    }
    file_key(&options.open(path).map_err(disk("identify managed path"))?)
}

fn verified_file(path: &Path, s: &Saved) -> Result<Option<File>> {
    let (Some(n), Some(digest)) = (s.total, s.digest) else {
        return Ok(None);
    };
    let Some(key) = path_key(path)? else {
        return Ok(None);
    };
    if s.file_key.as_ref().is_some_and(|k| k != &key)
        || s.written != n
        || s.expected.is_some_and(|d| d != digest)
    {
        return Ok(None);
    }
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Allow readers and our move, deny data writers through settlement.
        options.share_mode(1 | 4);
    }
    let mut file = options.open(path).map_err(disk("open recovery file"))?;
    if file_key(&file)?.as_ref() != Some(&key)
        || file.metadata().map_err(disk("size recovery file"))?.len() != n
        || <[u8; 32]>::from(hash_region(&mut file, 0, n, &CancellationToken::new())?.finalize())
            != digest
        || path_key(path)? != Some(key)
    {
        return Ok(None);
    }
    Ok(Some(file))
}
fn clear(db: &Connection, id: u64) -> Result<()> {
    db.execute("DELETE FROM segments WHERE task=?", [id]).db()?;
    db.execute("DELETE FROM checkpoints WHERE task=?", [id])
        .db()?;
    Ok(())
}

impl Job {
    fn saved(&self, db: &Connection) -> Result<Saved> {
        let s=db.query_row(
            "SELECT destination,part,state,total,digest,resource,etag,modified,coalesce(written,0),file_key,expected
             FROM tasks JOIN settings ON settings.task=id LEFT JOIN checkpoints ON checkpoints.task=id WHERE id=?",
            [self.id],|r|Ok(Saved{
                path:r.get::<_,String>(0)?.into(),
                part:r.get::<_,Option<String>>(1)?.map(Into::into),
                state:r.get(2)?,total:r.get(3)?,digest:r.get(4)?,
                resource:r.get(5)?,etag:r.get(6)?,modified:r.get(7)?,written:r.get(8)?,file_key:r.get(9)?,expected:r.get(10)?
            })
        ).db()?;
        if !s.path.is_absolute()
            || s.part.as_ref().is_some_and(|p| {
                p.parent() != s.path.parent()
                    || p == &s.path
                    || !p
                        .file_name()
                        .and_then(|v| v.to_str())
                        .is_some_and(|v| v.starts_with(".velocitydm-") && v.ends_with(".part"))
            })
        {
            return Err(Error::Storage("invalid managed path"));
        }
        Ok(s)
    }
    fn cancel(&self, db: &Connection, delete: bool) -> Result<()> {
        let s = self.saved(db)?;
        if matches!(s.state.as_str(), "Completed" | "Finalizing") {
            return Err(Error::Storage("publication already claimed"));
        }
        if delete {
            db.execute("UPDATE tasks SET state='Deleting' WHERE id=?", [self.id])
                .db()?;
            if let Some(p) = s.part
                && s.file_key.is_some()
                && path_key(&p)? == s.file_key
                && let Err(e) = fs::remove_file(p)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                return Err(disk("delete partial")(e));
            }
            let tx = db.unchecked_transaction().db()?;
            clear(&tx, self.id)?;
            tx.execute(
                "UPDATE tasks SET part=NULL,file_key=NULL,state='Cancelled' WHERE id=?",
                [self.id],
            )
            .db()?;
            tx.commit().db()?;
        } else {
            db.execute("UPDATE tasks SET state='Cancelled' WHERE id=?", [self.id])
                .db()?;
        }
        Ok(())
    }
    fn complete(&self, db: &Connection) -> Result<()> {
        let changed = db
            .execute(
                "UPDATE tasks SET state='Completed',part=NULL WHERE id=? AND state='Finalizing'",
                [self.id],
            )
            .db()?;
        if changed != 1 {
            return Err(Error::Storage("missing publication intent"));
        }
        Ok(())
    }
    fn reconcile(&self, db: &mut Connection) -> Result<()> {
        let s = self.saved(db)?;
        if s.state == "Deleting" {
            return self.cancel(db, true);
        }
        if matches!(s.state.as_str(), "Completed" | "Finalizing") {
            let exists = s.path.try_exists().map_err(disk("inspect final"))?;
            // A surviving partial means the move did not consume our file.
            // Even an identical destination could belong to another job.
            if exists
                && s.state == "Finalizing"
                && let Some(p) = &s.part
                && p.try_exists().map_err(disk("inspect pending move"))?
            {
                return Ok(());
            }
            if exists && let Some(_verified) = verified_file(&s.path, &s)? {
                return if s.state == "Completed" {
                    Ok(())
                } else {
                    self.complete(db)
                };
            }
            if !exists
                && s.state == "Finalizing"
                && let Some(p) = s.part.as_ref()
                && let Some(verified) = verified_file(p, &s)?
            {
                // A crash between the intent and the writer's own mark leaves
                // an unmarked partial; mark it before it becomes visible.
                if let Err(e) = shared_types::zone::mark_downloaded(p, None) {
                    tracing::warn!(error = %e, "could not mark the recovered download as from the Internet");
                }
                let mut tmp = tempfile::TempPath::try_from_path(p).map_err(disk("recover path"))?;
                tmp.disable_cleanup(true);
                tmp.persist_noclobber(&s.path)
                    .map_err(|e| disk("recover publication")(e.error))?;
                let key = file_key(&verified)?;
                if key.is_none() || path_key(&s.path)? != key {
                    return Err(Error::Storage("recovered file replaced"));
                }
                return self.complete(db);
            }
            if exists && s.state == "Finalizing" {
                return Ok(());
            }
            let tx = db.transaction().db()?;
            clear(&tx, self.id)?;
            tx.execute(
                "UPDATE tasks SET state='Failed',digest=NULL WHERE id=?",
                [self.id],
            )
            .db()?;
            return tx.commit().db();
        }
        if s.state == "Cancelled" {
            return Ok(());
        }
        let key = s.part.as_deref().map(path_key).transpose()?.flatten();
        let mut owned = key.is_some() && key == s.file_key;
        let mut damaged = false;
        if let Some(p) = &s.part
            && key.is_some()
            && (owned || s.file_key.is_none())
            && s.written > 0
            && s.resource.is_some()
        {
            let mut file = open_part(p)?;
            damaged = file_key(&file)? != key
                || self
                    .restore(db, &s, &mut file, &CancellationToken::new())?
                    .0
                    .is_empty();
            // A v1 record can adopt a single-link file only after proof of its bytes.
            owned |= !damaged;
        }
        if (!owned && (s.part.is_some() || s.written > 0))
            || damaged
            || s.state == "Running"
            || (owned && s.file_key.is_none())
        {
            let tx = db.transaction().db()?;
            if !owned || damaged {
                clear(&tx, self.id)?;
            }
            tx.execute(
                "UPDATE tasks SET state=CASE WHEN state='Running' THEN 'Paused' ELSE state END,
                part=CASE WHEN ? THEN part ELSE NULL END,file_key=? WHERE id=?",
                params![owned, if owned { key } else { None }, self.id],
            )
            .db()?;
            tx.commit().db()?;
        }
        Ok(())
    }

    // Rebuild incremental hashes from actual disk bytes, never from file length.
    fn restore(
        &self,
        db: &Connection,
        s: &Saved,
        file: &mut File,
        cancel: &CancellationToken,
    ) -> Result<(Vec<Span>, Vec<Sha256>)> {
        let empty = || Ok((Vec::new(), Vec::new()));
        let size = file.metadata().map_err(disk("inspect checkpoint"))?.len();
        let mut q = db
            .prepare("SELECT start,stop,cursor,digest FROM segments WHERE task=? ORDER BY start")
            .db()?;
        let mut rows = q.query([self.id]).db()?;
        let (mut spans, mut digests) = (Vec::new(), Vec::new());
        let (mut boundary, mut total) = (0, 0);
        while let Some(row) = rows.next().db()? {
            let start: u64 = row.get(0).db()?;
            let stop: u64 = row.get(1).db()?;
            let cursor: u64 = row.get(2).db()?;
            let digest: [u8; 32] = row.get(3).db()?;
            if start != boundary
                || !(start..=stop).contains(&cursor)
                || (cursor > start && cursor > size)
                || spans.len() >= usize::from(DownloadConfig::MAX_WORKERS) + 255
            {
                return empty();
            }
            spans.push((DownloadSegment::new(start, stop)?, cursor));
            digests.push(digest);
            total += cursor - start;
            boundary = stop;
        }
        // End the WAL read transaction before scanning potentially large files.
        drop(rows);
        drop(q);
        if Some(boundary) != s.total || total != s.written || size > boundary {
            return empty();
        }
        let mut hashes = Vec::with_capacity(spans.len());
        for ((span, cursor), digest) in spans.iter().zip(digests) {
            let hash = hash_region(file, span.start(), cursor - span.start(), cancel)?;
            if <[u8; 32]>::from(hash.clone().finalize()) != digest {
                return empty();
            }
            hashes.push(hash);
        }
        Ok((spans, hashes))
    }

    pub(super) async fn prepare(
        self,
        meta: Metadata,
        ranges: bool,
        get_validators: bool,
        expected: Option<[u8; 32]>,
        cancel: CancellationToken,
    ) -> Result<Journal> {
        blocking(move || {
            let mut db = self.store.connect()?;
            let s = self.saved(&db)?;
            super::validate_path(s.path.clone())?;
            let mismatch: bool = db
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM reservations WHERE task=? AND
                 (url!=? OR (tag IS NOT NULL AND (NOT ? OR tag IS NOT ? OR size IS NOT ?))))",
                    params![
                        self.id,
                        meta.final_url.as_str(),
                        get_validators,
                        meta.etag,
                        meta.length
                    ],
                    |r| r.get(0),
                )
                .db()?;
            if mismatch {
                return Err(Error::InvalidResponse("reserved representation changed"));
            }
            let mut key = meta.final_url.clone();
            if expected.is_some() {
                key.set_query(None);
            }
            let resource =
                ranges.then(|| <[u8; 32]>::from(Sha256::digest(key.as_str().as_bytes())));
            let mut part = match &s.part {
                Some(p) if s.file_key.is_some() && path_key(p)? == s.file_key => {
                    let file = open_part(p)?;
                    if file_key(&file)? != s.file_key {
                        return Err(Error::Storage("partial replaced"));
                    }
                    let mut path =
                        tempfile::TempPath::try_from_path(p).map_err(disk("restore path"))?;
                    path.disable_cleanup(true);
                    NamedTempFile::from_parts(file, path)
                }
                _ => {
                    let parent = s.path.parent().ok_or(Error::InvalidDestination)?;
                    super::io::partial(parent).map_err(disk("create durable partial"))?
                }
            };
            let key = file_key(part.as_file())?.ok_or(Error::Storage("unsafe partial"))?;
            let reusable = ranges
                && Some(&key) == s.file_key.as_ref()
                && resource == s.resource
                && s.etag == meta.etag
                && s.modified == meta.last_modified
                && s.total == meta.length
                && s.written > 0;
            let (spans, hashes) = if reusable {
                self.restore(&db, &s, part.as_file_mut(), &cancel)?
            } else {
                (vec![], vec![])
            };
            if spans.is_empty() {
                let tx = db.transaction().db()?;
                clear(&tx, self.id)?;
                tx.execute(
                    "UPDATE tasks SET part=?,file_key=?,resource=?,etag=?,modified=?,
                       total=?,digest=NULL WHERE id=?",
                    params![
                        part.path().to_str().ok_or(Error::InvalidDestination)?,
                        key,
                        resource,
                        meta.etag,
                        meta.last_modified,
                        meta.length,
                        self.id
                    ],
                )
                .db()?;
                tx.commit().db()?;
                part.disable_cleanup(true);
                part.as_file().set_len(0).map_err(disk("reset partial"))?;
                part.rewind().map_err(disk("rewind partial"))?;
            }
            let last = if spans.is_empty() { 0 } else { s.written };
            Ok(Journal {
                key,
                job: self,
                db,
                part: Some(part),
                spans,
                hashes,
                last,
                when: Instant::now(),
            })
        })
        .await
    }
}
fn open_part(path: &Path) -> Result<File> {
    let info = fs::symlink_metadata(path).map_err(disk("inspect partial"))?;
    if !info.is_file() {
        return Err(Error::Storage("invalid partial file"));
    }
    let mut opts = File::options();
    opts.read(true).write(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.share_mode(4);
    }
    opts.open(path).map_err(disk("open partial"))
}

pub(super) struct Journal {
    key: String,
    job: Job,
    db: Connection,
    pub part: Option<NamedTempFile>,
    pub spans: Vec<Span>,
    hashes: Vec<Sha256>,
    last: u64,
    when: Instant,
}
impl Journal {
    pub fn check_path(&self, path: &Path) -> Result<()> {
        if path_key(path)?.as_ref() != Some(&self.key) {
            return Err(Error::Storage("managed file replaced"));
        }
        Ok(())
    }
    pub fn record(&mut self, index: usize, block: &[u8], spans: &[Span]) {
        if !spans.is_empty() {
            self.hashes.resize_with(spans.len(), Sha256::new);
            self.hashes[index].update(block);
        }
    }
    pub fn restart(&mut self) -> Result<()> {
        let tx = self.db.transaction().db()?;
        clear(&tx, self.job.id)?;
        tx.execute("UPDATE tasks SET resource=NULL WHERE id=?", [self.job.id])
            .db()?;
        tx.commit().db()?;
        self.hashes.clear();
        self.last = 0;
        Ok(())
    }
    pub fn save(&mut self, file: &File, spans: &[Span], written: u64, force: bool) -> Result<()> {
        if written == self.last
            || (!force
                && written - self.last < 4 * 1024 * 1024
                && self.when.elapsed() < Duration::from_secs(2))
        {
            return Ok(());
        }
        file.sync_all().map_err(disk("sync checkpoint"))?;
        self.hashes.resize_with(spans.len(), Sha256::new);
        let id = self.job.id;
        let tx = self.db.transaction().db()?;
        tx.execute("DELETE FROM segments WHERE task=?", [id]).db()?;
        {
            let mut insert = tx.prepare("INSERT INTO segments VALUES(?,?,?,?,?)").db()?;
            for ((span, cursor), hash) in spans.iter().zip(&self.hashes) {
                insert
                    .execute(params![
                        id,
                        span.start(),
                        span.end(),
                        cursor,
                        <[u8; 32]>::from(hash.clone().finalize())
                    ])
                    .db()?;
            }
        }
        #[cfg(test)]
        if self.last > 0 {
            fault("checkpoint");
        }
        checkpoint(&tx, id, written)?;
        tx.commit().db()?;
        self.last = written;
        self.when = Instant::now();
        #[cfg(test)]
        fault("download");
        Ok(())
    }
    pub fn intent(&mut self, digest: [u8; 32], written: u64) -> Result<()> {
        let tx = self.db.transaction().db()?;
        checkpoint(&tx, self.job.id, written)?;
        tx.execute("DELETE FROM segments WHERE task=?", [self.job.id])
            .db()?;
        tx.execute(
            "UPDATE tasks SET state='Finalizing',digest=?,total=? WHERE id=?",
            params![digest, written, self.job.id],
        )
        .db()?;
        tx.commit().db()?;
        #[cfg(test)]
        fault("intent");
        Ok(())
    }
    pub fn complete(&self) -> Result<()> {
        #[cfg(test)]
        fault("renamed");
        self.job.complete(&self.db)
    }
}
fn checkpoint(db: &Connection, id: u64, written: u64) -> Result<()> {
    db.execute("INSERT INTO checkpoints(task,written,generation) VALUES(?,?,1)
        ON CONFLICT(task) DO UPDATE SET written=excluded.written,generation=generation+1,saved=unixepoch()",
        params![id,written]).db()?;
    Ok(())
}

#[cfg(test)]
fn fault(point: &str) {
    if std::env::var("VDM_CRASH_POINT").as_deref() == Ok(point)
        && let Some(marker) = std::env::var_os("VDM_CRASH_MARKER")
    {
        fs::write(marker, point).unwrap();
        std::thread::sleep(Duration::from_secs(30));
        panic!("parent did not terminate child")
    }
}

#[cfg(all(test, windows))]
mod tests;
