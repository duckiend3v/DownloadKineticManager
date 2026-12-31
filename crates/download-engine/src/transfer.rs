use super::{DownloadTask, Engine};
mod decode;
pub(crate) mod io;
mod segments;
pub(crate) mod store;
use http_transport::{Body, Bytes, Coding, Metadata, Source, safe_component};
use io::{Block, Buffers, Pipe};
pub use io::{DiskConfig, DiskStats};
pub use segments::{DynamicConfig, ScheduleStats};
use sha2::{Digest, Sha256};
use shared_types::{DownloadError as Error, DownloadProgress, DownloadSegment, DownloadStatus};
use std::sync::{
    Arc,
    atomic::{
        AtomicBool,
        Ordering::{AcqRel, Relaxed},
    },
};
use std::{
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, watch};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Debug, Default)]
pub struct TransferOptions {
    pub max_redirects: u8,
    pub expected_sha256: Option<[u8; 32]>,
    pub additional_ca_pem: Option<Vec<u8>>,
    /// Proxy, User-Agent and extra headers for this task.
    pub profile: http_transport::Profile,
    /// This task's speed limit, adjustable while it runs. Unlimited by default.
    pub speed_limit: crate::SpeedLimit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SegmentProgress {
    pub start: u64,
    pub end: u64,
    pub written: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct Progress {
    pub bytes: DownloadProgress,
    pub current_bytes_per_second: Option<f64>,
    pub bytes_per_second: Option<f64>,
    pub eta_seconds: Option<f64>,
}
impl Progress {
    fn sample(written: u64, total: Option<u64>, elapsed: Duration) -> Result<Self, Error> {
        Self::resumed(written, total, elapsed, 0)
    }
    fn resumed(
        written: u64,
        total: Option<u64>,
        elapsed: Duration,
        initial: u64,
    ) -> Result<Self, Error> {
        Self::with_current(written, total, elapsed, initial, None)
    }
    fn with_current(
        written: u64,
        total: Option<u64>,
        elapsed: Duration,
        initial: u64,
        current_bytes_per_second: Option<f64>,
    ) -> Result<Self, Error> {
        let bytes = DownloadProgress::new(written, total)?;
        let rate = (written > initial && !elapsed.is_zero())
            .then(|| (written - initial) as f64 / elapsed.as_secs_f64());
        let eta_seconds = total.zip(rate).map(|(n, r)| (n - written) as f64 / r);
        Ok(Self {
            bytes,
            current_bytes_per_second: current_bytes_per_second.or(rate),
            bytes_per_second: rate,
            eta_seconds,
        })
    }
}

fn segment_snapshot(
    spans: &[(DownloadSegment, u64)],
    written: u64,
    total: Option<u64>,
) -> Vec<SegmentProgress> {
    if spans.is_empty() {
        let end = total.unwrap_or(written);
        if end == 0 && written == 0 {
            return Vec::new();
        }
        return vec![SegmentProgress {
            start: 0,
            end,
            written,
        }];
    }
    spans
        .iter()
        .map(|(span, next)| SegmentProgress {
            start: span.start(),
            end: span.end(),
            written: next.saturating_sub(span.start()),
        })
        .collect()
}

pub struct Receipt {
    pub disk: DiskStats,
    pub schedule: ScheduleStats,
    pub workers: u16,
    pub retries: u16,
    pub path: PathBuf,
    pub metadata: Metadata,
    pub progress: Progress,
    pub sha256: [u8; 32],
}

enum Message {
    Ranges(Vec<DownloadSegment>),
    Split { index: usize, offset: u64, cut: u64 },
    Restart,
    Data(usize, u64, Block),
    Finish(Result<(u16, ScheduleStats), Error>),
}

/// FIFO ordering guarantees all earlier blocks have reached this cursor.
fn apply_split(
    spans: &mut Vec<(DownloadSegment, u64)>,
    index: usize,
    offset: u64,
    cut: u64,
) -> Result<(), Error> {
    let (span, next) = spans.get_mut(index).ok_or(Error::InvalidSegment)?;
    if *next != offset || cut <= offset {
        return Err(Error::InvalidSegment);
    }
    let tail = DownloadSegment::new(cut, span.end())?;
    *span = DownloadSegment::new(span.start(), cut)?;
    spans.push((tail, cut));
    Ok(())
}

fn disk(op: &'static str) -> impl Fn(std::io::Error) -> Error {
    move |err| {
        #[cfg(windows)]
        match err.raw_os_error() {
            Some(32 | 33) => return Error::Disk(op, std::io::ErrorKind::WouldBlock),
            Some(39 | 112) => return Error::Disk(op, std::io::ErrorKind::StorageFull),
            _ => {}
        }
        Error::Disk(op, err.kind())
    }
}

fn output_path(mut path: PathBuf, meta: &Metadata) -> Result<PathBuf, Error> {
    if path.is_dir() {
        path.push(meta.filename().ok_or(Error::InvalidDestination)?);
    }
    validate_path(path)
}
fn validate_path(path: PathBuf) -> Result<PathBuf, Error> {
    if !path
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(safe_component)
    {
        return Err(Error::InvalidDestination);
    }
    if path.try_exists().map_err(disk("inspect destination"))? {
        return Err(Error::Disk(
            "destination exists",
            std::io::ErrorKind::AlreadyExists,
        ));
    }
    Ok(path)
}

// Dropping a future (for example via timeout) can race a queued Finish.
// Either the caller abandons the task or the writer claims publication.
#[derive(Default)]
pub(super) struct Publication {
    claimed: AtomicBool,
    pub(super) outcome: std::sync::OnceLock<DownloadStatus>,
}

struct Running<'a> {
    task: &'a mut DownloadTask,
    cancel: CancellationToken,
    publication: Arc<Publication>,
}
impl Drop for Running<'_> {
    fn drop(&mut self) {
        use DownloadStatus::*;
        if matches!(
            self.task.status(),
            Probing | Queued | Downloading | Verifying
        ) {
            self.cancel.cancel();
            self.task.retries = self.task.monitor.retries();
            if !self.publication.claimed.swap(true, AcqRel) {
                let _ = self.task.transition(Cancelled);
            } else {
                // The move owns the terminal state, even if nobody polls the receipt.
                self.task.detached = Some(self.publication.clone());
            }
        }
    }
}

