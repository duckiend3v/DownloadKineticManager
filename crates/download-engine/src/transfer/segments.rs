mod scheduler;
use super::{Cursor, Message, Pipe, enqueue, pump};
use http_transport::{Transport, Verified};
pub use scheduler::{DynamicConfig, ScheduleStats};
use scheduler::{Lease, Pool};
use shared_types::{DownloadConfig, DownloadError as Error, DownloadSegment};
use std::sync::Arc;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

fn partition(size: u64, workers: u16) -> Result<Vec<DownloadSegment>, Error> {
    if size == 0 || workers == 0 || workers > DownloadConfig::MAX_WORKERS {
        return Err(Error::InvalidSegment);
    }
    let count = size.min(u64::from(workers));
    let mut start = 0;
    (0..count)
        .map(|i| {
            let length = size / count + u64::from(i < size % count);
            let span = DownloadSegment::new(start, start + length)?;
            start = span.end();
            Ok(span)
        })
        .collect()
}

struct Group {
    transport: Transport,
    pin: Verified,
    permits: Semaphore,
    cancel: CancellationToken,
    tx: Pipe,
}
impl Group {
    async fn segment(
        &self,
        index: usize,
        span: DownloadSegment,
        lease: Lease,
        owner: usize,
    ) -> Result<bool, Error> {
        let mut cursor = Cursor {
            index,
            offset: lease.current(),
            stop: lease.stop.clone(),
            published: Some(lease.offset.clone()),
            end: Some(span.end()),
        };
        let mut attempt = 0u32;
        loop {
            let remaining = DownloadSegment::new(cursor.offset, span.end())?;
            let permit = tokio::select! {biased;
                _=self.cancel.cancelled()=>return Err(Error::Cancelled),
                _=self.tx.sender.closed()=>return Err(Error::WorkerFailed),
                permit=self.permits.acquire()=>permit.map_err(|_|Error::WorkerFailed)?
            };
            let sent = std::time::Instant::now();
            let body = self
                .transport
                .pinned_worker(&self.pin, Some(remaining), &self.cancel, owner)
                .await?;
            lease.ready(sent.elapsed());
            // Dropping pump drops the old response. Joining this task fences
            // all sends before any successor can reuse its unwritten suffix.
            let result = pump(body, &self.tx, &self.cancel, &mut cursor).await;
            drop(permit);
            let err = match result {
                Ok(()) => return Ok(cursor.offset == span.end()),
                Err(e @ (Error::Timeout(_) | Error::Interrupted | Error::Network("body"))) => e,
                Err(e) => return Err(e),
            };
            lease.waiting();
            if cursor.offset >= span.end() {
                return Err(err);
            }
            attempt += 1;
            tracing::warn!(index,attempt,offset=cursor.offset,error=%err,"retrying segment suffix");

            tokio::select! {biased;
                _=self.cancel.cancelled()=>return Err(Error::Cancelled),
                _=self.tx.sender.closed()=>return Err(Error::WorkerFailed),
                r=self.transport.retry(err,attempt-1,&self.cancel)=>r?
            }
            if lease.stop.is_cancelled() {
                return Ok(false);
            }
        }
    }
}

pub(super) fn producer_count(length: u64, limit: u16, policy: Option<DynamicConfig>) -> u16 {
    policy.map_or_else(
        || length.min(u64::from(limit)) as u16,
        |p| p.initial(length, limit),
    )
}

pub(super) async fn run(
    transport: Transport,
    pin: Verified,
    config: DownloadConfig,
    limit: u16,
    tx: &Pipe,
    token: &CancellationToken,
    policy: Option<DynamicConfig>,
) -> Result<ScheduleStats, Error> {
    let group = Arc::new(Group {
        transport,
        pin,
        permits: Semaphore::new(limit.into()),
        cancel: token.child_token(),
        tx: tx.clone(),
    });
    let count = if policy.is_some() {
        limit
    } else {
        config.max_segments.get()
    };
    let (spans, policy) = if tx.resume.is_empty() {
        let spans = partition(group.pin.length(), count)?;
        enqueue(tx, Message::Ranges(spans.clone()), token).await?;
        (spans, policy)
    } else {
        (tx.resume.iter().map(|v| v.0).collect(), None)
    };
    let (outcome, stats) = Pool::new(group.clone(), spans, policy).run().await;
    match outcome {
        Ok(()) => Ok(stats),
        Err(_) if token.is_cancelled() => Err(Error::Cancelled),
        Err(Error::RangeIgnored) => {
            enqueue(tx, Message::Restart, token).await?;
            let full = group.transport.pinned(&group.pin, None, token).await?;
            pump(full, tx, token, &mut Cursor::default()).await?;
            Ok(stats)
        }
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn partitions_cover_exactly_once() {
        for n in [
            1,
            2,
            3,
            31,
            64,
            65,
            127,
            10003,
            1u64 << 32,
            (1u64 << 32) + 1,
            u64::MAX,
        ] {
            for workers in 1..=64 {
                let parts = partition(n, workers).unwrap();
                assert_eq!(parts.len() as u64, n.min(workers.into()));
                let mut pos = 0;
                for part in parts {
                    assert_eq!(part.start(), pos);
                    assert!(part.end() > pos);
                    pos = part.end();
                }
                assert_eq!(pos, n);
            }
        }
        assert!(partition(0, 1).is_err());
        assert!(partition(1, 65).is_err());
    }
}
