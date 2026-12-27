//! Resolve a selection into a plan and run it to a verified output file.
use crate::{
    Catalog, Kind, MediaError, Protocol, Result, Segment, Selection, Source, Track,
    fetch::{Auth, Fetcher},
    tools::{Container, Tools},
};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{sync::watch, task::JoinSet};
use tokio_util::sync::CancellationToken;
use url::Url;

const PLAN_FILE: &str = "plan.json";
pub const MAX_CONCURRENCY: usize = 16;

/// Everything needed to download and assemble one item, persisted in the
/// work directory so that a paused job resumes without the browser.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub tracks: Vec<Track>,
    pub audio_only: bool,
    pub duration: Option<f64>,
}
impl Plan {
    pub fn segment_count(&self) -> u64 {
        self.tracks
            .iter()
            .map(|t| t.segments.len() as u64 + u64::from(t.init.is_some()))
            .sum()
    }
    pub fn has_video(&self) -> bool {
        !self.audio_only && self.tracks.iter().any(|t| t.kind != Kind::Audio)
    }
    pub fn has_audio(&self) -> bool {
        self.audio_only || self.tracks.iter().any(|t| t.kind == Kind::Audio)
    }
    pub async fn save(&self, work: &Path) -> Result<()> {
        let data = serde_json::to_vec(self).map_err(|e| MediaError::Io(e.to_string()))?;
        let tmp = work.join("plan.json.part");
        tokio::fs::write(&tmp, data).await.map_err(crate::io)?;
        tokio::fs::rename(tmp, work.join(PLAN_FILE))
            .await
            .map_err(crate::io)
    }
    pub async fn load(work: &Path) -> Result<Self> {
        let data = tokio::fs::read(work.join(PLAN_FILE))
            .await
            .map_err(crate::io)?;
        serde_json::from_slice(&data).map_err(|_| MediaError::Io("corrupt plan".into()))
    }
}

/// Fetch and parse a manifest.
pub async fn inspect(fetcher: &Fetcher, url: &Url, cancel: &CancellationToken) -> Result<Catalog> {
    let text = fetcher.text(url, cancel).await?;
    match crate::sniff(
        &text.url,
        text.content_type.as_deref(),
        text.body.as_bytes(),
    ) {
        Some(Protocol::Hls) => crate::hls::parse(&text.url, &text.body),
        Some(Protocol::Dash) => crate::dash::parse(&text.url, &text.body),
        None | Some(Protocol::Tracks) => {
            Err(MediaError::Unsupported("not an HLS or DASH manifest"))
        }
    }
}

/// Resolve the chosen streams, fetching HLS media playlists.
pub async fn plan(
    fetcher: &Fetcher,
    catalog: &Catalog,
    selection: &Selection,
    cancel: &CancellationToken,
) -> Result<Plan> {
    let mut tracks = vec![];
    for choice in catalog.select(selection)? {
        let track = match &choice.source {
            Source::Track(t) => t.clone(),
            Source::Playlist(url) => {
                let text = fetcher.text(url, cancel).await?;
                crate::hls::media(&text.url, &text.body, choice.kind)?
            }
        };
        tracks.push(track);
    }
    let duration = tracks
        .iter()
        .filter_map(|t| t.duration)
        .reduce(f64::max)
        .or(catalog.duration);
    Ok(Plan {
        tracks,
        audio_only: selection.audio_only,
        duration,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Stage {
    Downloading,
    Merging,
    Verifying,
    Completed,
}

/// Measured progress. `bytes` counts payload received, including segments
/// already present from an earlier run.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub stage: Stage,
    pub done: u64,
    pub total: u64,
    pub bytes: u64,
}

#[derive(Debug, Clone)]
pub struct Options {
    pub concurrency: usize,
    /// Interval between progress updates while downloading.
    pub tick: Duration,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            concurrency: 4,
            tick: Duration::from_millis(250),
        }
    }
}

/// Make a file name stem safe for Windows and other systems.
pub fn safe_stem(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .take(120)
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').trim().to_string();
    let upper = cleaned.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.len() == 4
            && upper.as_bytes()[3].is_ascii_digit());
    if cleaned.is_empty() || reserved {
        "media".into()
    } else {
        cleaned
    }
}

fn seg_path(work: &Path, track: usize, index: Option<usize>) -> PathBuf {
    match index {
        Some(i) => work.join(format!("t{track}-{i:06}.seg")),
        None => work.join(format!("t{track}-init.seg")),
    }
}