struct WriterResources {
    journal: Option<store::Journal>,
    segments_tx: Option<watch::Sender<Vec<SegmentProgress>>>,
    _job: tokio::sync::OwnedSemaphorePermit,
    buffers: Arc<Buffers>,
    publication: Arc<Publication>,
}

/// This worker owns all disk I/O and hashing, including cleanup on early returns.
fn write_stream(
    mut rx: mpsc::Receiver<Message>,
    path: PathBuf,
    mut metadata: Metadata,
    expected: Option<[u8; 32]>,
    token: CancellationToken,
    updates: watch::Sender<Option<Progress>>,
    mut resources: WriterResources,
) -> Result<Receipt, Error> {
    let journal = &mut resources.journal;
    let segments_tx = &resources.segments_tx;
    let buffers = &resources.buffers;
    if token.is_cancelled() {
        return Err(Error::Cancelled);
    }
    let path = if journal.is_some() {
        validate_path(path)?
    } else {
        output_path(path, &metadata)?
    };
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut part = match journal.as_mut() {
        Some(j) => j
            .part
            .take()
            .ok_or(Error::Storage("missing writer handle"))?,
        None => io::partial(parent).map_err(disk("create partial"))?,
    };
    let mut stats = DiskStats {
        preallocated_bytes: io::prepare(part.as_file(), parent, metadata.length, buffers.config)?,
        ..Default::default()
    };
    // A watch reader can hold a read lock. Keep every send on this writer.
    let mut spans = journal
        .as_mut()
        .map(|j| std::mem::take(&mut j.spans))
        .unwrap_or_default();
    let mut written = spans.iter().map(|(s, n)| n - s.start()).sum::<u64>();
    let mut initial = written;
    updates.send_replace(Some(Progress::sample(
        written,
        metadata.length,
        Duration::ZERO,
    )?));
    if let Some(stx) = segments_tx {
        stx.send_replace(segment_snapshot(&spans, written, metadata.length));
    }
    let mut hash = Sha256::new();
    let mut file_pos: Option<u64> = None;
    let mut started = Instant::now();
    let mut window = started;
    let mut last_seg_emit = started;
    let mut current_bps: Option<f64> = None;
    let mut baseline = written;
    let mut workers = spans.iter().filter(|(s, n)| *n < s.end()).count().max(1) as u16;
    let (retries, schedule) = loop {
        let message = rx.blocking_recv();
        if token.is_cancelled() {
            if let Some(j) = journal {
                j.save(part.as_file(), &spans, written, true)?;
            }
            return Err(Error::Cancelled);
        }
        match message {
            Some(Message::Ranges(plan)) => {
                workers = plan.len() as u16;
                spans = plan.into_iter().map(|s| (s, s.start())).collect();
                if let Some(stx) = segments_tx {
                    stx.send_replace(segment_snapshot(&spans, written, metadata.length));
                }
            }
            Some(Message::Split { index, offset, cut }) => {
                apply_split(&mut spans, index, offset, cut)?;
                if let Some(stx) = segments_tx {
                    stx.send_replace(segment_snapshot(&spans, written, metadata.length));
                }
            }
            Some(Message::Restart) => {
                if let Some(j) = journal {
                    j.restart()?;
                }
                initial = 0;
                workers = 1;
                // The pinned full response must overwrite every byte before commit.
                if stats.preallocated_bytes == 0 {
                    part.as_file()
                        .set_len(0)
                        .map_err(disk("discard segments"))?;
                }
                part.rewind().map_err(disk("restart"))?;
                spans.clear();
                written = 0;
                hash = Sha256::new();
                file_pos = Some(0);
                metadata.ranges = http_transport::RangeSupport::Unsupported;
                started = Instant::now();
                window = started;
                last_seg_emit = started;
                current_bps = None;
                baseline = 0;
                stats.peak_write_bps = 0.;
                updates.send_replace(Some(Progress::sample(0, metadata.length, Duration::ZERO)?));
                if let Some(stx) = segments_tx {
                    stx.send_replace(Vec::new());
                }
            }
            Some(Message::Data(index, offset, payload)) => {
                let block = payload.as_ref();
                let end = offset
                    .checked_add(block.len() as u64)
                    .ok_or(Error::InvalidProgress)?;
                if metadata.length.is_some_and(|n| end > n) {
                    return Err(Error::InvalidResponse("excess data"));
                }
                if spans.is_empty() {
                    if offset != written {
                        return Err(Error::InvalidProgress);
                    }
                    if file_pos.is_none() && journal.is_some() {
                        part.seek(SeekFrom::Start(offset))
                            .map_err(disk("seek segment"))?;
                    }
                    if journal.is_none() {
                        hash.update(block);
                    }
                } else {
                    let (span, next) = spans.get_mut(index).ok_or(Error::InvalidSegment)?;
                    if offset != *next || end > span.end() {
                        return Err(Error::InvalidSegment);
                    }
                    if file_pos != Some(offset) {
                        part.seek(SeekFrom::Start(offset))
                            .map_err(disk("seek segment"))?;
                    }
                    *next = end;
                }
                let start = Instant::now();
                #[cfg(test)]
                if buffers.config.fail_after == Some(stats.writes) {
                    return Err(disk("write")(std::io::ErrorKind::StorageFull.into()));
                }
                #[cfg(test)]
                if !buffers.config.delay.is_zero() {
                    std::thread::sleep(buffers.config.delay);
                }
                part.write_all(block).map_err(disk("write"))?;
                file_pos = Some(end);
                stats.write_time += start.elapsed();
                stats.writes += 1;
                written = written
                    .checked_add(block.len() as u64)
                    .ok_or(Error::InvalidProgress)?;
                if let Some(j) = journal {
                    j.record(index, block, &spans);
                    j.save(part.as_file(), &spans, written, false)?;
                }
                if let Block::Owned(v) = payload {
                    buffers.recycle(v);
                }
                let elapsed = window.elapsed();
                if elapsed >= Duration::from_millis(50)
                    || metadata.length == Some(written) && baseline == initial
                {
                    if written > baseline && !elapsed.is_zero() {
                        let rate = (written - baseline) as f64 / elapsed.as_secs_f64();
                        current_bps = Some(rate);
                        stats.peak_write_bps = stats.peak_write_bps.max(rate);
                    } else {
                        current_bps = None;
                    }
                    window = Instant::now();
                    baseline = written;
                }
                updates.send_replace(Some(Progress::with_current(
                    written,
                    metadata.length,
                    started.elapsed(),
                    initial,
                    current_bps,
                )?));
                if let Some(stx) = segments_tx
                    && (last_seg_emit.elapsed() >= Duration::from_millis(100)
                        || metadata.length == Some(written))
                {
                    last_seg_emit = Instant::now();
                    stx.send_replace(segment_snapshot(&spans, written, metadata.length));
                }
            }
            Some(Message::Finish(result)) => {
                if result.is_err()
                    && let Some(j) = journal
                {
                    if matches!(
                        result,
                        Err(Error::InvalidResponse(_) | Error::RepresentationChanged)
                    ) {
                        j.restart()?;
                    } else {
                        j.save(part.as_file(), &spans, written, true)?;
                    }
                }
                break result?;
            }
            None => return Err(Error::Network("interrupted stream")),
        }
    };
    if let Some(stx) = segments_tx {
        stx.send_replace(segment_snapshot(&spans, written, metadata.length));
    }
    if spans.iter().any(|(span, next)| span.end() != *next)
        || metadata.length.is_some_and(|n| n != written)
    {
        return Err(Error::InvalidResponse("incomplete body"));
    }
    if !spans.is_empty() || journal.is_some() {
        let verification = Instant::now();
        hash = Sha256::new();
        // Arrival order is arbitrary. Verify the actual file in ascending offset order.
        part.rewind().map_err(disk("rewind for digest"))?;
        // All producers have finished; release idle spares and cap at the
        // lesser of 1 MiB and the job's reserved payload permit budget.
        let buffer = buffers.take_verify_buffer();
        let checked = match verify_digest(part.as_file(), buffer, &mut hash, &token) {
            Err(Error::Cancelled) => {
                if let Some(j) = journal {
                    j.save(part.as_file(), &spans, written, true)?;
                }
                return Err(Error::Cancelled);
            }
            other => other?,
        };
        if checked != written {
            return Err(Error::Integrity);
        }
        stats.verify_time = verification.elapsed();
    }
    let mut sha256: [u8; 32] = hash.finalize().into();
    let mut size = written;
    // A gzip-coded body is complete and verified as sent; expand it now so
    // the file saved is the one the browser would save (ADR-031).
    let decoded = if metadata.coding == Coding::Gzip {
        let mut out = io::partial(parent).map_err(disk("create decoded"))?;
        match decode::gunzip(part.as_file(), out.as_file_mut(), &token) {
            Ok((digest, n)) => (sha256, size) = (digest, n),
            Err(Error::Cancelled) => {
                if let Some(j) = journal {
                    j.save(part.as_file(), &spans, written, true)?;
                }
                return Err(Error::Cancelled);
            }
            Err(e) => return Err(e),
        }
        Some(out)
    } else {
        None
    };
    if expected.is_some_and(|digest| sha256 != digest) {
        return Err(Error::Integrity);
    }
    // Without a journal the decoded file simply replaces the coded one.
    let mut decoded = match decoded {
        Some(out) if journal.is_none() => {
            part = out;
            None
        }
        other => other,
    };
    let sync = Instant::now();
    part.as_file().sync_all().map_err(disk("sync"))?;
    stats.sync_time = sync.elapsed();
    buffers.finish(&mut stats);
    if token.is_cancelled() || resources.publication.claimed.swap(true, AcqRel) {
        if let Some(j) = journal {
            j.save(part.as_file(), &spans, written, true)?;
        }
        return Err(Error::Cancelled);
    }
    // Once claimed, the no-clobber move must settle even on late cancellation.
    if let Some(j) = journal {
        j.intent(sha256, size)?;
        if let Some(out) = decoded.as_mut() {
            // The journal knows its own partial; keep that file and write the
            // decoded bytes into it. A crash here fails recovery's digest
            // check, so a half-copied file is never published.
            decode::replace(
                out.as_file_mut(),
                part.as_file_mut(),
                &CancellationToken::new(),
            )?;
            part.as_file().sync_all().map_err(disk("sync decoded"))?;
        }
        j.check_path(part.path())?;
    }
    // Mark-of-the-Web before the move, so the file is never visible
    // unmarked. Only the origin is recorded: paths and queries can carry
    // tokens, and the stream is readable by anyone who can read the file.
    let origin = metadata.final_url.origin().ascii_serialization();
    if let Err(e) = shared_types::zone::mark_downloaded(part.path(), Some(&origin)) {
        tracing::warn!(error = %e, "could not mark the download as from the Internet");
    }
    let publish_started = Instant::now();
    let published = part.persist_noclobber(&path);
    stats.publish_time = publish_started.elapsed();
    let _ = resources.publication.outcome.set(if published.is_ok() {
        DownloadStatus::Completed
    } else {
        DownloadStatus::Failed
    });
    let _published_file = published.map_err(|e| disk("publish")(e.error))?;
    if let Some(j) = journal {
        j.check_path(&path)?;
        j.complete()?;
    }
    let progress = Progress::with_current(
        written,
        metadata.length,
        started.elapsed(),
        initial,
        Some(0.),
    )?;
    updates.send_replace(Some(progress));
    if let Some(stx) = segments_tx {
        stx.send_replace(segment_snapshot(&spans, written, metadata.length));
    }
    Ok(Receipt {
        disk: stats,
        workers,
        schedule,
        retries,
        path,
        metadata,
        progress,
        sha256,
    })
}

