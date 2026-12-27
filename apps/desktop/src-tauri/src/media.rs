//! Desktop ownership of media jobs: durable records, a bounded run queue and
//! snapshots in the same shape as file downloads. Independent of Tauri so it
//! can be tested headless.
use crate::manager::{DownloadSnapshot, SpeedPoint};
use download_engine::SegmentProgress;
use media_engine::{
    Catalog, MediaError, Selection,
    fetch::Fetcher,
    job::{self, Options, Plan, Progress, Stage},
    redact,
    tools::Tools,
};
use rusqlite::{Connection, params};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::{Mutex, Notify, Semaphore, watch};
use tokio_util::sync::CancellationToken;
use url::Url;

/// Media jobs that may download at the same time.
const SLOTS: usize = 2;
/// Segments fetched in parallel within one job.
const SEGMENT_CONCURRENCY: usize = 4;
const HISTORY: usize = 120;

#[derive(Clone)]
struct Row {
    id: u64,
    request: Option<String>,
    manifest: String,
    selection: Selection,
    title: String,
    label: String,
    work: PathBuf,
    dest: PathBuf,
    state: String,
    output: Option<String>,
    error: Option<String>,
    created: i64,
    updated: i64,
    bytes: u64,
    done: u64,
    total: u64,
}

struct Job {
    row: Row,
    cancel: Option<CancellationToken>,
    progress: Option<watch::Receiver<Progress>>,
    pausing: bool,
    started: Option<Instant>,
    sample: Option<(Instant, u64)>,
    bps: Option<f64>,
    history: Vec<SpeedPoint>,
    /// Site cookies per plan track. Memory only: after a restart a job
    /// that needs them fails with the server's status and must be re-added.
    auth: Vec<Option<Arc<media_engine::fetch::Auth>>>,
}

struct Shared {
    db: PathBuf,
    jobs: Mutex<HashMap<u64, Job>>,
    slots: Arc<Semaphore>,
    changed: Notify,
    fetcher: Fetcher,
    /// Request keys being planned, so a retried request cannot create a
    /// second job (and an orphaned work directory) while the first plans.
    adding: std::sync::Mutex<std::collections::HashSet<String>>,
    /// Identified page tracks, so `addMedia` need not read them again.
    probes: media_engine::tracks::ProbeCache,
}

/// Removes its key from `adding` when the add finishes or is dropped.
struct Adding<'a>(&'a Shared, Option<String>);
impl Drop for Adding<'_> {
    fn drop(&mut self) {
        if let Some(k) = self.1.take() {
            self.0
                .adding
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&k);
        }
    }
}

#[derive(Clone)]
pub struct MediaJobs(Arc<Shared>);