/// Run `plan` to completion. Segments are kept on cancellation so a later
/// call resumes; the caller removes `work` when the job is discarded.
#[allow(clippy::too_many_arguments)]
pub async fn run(
    fetcher: &Fetcher,
    tools: &Tools,
    plan: &Plan,
    work: &Path,
    dest_dir: &Path,
    stem: &str,
    options: &Options,
    progress: &watch::Sender<Progress>,
    cancel: &CancellationToken,
) -> Result<PathBuf> {
    if plan.tracks.is_empty() {
        return Err(MediaError::Selection);
    }
    tokio::fs::create_dir_all(work).await.map_err(crate::io)?;
    download(fetcher, plan, work, options, progress, cancel).await?;

    // Never hold a borrow of the channel while sending: that deadlocks.
    progress.send_modify(|p| {
        p.stage = Stage::Merging;
        p.done = p.total;
    });
    let mut inputs = vec![];
    for (i, track) in plan.tracks.iter().enumerate() {
        let out = work.join(format!("t{i}.media"));
        let parts: Vec<PathBuf> = track
            .init
            .iter()
            .map(|_| seg_path(work, i, None))
            .chain((0..track.segments.len()).map(|n| seg_path(work, i, Some(n))))
            .collect();
        concat(parts, out.clone(), cancel.clone()).await?;
        inputs.push((out, track.kind));
    }

    let (mut video, mut audio) = (vec![], vec![]);
    for (path, kind) in &inputs {
        let p = tools.probe(path, cancel).await?;
        if !plan.audio_only && *kind != Kind::Audio {
            video.extend(p.video.into_iter().take(1));
        }
        if *kind != Kind::Video {
            audio.extend(p.audio.into_iter().take(1));
        }
    }
    let mut container = Container::choose(&video, &audio);
    let mut output = work.join(format!("output.{}", container.extension()));
    if let Err(e) = tools
        .remux(&inputs, plan.audio_only, container, &output, cancel)
        .await
    {
        if e == MediaError::Cancelled || container.fallback() == container {
            return Err(e);
        }
        tracing::warn!(error = %e, "stream copy into preferred container failed; using Matroska");
        let _ = tokio::fs::remove_file(&output).await;
        container = container.fallback();
        output = work.join(format!("output.{}", container.extension()));
        tools
            .remux(&inputs, plan.audio_only, container, &output, cancel)
            .await?;
    }

    progress.send_modify(|p| p.stage = Stage::Verifying);
    verify(tools, plan, &output, cancel).await?;
    let published = publish(
        output,
        dest_dir.to_owned(),
        safe_stem(stem),
        container.extension(),
    )
    .await?;
    progress.send_modify(|p| p.stage = Stage::Completed);
    if let Err(e) = tokio::fs::remove_dir_all(work).await {
        tracing::warn!(error = %e, "temporary media files were not removed");
    }
    Ok(published)
}