/// Split a buffer into two halves whose combined capacity stays within the
/// original length (`split_off` alone keeps the first half's old capacity).
fn halves(mut buffer: Vec<u8>) -> (Vec<u8>, Vec<u8>) {
    let second = buffer.split_off(buffer.len().div_ceil(2));
    buffer.shrink_to_fit();
    (buffer, second)
}

/// Hash `file` from its current position to the end and return the byte
/// count. One thread reads while this one hashes, so the digest costs about
/// the hashing time alone instead of reading plus hashing. `buffer` is split
/// in two halves that alternate, keeping memory within the job's budget.
fn verify_digest(
    file: &std::fs::File,
    buffer: Vec<u8>,
    hash: &mut Sha256,
    token: &CancellationToken,
) -> Result<u64, Error> {
    let (first, second) = halves(buffer);
    let (full_tx, full_rx) = std::sync::mpsc::sync_channel::<(Vec<u8>, usize)>(1);
    let (empty_tx, empty_rx) = std::sync::mpsc::sync_channel::<Vec<u8>>(2);
    for b in [first, second].into_iter().filter(|b| !b.is_empty()) {
        empty_tx.send(b).expect("capacity two");
    }
    std::thread::scope(|scope| {
        let reader = scope.spawn(move || -> Result<(), Error> {
            let mut file = file;
            // Ends when the hasher drops its receivers (done, failed or cancelled).
            while let Ok(mut b) = empty_rx.recv() {
                if token.is_cancelled() {
                    return Err(Error::Cancelled);
                }
                let n = file.read(&mut b).map_err(disk("read for digest"))?;
                if full_tx.send((b, n)).is_err() || n == 0 {
                    break;
                }
            }
            Ok(())
        });
        let mut checked = 0u64;
        let result = loop {
            let Ok((b, n)) = full_rx.recv() else {
                break Ok(());
            };
            if n == 0 {
                break Ok(());
            }
            if token.is_cancelled() {
                break Err(Error::Cancelled);
            }
            hash.update(&b[..n]);
            checked += n as u64;
            // A closed reader shows up as the next recv failing.
            let _ = empty_tx.send(b);
        };
        drop(full_rx);
        drop(empty_tx);
        let read = reader.join().map_err(|_| Error::WorkerFailed)?;
        result.and(read).map(|()| checked)
    })
}