/// Searching PATH touches the disk, so it runs off the async workers.
async fn locate(dir: Option<PathBuf>) -> Result<Tools, MediaError> {
    tokio::task::spawn_blocking(move || Tools::locate(dir.as_deref()))
        .await
        .map_err(|_| MediaError::Cancelled)?
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
fn db_err(e: rusqlite::Error) -> String {
    format!("media store: {e}")
}

/// A readable quality label from the chosen streams.
pub fn label(catalog: &Catalog, s: &Selection) -> String {
    let Ok(chosen) = catalog.select(s) else {
        return "media".into();
    };
    if s.audio_only || chosen.iter().all(|c| c.kind == media_engine::Kind::Audio) {
        return "audio".into();
    }
    chosen
        .iter()
        .find_map(|c| c.height.map(|h| format!("{h}p")))
        .or_else(|| {
            chosen
                .first()?
                .bandwidth
                .map(|b| format!("{} kbps", b / 1000))
        })
        .unwrap_or_else(|| "video".into())
}

impl MediaJobs {
    pub async fn open(db: PathBuf) -> Result<Self, String> {
        let path = db.clone();
        let rows = tokio::task::spawn_blocking(move || -> Result<Vec<Row>, String> {
            let c = Connection::open(&path).map_err(db_err)?;
            c.execute_batch(
                "PRAGMA journal_mode=WAL;
                 CREATE TABLE IF NOT EXISTS media(
                  id INTEGER PRIMARY KEY CHECK(id>0), request TEXT UNIQUE, manifest TEXT NOT NULL,
                  selection TEXT NOT NULL, title TEXT NOT NULL, label TEXT NOT NULL, work TEXT NOT NULL,
                  dest TEXT NOT NULL, state TEXT NOT NULL, output TEXT, error TEXT,
                  created INTEGER NOT NULL, updated INTEGER NOT NULL,
                  bytes INTEGER NOT NULL DEFAULT 0, done INTEGER NOT NULL DEFAULT 0, total INTEGER NOT NULL DEFAULT 0) STRICT;
                 -- A run interrupted by exit or a crash resumes only on request.
                 UPDATE media SET state='Paused' WHERE state IN ('Queued','Downloading','Verifying','Pausing');",
            )
            .map_err(db_err)?;
            let mut stmt = c
                .prepare("SELECT id,request,manifest,selection,title,label,work,dest,state,output,error,created,updated,bytes,done,total FROM media")
                .map_err(db_err)?;
            let rows = stmt
                .query_map([], |r| {
                    let sel: String = r.get(3)?;
                    Ok(Row {
                        id: r.get(0)?,
                        request: r.get(1)?,
                        manifest: r.get(2)?,
                        selection: serde_json::from_str(&sel).unwrap_or_default(),
                        title: r.get(4)?,
                        label: r.get(5)?,
                        work: PathBuf::from(r.get::<_, String>(6)?),
                        dest: PathBuf::from(r.get::<_, String>(7)?),
                        state: r.get(8)?,
                        output: r.get(9)?,
                        error: r.get(10)?,
                        created: r.get(11)?,
                        updated: r.get(12)?,
                        bytes: r.get(13)?,
                        done: r.get(14)?,
                        total: r.get(15)?,
                    })
                })
                .map_err(db_err)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(db_err)?;
            Ok(rows)
        })
        .await
        .map_err(|_| "media store task failed".to_string())??;
        let jobs = rows
            .into_iter()
            .map(|row| {
                (
                    row.id,
                    Job {
                        row,
                        cancel: None,
                        progress: None,
                        pausing: false,
                        started: None,
                        sample: None,
                        bps: None,
                        history: vec![],
                        auth: vec![],
                    },
                )
            })
            .collect();
        Ok(Self(Arc::new(Shared {
            db,
            jobs: Mutex::new(jobs),
            slots: Arc::new(Semaphore::new(SLOTS)),
            changed: Notify::new(),
            fetcher: Fetcher::new(5).map_err(|e| e.to_string())?,
            probes: Default::default(),
            adding: Default::default(),
        })))
    }

    /// Wakes when a job changes state.
    pub async fn changed(&self) {
        self.0.changed.notified().await
    }
    fn notify(&self) {
        // notify_one stores a permit when nobody is waiting, so a change made
        // while the listener is busy emitting is not lost.
        self.0.changed.notify_one();
    }

    pub async fn max_id(&self) -> u64 {
        self.0.jobs.lock().await.keys().copied().max().unwrap_or(0)
    }
    pub async fn owns(&self, id: u64) -> bool {
        self.0.jobs.lock().await.contains_key(&id)
    }
    /// Jobs that are running now.
    pub async fn running_ids(&self) -> Vec<u64> {
        let mut ids: Vec<u64> = self
            .0
            .jobs
            .lock()
            .await
            .iter()
            .filter(|(_, j)| j.cancel.is_some())
            .map(|(id, _)| *id)
            .collect();
        ids.sort_unstable();
        ids
    }
    pub async fn running(&self) -> usize {
        self.0
            .jobs
            .lock()
            .await
            .values()
            .filter(|j| j.cancel.is_some())
            .count()
    }
    pub async fn task_for(&self, request: &str) -> Option<u64> {
        self.0
            .jobs
            .lock()
            .await
            .values()
            .find(|j| j.row.request.as_deref() == Some(request))
            .map(|j| j.row.id)
    }

    async fn persist(&self, row: Row) -> Result<(), String> {
        let db = self.0.db.clone();
        tokio::task::spawn_blocking(move || {
            let c = Connection::open(db).map_err(db_err)?;
            c.busy_timeout(std::time::Duration::from_secs(2)).map_err(db_err)?;
            c.execute(
                "INSERT INTO media(id,request,manifest,selection,title,label,work,dest,state,output,error,created,updated,bytes,done,total)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)
                 ON CONFLICT(id) DO UPDATE SET state=?9,output=?10,error=?11,updated=?13,bytes=?14,done=?15,total=?16",
                params![
                    row.id,
                    row.request,
                    row.manifest,
                    serde_json::to_string(&row.selection).unwrap_or_default(),
                    row.title,
                    row.label,
                    row.work.to_string_lossy(),
                    row.dest.to_string_lossy(),
                    row.state,
                    row.output,
                    row.error,
                    row.created,
                    row.updated,
                    row.bytes,
                    row.done,
                    row.total
                ],
            )
            .map_err(db_err)
            .map(drop)
        })
        .await
        .map_err(|_| "media store task failed".to_string())?
    }

    async fn update(&self, id: u64, f: impl FnOnce(&mut Job)) -> Option<Row> {
        let row = {
            let mut jobs = self.0.jobs.lock().await;
            let job = jobs.get_mut(&id)?;
            f(job);
            job.row.updated = now();
            job.row.clone()
        };
        if let Err(e) = self.persist(row.clone()).await {
            tracing::error!(error = %e, "media state was not persisted");
        }
        self.notify();
        Some(row)
    }

    pub async fn inspect(
        &self,
        url: &Url,
        cancel: &CancellationToken,
    ) -> Result<Catalog, MediaError> {
        job::inspect(&self.0.fetcher, url, cancel).await
    }

    /// Identify script-fetched files of a page.
    pub async fn inspect_tracks(
        &self,
        refs: &[media_engine::tracks::TrackRef],
        tools: Option<&Path>,
        budget: std::time::Duration,
        cancel: &CancellationToken,
    ) -> Result<Catalog, MediaError> {
        let tools = locate(tools.map(Path::to_path_buf)).await?;
        media_engine::tracks::inspect(
            &self.0.fetcher,
            &tools,
            refs,
            &self.0.probes,
            budget,
            cancel,
        )
        .await
    }

    /// Resolve and record a new job, then queue it. A repeated `request`
    /// returns the job created the first time.
    #[allow(clippy::too_many_arguments)]
    pub async fn add(
        &self,
        id: u64,
        request: Option<String>,
        url: &Url,
        catalog: &Catalog,
        selection: Selection,
        title: &str,
        dest: &Path,
        tools: Option<&Path>,
        cancel: &CancellationToken,
    ) -> Result<u64, MediaError> {
        if let Some(r) = &request
            && let Some(existing) = self.task_for(r).await
        {
            return Ok(existing);
        }
        let _guard = self.claim(request.clone())?;
        locate(tools.map(Path::to_path_buf)).await?;
        let plan = job::plan(&self.0.fetcher, catalog, &selection, cancel).await?;
        let auth: Vec<_> = plan.tracks.iter().map(|t| t.auth.clone()).collect();
        let work = dest.join(".dkm-media").join(id.to_string());
        let created = async {
            tokio::fs::create_dir_all(&work)
                .await
                .map_err(|e| MediaError::Io(e.kind().to_string()))?;
            plan.save(&work).await
        };
        if let Err(e) = created.await {
            let _ = tokio::fs::remove_dir_all(&work).await;
            return Err(e);
        }
        let t = now();
        let row = Row {
            id,
            request,
            manifest: url.to_string(),
            label: label(catalog, &selection),
            selection,
            title: job::safe_stem(title),
            work,
            dest: dest.to_owned(),
            state: "Queued".into(),
            output: None,
            error: None,
            created: t,
            updated: t,
            bytes: 0,
            done: 0,
            total: plan.segment_count(),
        };
        if let Err(e) = self.persist(row.clone()).await {
            let _ = tokio::fs::remove_dir_all(&row.work).await;
            return Err(MediaError::Io(e));
        }
        self.0.jobs.lock().await.insert(
            id,
            Job {
                row,
                cancel: None,
                progress: None,
                pausing: false,
                started: None,
                sample: None,
                bps: None,
                history: vec![],
                auth,
            },
        );
        self.start(id, tools.map(Path::to_path_buf)).await;
        Ok(id)
    }

    fn claim(&self, request: Option<String>) -> Result<Adding<'_>, MediaError> {
        if let Some(k) = &request
            && !self
                .0
                .adding
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(k.clone())
        {
            return Err(MediaError::Busy);
        }
        Ok(Adding(&self.0, request))
    }

    async fn start(&self, id: u64, tools: Option<PathBuf>) {
        let cancel = CancellationToken::new();
        let (tx, rx) = watch::channel(Progress {
            stage: Stage::Downloading,
            done: 0,
            total: 0,
            bytes: 0,
        });
        let Some(row) = self
            .update(id, |j| {
                j.cancel = Some(cancel.clone());
                j.progress = Some(rx);
                j.pausing = false;
                j.row.state = "Queued".into();
                j.row.error = None;
            })
            .await
        else {
            return;
        };
        let me = self.clone();
        tokio::spawn(async move {
            let result = me.execute(&row, tools.as_deref(), &tx, &cancel).await;
            me.settle(id, result).await;
        });
    }

    async fn execute(
        &self,
        row: &Row,
        tools: Option<&Path>,
        tx: &watch::Sender<Progress>,
        cancel: &CancellationToken,
    ) -> Result<PathBuf, MediaError> {
        let _slot = tokio::select! {
            _ = cancel.cancelled() => return Err(MediaError::Cancelled),
            s = self.0.slots.clone().acquire_owned() => s.map_err(|_| MediaError::Cancelled)?,
        };
        let tools = locate(tools.map(Path::to_path_buf)).await?;
        let mut plan = Plan::load(&row.work).await?;
        let auth = self
            .0
            .jobs
            .lock()
            .await
            .get(&row.id)
            .map(|j| j.auth.clone())
            .unwrap_or_default();
        for (track, auth) in plan.tracks.iter_mut().zip(auth) {
            track.auth = auth;
        }
        self.update(row.id, |j| {
            j.row.state = "Downloading".into();
            j.started = Some(Instant::now());
        })
        .await;
        let opts = Options {
            concurrency: SEGMENT_CONCURRENCY,
            ..Default::default()
        };
        job::run(
            &self.0.fetcher,
            &tools,
            &plan,
            &row.work,
            &row.dest,
            &row.title,
            &opts,
            tx,
            cancel,
        )
        .await
    }

    async fn settle(&self, id: u64, result: Result<PathBuf, MediaError>) {
        let mut discard = None;
        self.update(id, |j| {
            if let Some(rx) = &j.progress {
                let p = rx.borrow().clone();
                (j.row.bytes, j.row.done, j.row.total) = (p.bytes, p.done, p.total.max(j.row.total));
            }
            j.cancel = None;
            j.progress = None;
            j.bps = None;
            j.row.state = match &result {
                Ok(path) => {
                    j.row.output = Some(path.to_string_lossy().into_owned());
                    "Completed"
                }
                Err(MediaError::Cancelled) if j.pausing => "Paused",
                Err(MediaError::Cancelled) => {
                    discard = Some(j.row.work.clone());
                    "Cancelled"
                }
                Err(e) => {
                    tracing::warn!(id, source = %redact(&j.row.manifest), error = %e, "media download failed");
                    j.row.error = Some(e.to_string());
                    "Failed"
                }
            }
            .into();
            j.pausing = false;
        })
        .await;
        if let Some(work) = discard {
            let _ = tokio::fs::remove_dir_all(&work).await;
        }
        // Drop the shared `.dkm-media` folder once no job uses it; this
        // fails harmlessly while other work folders remain.
        if let Some(row) = self.0.jobs.lock().await.get(&id).map(|j| j.row.clone())
            && let Some(parent) = row.work.parent()
        {
            let _ = tokio::fs::remove_dir(parent).await;
        }
    }

    pub async fn pause(&self, id: u64) -> Result<(), String> {
        let mut jobs = self.0.jobs.lock().await;
        let job = jobs.get_mut(&id).ok_or("Download not found")?;
        if let Some(c) = &job.cancel {
            job.pausing = true;
            job.row.state = "Pausing".into();
            c.cancel();
        }
        drop(jobs);
        self.notify();
        Ok(())
    }

    pub async fn resume(&self, id: u64, tools: Option<PathBuf>) -> Result<(), String> {
        {
            let jobs = self.0.jobs.lock().await;
            let job = jobs.get(&id).ok_or("Download not found")?;
            if job.cancel.is_some() {
                return Err("Download is already active".into());
            }
            if !matches!(job.row.state.as_str(), "Paused" | "Failed") {
                return Err("Only paused or failed media can be resumed".into());
            }
        }
        self.start(id, tools).await;
        Ok(())
    }

    pub async fn cancel(&self, id: u64) -> Result<(), String> {
        let work = {
            let mut jobs = self.0.jobs.lock().await;
            let job = jobs.get_mut(&id).ok_or("Download not found")?;
            if let Some(c) = &job.cancel {
                job.pausing = false;
                c.cancel();
                return Ok(());
            }
            if job.row.state == "Completed" {
                return Err("Completed media cannot be cancelled".into());
            }
            job.row.work.clone()
        };
        self.update(id, |j| j.row.state = "Cancelled".into()).await;
        let _ = tokio::fs::remove_dir_all(work).await;
        Ok(())
    }

    pub async fn remove(&self, id: u64) -> Result<(), String> {
        {
            let jobs = self.0.jobs.lock().await;
            let job = jobs.get(&id).ok_or("Download not found")?;
            if job.cancel.is_some()
                || !matches!(job.row.state.as_str(), "Completed" | "Cancelled" | "Failed")
            {
                return Err("Only completed, failed, or cancelled downloads can be removed".into());
            }
        }
        let db = self.0.db.clone();
        tokio::task::spawn_blocking(move || {
            Connection::open(db)
                .and_then(|c| c.execute("DELETE FROM media WHERE id=?", [id]))
                .map_err(db_err)
        })
        .await
        .map_err(|_| "media store task failed".to_string())??;
        if let Some(job) = self.0.jobs.lock().await.remove(&id)
            && job.row.state == "Failed"
        {
            let _ = tokio::fs::remove_dir_all(job.row.work).await;
        }
        self.notify();
        Ok(())
    }

    /// Forget completed jobs; their output file stays.
    pub async fn clear_completed(&self) -> usize {
        let ids: Vec<u64> = self
            .0
            .jobs
            .lock()
            .await
            .values()
            .filter(|j| j.cancel.is_none() && j.row.state == "Completed")
            .map(|j| j.row.id)
            .collect();
        let mut n = 0;
        for id in ids {
            n += usize::from(self.remove(id).await.is_ok());
        }
        n
    }

    pub async fn resume_all(&self, tools: Option<PathBuf>) {
        let mut ids: Vec<u64> = self
            .0
            .jobs
            .lock()
            .await
            .values()
            .filter(|j| j.cancel.is_none() && matches!(j.row.state.as_str(), "Paused" | "Failed"))
            .map(|j| j.row.id)
            .collect();
        ids.sort();
        for id in ids {
            let _ = self.resume(id, tools.clone()).await;
        }
    }

    pub async fn pause_all(&self) {
        let ids: Vec<u64> = self
            .0
            .jobs
            .lock()
            .await
            .iter()
            .filter(|(_, j)| j.cancel.is_some())
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            let _ = self.pause(id).await;
        }
    }

    fn snapshot(job: &Job) -> DownloadSnapshot {
        let r = &job.row;
        let (stage, done, total, bytes) = match &job.progress {
            Some(rx) => {
                let p = rx.borrow();
                (Some(p.stage), p.done, p.total.max(r.total), p.bytes)
            }
            None => (None, r.done, r.total, r.bytes),
        };
        let state = match (r.state.as_str(), stage) {
            ("Downloading", Some(Stage::Merging | Stage::Verifying | Stage::Completed)) => {
                "Verifying"
            }
            (s, _) => s,
        };
        let file_name = r
            .output
            .as_deref()
            .and_then(|o| Path::new(o).file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| format!("{} [{}]", r.title, r.label));
        DownloadSnapshot {
            id: r.id,
            file_name,
            destination: r
                .output
                .clone()
                .unwrap_or_else(|| r.dest.to_string_lossy().into_owned()),
            source_redacted: Some(redact(&r.manifest)),
            state: state.into(),
            written: bytes,
            total: None,
            current_bps: job.bps,
            avg_bps: job
                .started
                .map(|s| bytes as f64 / s.elapsed().as_secs_f64().max(0.001)),
            eta_seconds: None,
            elapsed_ms: job
                .started
                .map(|s| s.elapsed().as_millis() as u64)
                .unwrap_or(0),
            active_workers: if job.cancel.is_some() && state == "Downloading" {
                SEGMENT_CONCURRENCY as u16
            } else {
                0
            },
            worker_limit: SEGMENT_CONCURRENCY as u16,
            max_workers: SEGMENT_CONCURRENCY as u16,
            retries: 0,
            retry_budget: 5,
            retry_rate: 0.0,
            needs_url: false,
            error: r.error.clone(),
            sha256: None,
            // One bar measured in segments rather than bytes.
            segments: if total > 0 {
                vec![SegmentProgress {
                    start: 0,
                    end: total,
                    written: done,
                }]
            } else {
                vec![]
            },
            speed_history: job.history.clone(),
            queue_position: None,
            created_at: r.created,
            updated_at: r.updated,
        }
    }

    pub async fn snapshots(&self) -> Vec<DownloadSnapshot> {
        self.0
            .jobs
            .lock()
            .await
            .values()
            .map(Self::snapshot)
            .collect()
    }
    pub async fn get(&self, id: u64) -> Option<DownloadSnapshot> {
        self.0.jobs.lock().await.get(&id).map(Self::snapshot)
    }

    /// Sample measured throughput for running jobs and return their snapshots.
    pub async fn tick(&self, ts_ms: u64) -> Vec<DownloadSnapshot> {
        let mut jobs = self.0.jobs.lock().await;
        let mut out = vec![];
        for job in jobs.values_mut().filter(|j| j.cancel.is_some()) {
            let bytes = job
                .progress
                .as_ref()
                .map(|rx| rx.borrow().bytes)
                .unwrap_or(0);
            let t = Instant::now();
            if let Some((at, before)) = job.sample {
                let dt = t.duration_since(at).as_secs_f64();
                if dt > 0.0 {
                    job.bps = Some(bytes.saturating_sub(before) as f64 / dt);
                }
            }
            job.sample = Some((t, bytes));
            job.history.push(SpeedPoint {
                ts_ms,
                bps: job.bps.unwrap_or(0.0),
            });
            if job.history.len() > HISTORY {
                job.history.remove(0);
            }
            out.push(Self::snapshot(job));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use media_engine::{Choice, Kind, Protocol, Source, Track};

    fn catalog() -> Catalog {
        let c = |id: &str, kind, height| Choice {
            id: id.into(),
            kind,
            bandwidth: Some(1_000_000),
            width: None,
            height,
            codecs: None,
            mime: None,
            language: None,
            name: None,
            audio_group: None,
            group: None,
            default: false,
            duration: None,
            source: Source::Track(Track {
                kind,
                init: None,
                segments: vec![],
                duration: None,
                auth: None,
            }),
        };
        Catalog {
            protocol: Protocol::Dash,
            duration: None,
            choices: vec![c("v", Kind::Video, Some(720)), c("a", Kind::Audio, None)],
        }
    }

    #[test]
    fn labels_describe_the_selection() {
        let c = catalog();
        assert_eq!(
            label(
                &c,
                &Selection {
                    video: Some("v".into()),
                    ..Default::default()
                }
            ),
            "720p"
        );
        assert_eq!(
            label(
                &c,
                &Selection {
                    audio: Some("a".into()),
                    ..Default::default()
                }
            ),
            "audio"
        );
        assert_eq!(label(&c, &Selection::default()), "media");
    }

    #[tokio::test]
    async fn a_change_while_nobody_listens_is_not_lost() {
        let dir = tempfile::tempdir().unwrap();
        let jobs = MediaJobs::open(dir.path().join("m.sqlite")).await.unwrap();
        jobs.notify();
        tokio::time::timeout(std::time::Duration::from_secs(1), jobs.changed())
            .await
            .expect("the stored permit wakes the next listener");
    }

    #[tokio::test]
    async fn a_request_being_planned_cannot_be_added_twice() {
        let dir = tempfile::tempdir().unwrap();
        let jobs = MediaJobs::open(dir.path().join("m.sqlite")).await.unwrap();
        let first = jobs.claim(Some("o/r".into())).unwrap();
        assert!(matches!(
            jobs.claim(Some("o/r".into())),
            Err(MediaError::Busy)
        ));
        assert!(jobs.claim(Some("o/other".into())).is_ok());
        drop(first);
        assert!(jobs.claim(Some("o/r".into())).is_ok(), "released on drop");
    }

    #[tokio::test]
    async fn interrupted_jobs_reopen_paused_and_records_survive() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("media.sqlite");
        let jobs = MediaJobs::open(db.clone()).await.unwrap();
        let row = Row {
            id: 7,
            request: Some("origin/req".into()),
            manifest: "https://h/m.m3u8?token=secret".into(),
            selection: Selection {
                video: Some("v".into()),
                ..Default::default()
            },
            title: "clip".into(),
            label: "720p".into(),
            work: dir.path().join("w"),
            dest: dir.path().into(),
            state: "Downloading".into(),
            output: None,
            error: None,
            created: 1,
            updated: 1,
            bytes: 10,
            done: 1,
            total: 4,
        };
        jobs.persist(row).await.unwrap();
        let reopened = MediaJobs::open(db).await.unwrap();
        assert_eq!(reopened.max_id().await, 7);
        assert_eq!(reopened.task_for("origin/req").await, Some(7));
        let s = reopened.get(7).await.unwrap();
        assert_eq!(s.state, "Paused");
        assert_eq!(s.source_redacted.as_deref(), Some("https://h/m.m3u8?…"));
        assert_eq!(
            s.segments,
            vec![SegmentProgress {
                start: 0,
                end: 4,
                written: 1
            }]
        );
        assert!(
            reopened.remove(7).await.is_err(),
            "paused jobs are not removable"
        );
        reopened.cancel(7).await.unwrap();
        assert_eq!(reopened.get(7).await.unwrap().state, "Cancelled");
        reopened.remove(7).await.unwrap();
        assert!(!reopened.owns(7).await);
    }
}