async fn download(
    fetcher: &Fetcher,
    plan: &Plan,
    work: &Path,
    options: &Options,
    progress: &watch::Sender<Progress>,
    cancel: &CancellationToken,
) -> Result<()> {
    let mut queue: Vec<(Segment, Option<Arc<Auth>>, PathBuf)> = vec![];
    let mut done = 0u64;
    let mut bytes = 0u64;
    for (i, track) in plan.tracks.iter().enumerate() {
        let items = track
            .init
            .iter()
            .map(|s| (s, None))
            .chain(track.segments.iter().enumerate().map(|(n, s)| (s, Some(n))));
        for (seg, index) in items {
            let path = seg_path(work, i, index);
            // Completed segments are only ever created by rename.
            match tokio::fs::metadata(&path).await {
                Ok(m) if seg.range.as_ref().is_none_or(|r| r.len == m.len()) => {
                    done += 1;
                    bytes += m.len();
                }
                _ => queue.push((seg.clone(), track.auth.clone(), path)),
            }
        }
    }
    let total = plan.segment_count();
    let live = Arc::new(AtomicU64::new(0));
    let send = |done: u64| {
        progress.send_replace(Progress {
            stage: Stage::Downloading,
            done,
            total,
            bytes: bytes + live.load(Ordering::Relaxed),
        })
    };
    send(done);
    let stop = cancel.child_token();
    let mut tasks = JoinSet::new();
    let mut pending = queue.into_iter();
    let limit = options.concurrency.clamp(1, MAX_CONCURRENCY);
    let mut tick = tokio::time::interval(options.tick);
    let mut failure = None;
    loop {
        while failure.is_none() && tasks.len() < limit {
            let Some((seg, auth, path)) = pending.next() else {
                break;
            };
            let (f, live, stop) = (fetcher.clone(), live.clone(), stop.clone());
            tasks.spawn(async move { f.segment(&seg, auth.as_deref(), &path, &live, &stop).await });
        }
        if tasks.is_empty() {
            break;
        }
        tokio::select! {
            joined = tasks.join_next() => match joined {
                Some(Ok(Ok(_))) => {
                    done += 1;
                    send(done);
                }
                Some(Ok(Err(e))) => {
                    // Stop the other segments and report the first cause.
                    if failure.is_none() {
                        failure = Some(e);
                        stop.cancel();
                    }
                }
                Some(Err(_)) => {
                    failure.get_or_insert(MediaError::Io("segment task failed".into()));
                    stop.cancel();
                }
                None => break,
            },
            _ = tick.tick() => {
                send(done);
            }
        }
    }
    if cancel.is_cancelled() {
        return Err(MediaError::Cancelled);
    }
    match failure {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

async fn concat(parts: Vec<PathBuf>, out: PathBuf, cancel: CancellationToken) -> Result<()> {
    tokio::task::spawn_blocking(move || {
        use std::io::{BufWriter, Write};
        let file = std::fs::File::create(&out).map_err(crate::io)?;
        let mut w = BufWriter::with_capacity(1 << 20, file);
        for p in parts {
            if cancel.is_cancelled() {
                return Err(MediaError::Cancelled);
            }
            let mut r = std::fs::File::open(&p).map_err(crate::io)?;
            std::io::copy(&mut r, &mut w).map_err(crate::io)?;
        }
        w.flush().map_err(crate::io)?;
        w.into_inner()
            .map_err(|e| crate::io(e.into_error()))?
            .sync_all()
            .map_err(crate::io)
    })
    .await
    .map_err(|_| MediaError::Io("merge task failed".into()))?
}

async fn verify(
    tools: &Tools,
    plan: &Plan,
    output: &Path,
    cancel: &CancellationToken,
) -> Result<()> {
    let p = tools.probe(output, cancel).await?;
    if plan.has_video() && p.video.is_empty() {
        return Err(MediaError::Verify("missing video stream".into()));
    }
    if plan.has_audio() && p.audio.is_empty() {
        return Err(MediaError::Verify("missing audio stream".into()));
    }
    if plan.audio_only && !p.video.is_empty() {
        return Err(MediaError::Verify("unexpected video stream".into()));
    }
    let got = p
        .duration
        .filter(|d| *d > 0.0)
        .ok_or_else(|| MediaError::Verify("no duration".into()))?;
    if let Some(want) = plan.duration
        && want > 0.0
        && (got - want).abs() > (want * 0.03).max(2.0)
    {
        return Err(MediaError::Verify(format!(
            "duration {got:.2}s, expected {want:.2}s"
        )));
    }
    Ok(())
}

/// Move `output` into `dir` under a name that does not replace any file.
async fn publish(
    output: PathBuf,
    dir: PathBuf,
    stem: String,
    ext: &'static str,
) -> Result<PathBuf> {
    tokio::task::spawn_blocking(move || {
        std::fs::create_dir_all(&dir).map_err(crate::io)?;
        // Mark-of-the-Web moves with the file, so it is never visible unmarked.
        if let Err(e) = shared_types::zone::mark_downloaded(&output, None) {
            tracing::warn!(error = %e, "could not mark the media file as from the Internet");
        }
        for n in 0..10_000u32 {
            let name = if n == 0 {
                format!("{stem}.{ext}")
            } else {
                format!("{stem} ({n}).{ext}")
            };
            let target = dir.join(name);
            // Reserve the name, then replace only our own empty placeholder.
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&target)
            {
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(crate::io(e)),
            }
            if let Err(e) = std::fs::rename(&output, &target) {
                let _ = std::fs::remove_file(&target);
                return Err(crate::io(e));
            }
            return Ok(target);
        }
        Err(MediaError::Io("no free file name".into()))
    })
    .await
    .map_err(|_| MediaError::Io("publish task failed".into()))?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stems_are_safe_on_windows() {
        assert_eq!(safe_stem("a/b:c*?.mp4"), "a_b_c__.mp4");
        assert_eq!(safe_stem(" ..con.. "), "media");
        assert_eq!(safe_stem("COM1"), "media");
        assert_eq!(safe_stem("Phim hay tập 1"), "Phim hay tập 1");
        assert_eq!(safe_stem(""), "media");
        assert_eq!(safe_stem(&"x".repeat(300)).len(), 120);
    }
    #[tokio::test]
    async fn publish_never_replaces_existing_files() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("clip.mp4"), b"old").unwrap();
        let out = d.path().join("out.bin");
        std::fs::write(&out, b"new").unwrap();
        let p = publish(out, d.path().into(), "clip".into(), "mp4")
            .await
            .unwrap();
        assert_eq!(p.file_name().unwrap(), "clip (1).mp4");
        assert_eq!(std::fs::read(d.path().join("clip.mp4")).unwrap(), b"old");
        assert_eq!(std::fs::read(p).unwrap(), b"new");
    }
}