async fn enqueue(tx: &Pipe, message: Message, token: &CancellationToken) -> Result<(), Error> {
    tokio::select! {biased;
        _=token.cancelled()=>Err(Error::Cancelled),
        sent=tx.sender.send(message)=>sent.map_err(|_|Error::Disk("writer stopped",std::io::ErrorKind::BrokenPipe))
    }
}

#[derive(Default)]
struct Cursor {
    stop: CancellationToken,
    published: Option<std::sync::Arc<std::sync::atomic::AtomicU64>>,
    index: usize,
    offset: u64,
    end: Option<u64>,
}

impl Cursor {
    async fn submit(
        &mut self,
        block: Block,
        tx: &Pipe,
        token: &CancellationToken,
    ) -> Result<(), Error> {
        let end = self
            .offset
            .checked_add(block.as_ref().len() as u64)
            .ok_or(Error::InvalidProgress)?;
        if self.end.is_some_and(|limit| end > limit) {
            return Err(Error::InvalidResponse("segment exceeds interval"));
        }
        if tx.sender.capacity() == 0 {
            tx.buffers.waits.fetch_add(1, Relaxed);
        }
        enqueue(tx, Message::Data(self.index, self.offset, block), token).await?;
        self.offset = end;
        if let Some(current) = &self.published {
            current.store(end, std::sync::atomic::Ordering::Release);
        }
        Ok(())
    }
}

async fn pump(
    mut body: Body,
    tx: &Pipe,
    token: &CancellationToken,
    cursor: &mut Cursor,
) -> Result<(), Error> {
    let size = tx.buffers.config.block_bytes;
    let mut block = Vec::new();
    let mut deadline = tokio::time::Instant::now();
    loop {
        let next = tokio::select! {biased;
            _=token.cancelled()=>return Err(Error::Cancelled),
            _=cursor.stop.cancelled(), if cursor.end!=Some(cursor.offset)=>return Ok(()),
            _=tx.sender.closed()=>return Err(Error::Disk("writer stopped",std::io::ErrorKind::BrokenPipe)),
            _=tokio::time::sleep_until(deadline), if !block.is_empty()=>{
                cursor.submit(Block::Owned(std::mem::take(&mut block)),tx,token).await?;
                continue;
            }
            next=body.next_chunk()=>match next {
                Ok(next)=>next,
                Err(e)=>{
                    // Bytes before a broken body are a valid prefix of the
                    // range. Keep them so a retry resumes after them instead
                    // of downloading up to a whole block again.
                    if !block.is_empty() {
                        cursor.submit(Block::Owned(std::mem::take(&mut block)),tx,token).await?;
                    }
                    return Err(e);
                }
            }
        };
        let Some(chunk) = next else { break };
        for limit in &tx.limits {
            limit.take(chunk.len(), token).await?;
        }
        #[cfg(test)]
        let bypass = tx.buffers.config.bypass && (32768..=size).contains(&chunk.len());
        #[cfg(test)]
        if bypass && !block.is_empty() {
            cursor
                .submit(Block::Owned(std::mem::take(&mut block)), tx, token)
                .await?;
        }
        #[cfg(not(test))]
        let bypass = false;
        if block.is_empty()
            && !chunk.is_empty()
            && (bypass
                || chunk.len() == size
                || (chunk.len() < size
                    && cursor
                        .offset
                        .checked_add(chunk.len() as u64)
                        .is_some_and(|n| Some(n) == cursor.end)))
        {
            tx.buffers.release_spare();
            cursor.submit(Block::Shared(chunk), tx, token).await?;
            continue;
        }
        let mut slice = &chunk[..];
        while !slice.is_empty() {
            if block.is_empty() {
                block = tx.buffers.take();
                deadline = tokio::time::Instant::now() + Duration::from_millis(200);
            }
            let n = slice.len().min(size - block.len());
            if cursor
                .end
                .is_some_and(|end| (block.len() + n) as u64 > end.saturating_sub(cursor.offset))
            {
                return Err(Error::InvalidResponse("segment exceeds interval"));
            }
            block.extend_from_slice(&slice[..n]);
            tx.buffers.copies.fetch_add(n as u64, Relaxed);
            slice = &slice[n..];
            if block.len() == size {
                cursor
                    .submit(Block::Owned(std::mem::take(&mut block)), tx, token)
                    .await?;
            }
        }
    }
    if !block.is_empty() {
        cursor.submit(Block::Owned(block), tx, token).await?
    }
    if cursor.end.is_some_and(|n| cursor.offset != n) {
        return Err(Error::Interrupted);
    }
    Ok(())
}

impl Engine {
    /// Cancel and await to observe cleanup and the final publication result.
    /// Dropping requests cancellation but cannot revoke an already claimed move.
    /// Release watch borrows before waiting for progress or completion.
    pub async fn download(
        &self,
        task: &mut DownloadTask,
        options: TransferOptions,
        token: CancellationToken,
        updates: watch::Sender<Option<Progress>>,
    ) -> Result<Receipt, Error> {
        self.execute(task, options, token, updates, None).await
    }
    async fn execute(
        &self,
        task: &mut DownloadTask,
        options: TransferOptions,
        token: CancellationToken,
        updates: watch::Sender<Option<Progress>>,
        job: Option<store::Job>,
    ) -> Result<Receipt, Error> {
        self.execute_with_telemetry(task, options, token, updates, None, None, job)
            .await
    }
    #[allow(clippy::too_many_arguments)]
    pub(in crate::transfer) async fn execute_with_telemetry(
        &self,
        task: &mut DownloadTask,
        options: TransferOptions,
        token: CancellationToken,
        updates: watch::Sender<Option<Progress>>,
        segments_tx: Option<watch::Sender<Vec<SegmentProgress>>>,
        monitor_tx: Option<tokio::sync::oneshot::Sender<http_transport::NetworkMonitor>>,
        job: Option<store::Job>,
    ) -> Result<Receipt, Error> {
        use DownloadStatus::*;
        let permit = self
            .active
            .clone()
            .try_acquire_owned()
            .map_err(|_| Error::Busy)?;
        task.transition(Probing)?;
        // Writer failures interrupt in-flight admission, retry and network waits
        // without cancelling the caller's token or masking the original disk error.
        let token = token.child_token();
        let publication = Arc::new(Publication::default());
        let running = Running {
            task,
            cancel: token.clone(),
            publication: publication.clone(),
        };
        let task = &mut *running.task;
        let result = async {
            let transport = self.connections.transport_with(
                task.config().network,
                options.max_redirects,
                options.additional_ca_pem.as_deref(),
                &options.profile,
                task.monitor(),
            )?;
            if let Some(mtx) = monitor_tx {
                let _ = mtx.send(task.monitor());
            }
            let config = *task.config();
            let mut limit = config
                .max_segments
                .min(config.network.per_origin())
                .min(config.network.max_connections())
                .get()
                .min(self.connections.host_limit());
            let buffers = self.disk.reserve(&mut limit, &token).await?;
            let probe_started = Instant::now();
            let (metadata, source) = transport
                .prepare(task.source(), &token, limit > 1 || job.is_some(), self.unvalidated)
                .await?;
            let probe_time = probe_started.elapsed();
            let journal = match job {
                Some(j) => Some(
                    j.prepare(
                        metadata.clone(),
                        matches!(source, Source::Ranges(_)),
                        source.has_get_validators(),
                        options.expected_sha256,
                        token.clone(),
                    )
                    .await?,
                ),
                None => None,
            };
            limit = match &source {
                Source::Full(_) => 1,
                Source::Ranges(pin) => segments::producer_count(pin.length(), limit, self.dynamic),
            };
            let buffers = buffers.into_shared(limit.into());
            task.transition(Queued)?;
            task.transition(Downloading)?;
            let (tx, rx) = mpsc::channel(io::DEPTH);
            let tx = Pipe {
                resume: journal
                    .as_ref()
                    .map(|j| j.spans.clone())
                    .unwrap_or_default(),
                sender: tx,
                buffers: buffers.clone(),
                limits: [self.speed.clone(), options.speed_limit.clone()],
            };
            let path = task.destination().to_owned();
            let total = metadata.length;
            let first = metadata.clone();
            let url = task.source().clone();
            let cancel = token.clone();
            // A long-lived blocking_recv must not occupy Tokio's DNS / fs pool.
            // The engine's admission permit bounds the number of writer threads.
            let (done, worker) = tokio::sync::oneshot::channel();
            std::thread::Builder::new()
                .name("velocitydm-writer".into())
                .spawn(move || {
                    let result = write_stream(
                        rx,
                        path,
                        metadata,
                        options.expected_sha256,
                        cancel.clone(),
                        updates,
                        WriterResources {
                            journal,
                            segments_tx,
                            _job: permit,
                            buffers,
                            publication,
                        },
                    );
                    if result.is_err() {
                        cancel.cancel();
                    }
                    let _ = done.send(result);
                })
                .map_err(disk("start writer"))?;
            let produced = async {
                let mut schedule = ScheduleStats::default();
                match source {
                    Source::Full(mut body) => {
                        // A stalled or broken full stream starts over with a
                        // fresh GET (within the retry budget); it is never
                        // spliced, as nothing proves the file is the same.
                        let mut attempt = 0u32;
                        loop {
                            let mut cursor = Cursor {
                                end: total,
                                ..Default::default()
                            };
                            let err = match pump(body, &tx, &token, &mut cursor).await {
                                Ok(()) => break,
                                Err(e @ (Error::Timeout(_) | Error::Interrupted | Error::Network("body")))
                                    if total.is_some() && !token.is_cancelled() =>
                                {
                                    e
                                }
                                Err(e) => return Err(e),
                            };
                            tracing::warn!(attempt, error = %err, "restarting a single-stream download");
                            transport.retry(err, attempt, &token).await?;
                            attempt += 1;
                            enqueue(&tx, Message::Restart, &token).await?;
                            body = transport.refetch(&url, &first, &token).await?;
                        }
                    }
                    Source::Ranges(pin) => {
                        schedule =
                            segments::run(transport, pin, config, limit, &tx, &token, self.dynamic)
                                .await?;
                    }
                }
                task.retries = task.monitor.retries();
                task.transition(Verifying)?;
                Ok((task.retries(), schedule))
            }
            .await;
            // A closed receiver means the writer already has a more specific error.
            let _ = tx.sender.send(Message::Finish(produced)).await;
            let mut receipt = worker
                .await
                .map_err(|_| Error::Disk("join writer", std::io::ErrorKind::Other))??;
            receipt.disk.probe_time = probe_time;
            Ok(receipt)
        }
        .await;
        task.retries = task.monitor.retries();
        task.transition(match &result {
            Ok(_) => Completed,
            Err(Error::Cancelled) => Cancelled,
            Err(_) => Failed,
        })?;
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn saturated_queue_cancels_without_advancing_the_cursor() {
        let token = CancellationToken::new();
        let b = io::Budget::new(DiskConfig::default()).unwrap();
        let (sender, mut rx) = mpsc::channel(io::DEPTH);
        let mut workers = 1;
        let pipe = Pipe {
            resume: Vec::new(),
            sender,
            buffers: b
                .reserve(&mut workers, &token)
                .await
                .unwrap()
                .into_shared(1),
            limits: Default::default(),
        };
        let mut cursor = Cursor::default();
        let block = || Block::Shared(Bytes::from_static(b"a"));
        for _ in 0..io::DEPTH {
            cursor.submit(block(), &pipe, &token).await.unwrap();
        }
        {
            let send = cursor.submit(block(), &pipe, &token);
            tokio::pin!(send);
            tokio::select! {biased; _=&mut send=>panic!("producer bypassed the bound"),_=tokio::task::yield_now()=>{}}
            token.cancel();
            assert_eq!(send.await, Err(Error::Cancelled));
        }
        assert_eq!(cursor.offset, io::DEPTH as u64);
        assert_eq!(pipe.buffers.waits.load(Relaxed), 1);
        for offset in 0..io::DEPTH {
            assert!(matches!(rx.try_recv(),Ok(Message::Data(0,n,_)) if n==offset as u64));
        }
        assert!(rx.is_empty());
    }
    #[test]
    fn pipelined_digest_matches_and_cancels() {
        use std::io::Write;
        let mut f = tempfile::tempfile().unwrap();
        let data: Vec<u8> = (0..3_000_017u32).map(|i| (i * 7 + i / 255) as u8).collect();
        f.write_all(&data).unwrap();
        let expected: [u8; 32] = Sha256::digest(&data).into();
        for len in [1, 64, 65_537, 1 << 20] {
            let (a, b) = halves(vec![0; len]);
            assert_eq!(a.len() + b.len(), len);
            assert!(!a.is_empty());
            assert!(a.capacity() + b.capacity() <= len + 16, "{len}");
        }
        for len in [64, 4096, 65_537, 1 << 20, 8 << 20] {
            f.rewind().unwrap();
            let mut h = Sha256::new();
            let n = verify_digest(&f, vec![0; len], &mut h, &CancellationToken::new()).unwrap();
            assert_eq!(n, data.len() as u64, "{len}");
            assert_eq!(<[u8; 32]>::from(h.finalize()), expected, "{len}");
        }
        // Reading from the middle hashes only the rest.
        f.seek(SeekFrom::Start(17)).unwrap();
        let mut h = Sha256::new();
        assert_eq!(
            verify_digest(&f, vec![0; 4096], &mut h, &CancellationToken::new()).unwrap(),
            data.len() as u64 - 17
        );
        assert_eq!(
            <[u8; 32]>::from(h.finalize()),
            <[u8; 32]>::from(Sha256::digest(&data[17..]))
        );
        // A read failure on the reader thread is reported, not hidden.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("w");
        std::fs::write(&path, &data).unwrap();
        let write_only = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        assert!(matches!(
            verify_digest(
                &write_only,
                vec![0; 4096],
                &mut Sha256::new(),
                &CancellationToken::new()
            ),
            Err(Error::Disk("read for digest", _))
        ));
        let token = CancellationToken::new();
        token.cancel();
        f.rewind().unwrap();
        assert_eq!(
            verify_digest(&f, vec![0; 4096], &mut Sha256::new(), &token),
            Err(Error::Cancelled)
        );
    }
    #[test]
    fn real_rate_and_eta() {
        let p = Progress::sample(1u64 << 33, Some(1u64 << 34), Duration::from_secs(4)).unwrap();
        assert_eq!(p.bytes_per_second, Some(2147483648.));
        assert_eq!(p.eta_seconds, Some(4.));
        assert_eq!(
            Progress::sample(0, None, Duration::ZERO)
                .unwrap()
                .bytes_per_second,
            None
        );
        assert_eq!(
            Progress::sample(42, None, Duration::from_secs(1))
                .unwrap()
                .eta_seconds,
            None
        );
    }

    #[test]
    fn progress_zero_elapsed_and_unknown_length_segments() {
        let p = Progress::with_current(1024, Some(2048), Duration::ZERO, 0, None).unwrap();
        assert_eq!(p.current_bytes_per_second, None);
        assert_eq!(p.bytes_per_second, None);
        assert_eq!(p.eta_seconds, None);

        let segs = segment_snapshot(&[], 4096, None);
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].start, 0);
        assert_eq!(segs[0].end, 4096);
        assert_eq!(segs[0].written, 4096);

        assert!(segment_snapshot(&[], 0, None).is_empty());
    }
}
