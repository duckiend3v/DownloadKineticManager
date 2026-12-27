use super::{Bytes, Error, Message, disk};
use std::{
    fs::File,
    io::ErrorKind,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::Duration,
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};
use tokio_util::sync::CancellationToken;

pub(super) const DEPTH: usize = 2;
const OVERHEAD: usize = DEPTH + 1; // queued blocks plus the writer

pub(super) fn partial(parent: &Path) -> std::io::Result<tempfile::NamedTempFile> {
    let mut builder = tempfile::Builder::new();
    builder.prefix(".velocitydm-").suffix(".part");
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_SHARE_DELETE permits the final move while this handle is open.
        // Deny other data writers and readers until the handle is released.
        const SHARE_DELETE: u32 = 4;
        builder.make_in(parent, |path| {
            File::options()
                .create_new(true)
                .read(true)
                .write(true)
                .share_mode(SHARE_DELETE)
                .open(path)
        })
    }
    #[cfg(not(windows))]
    builder.tempfile_in(parent)
}

/// Engine-wide payload capacity. HTTP stack, thread stacks and OS cache are separate.
#[derive(Clone, Copy, Debug)]
pub struct DiskConfig {
    pub block_bytes: usize,
    pub memory_bytes: usize,
    pub preallocate: bool,
    #[cfg(test)]
    pub(crate) fail_after: Option<u64>,
    #[cfg(test)]
    pub(crate) delay: Duration,
    #[cfg(test)]
    pub(crate) fresh: bool,
    #[cfg(test)]
    pub(crate) bypass: bool,
}
impl Default for DiskConfig {
    fn default() -> Self {
        Self {
            // 1 MiB: fewer, larger writes measured faster for multi-connection
            // downloads in Phase 09 and Phase 16 (docs/BENCHMARKS.md).
            block_bytes: 1024 * 1024,
            // 96 slots: one job of MAX_WORKERS (64) plus the writer overhead.
            memory_bytes: 96 * 1024 * 1024,
            preallocate: false,
            #[cfg(test)]
            fail_after: None,
            #[cfg(test)]
            delay: Duration::ZERO,
            #[cfg(test)]
            fresh: false,
            #[cfg(test)]
            bypass: false,
        }
    }
}

#[derive(Clone)]
pub(crate) struct Budget {
    config: DiskConfig,
    slots: Arc<Semaphore>,
    count: usize,
}

impl Budget {
    pub(crate) fn new(config: DiskConfig) -> Result<Self, Error> {
        let size = config.block_bytes;
        if !size.is_power_of_two() || !(65536..=1048576).contains(&size) {
            return Err(Error::InvalidDiskConfig);
        }
        let count = config.memory_bytes / size;
        if count <= OVERHEAD || count > Semaphore::MAX_PERMITS {
            return Err(Error::InvalidDiskConfig);
        }
        Ok(Self {
            config,
            slots: Arc::new(Semaphore::new(count)),
            count,
        })
    }

    #[cfg(test)]
    pub(crate) fn shares_slots_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.slots, &other.slots)
    }

    // Reserve a whole pipeline atomically. Partial reservations can deadlock
    // multiple producers holding unfinished blocks while waiting for space.
    pub(super) async fn reserve(
        &self,
        limit: &mut u16,
        cancel: &CancellationToken,
    ) -> Result<Buffers, Error> {
        *limit = usize::from(*limit).min(self.count - OVERHEAD) as u16;
        let slots = usize::from(*limit) + OVERHEAD;
        let permit = tokio::select! {biased;
            _=cancel.cancelled()=>return Err(Error::Cancelled),
            p=self.slots.clone().acquire_many_owned(slots as u32)=>p.map_err(|_|Error::WorkerFailed)?
        };
        Ok(Buffers {
            config: self.config,
            free: Mutex::new(Vec::with_capacity(slots)),
            allocations: AtomicU64::new(0),
            copies: AtomicU64::new(0),
            waits: AtomicU64::new(0),
            permit,
        })
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DiskStats {
    pub probe_time: Duration,
    pub publish_time: Duration,
    pub peak_write_bps: f64,
    pub verify_time: Duration,
    pub reserved_bytes: usize,
    pub preallocated_bytes: u64,
    pub assembly_allocations: u64,
    pub copied_bytes: u64,
    pub queue_stalls: u64,
    pub writes: u64,
    pub write_time: Duration,
    pub sync_time: Duration,
}

pub(super) struct Buffers {
    pub config: DiskConfig,
    free: Mutex<Vec<Vec<u8>>>,
    allocations: AtomicU64,
    pub copies: AtomicU64,
    pub waits: AtomicU64,
    permit: OwnedSemaphorePermit,
}
impl Buffers {
    pub fn into_shared(mut self, producers: usize) -> Arc<Self> {
        let excess = self
            .permit
            .num_permits()
            .saturating_sub(producers + OVERHEAD);
        if excess > 0 {
            drop(self.permit.split(excess));
        }
        Arc::new(self)
    }
    // A borrowed transport block occupies a payload slot too.
    pub fn release_spare(&self) {
        self.free.lock().unwrap().pop();
    }
    pub fn take(&self) -> Vec<u8> {
        if let Some(v) = self.free.lock().unwrap().pop() {
            return v;
        }
        self.allocations.fetch_add(1, Relaxed);
        Vec::with_capacity(self.config.block_bytes)
    }
    pub fn recycle(&self, mut v: Vec<u8>) {
        #[cfg(test)]
        if self.config.fresh {
            return;
        }
        v.clear();
        self.free.lock().unwrap().push(v);
    }
    pub fn reserved_bytes(&self) -> usize {
        self.permit.num_permits() * self.config.block_bytes
    }
    pub fn take_verify_buffer(&self) -> Vec<u8> {
        let mut free = self.free.lock().unwrap();
        let mut buf = free.pop().unwrap_or_else(|| {
            self.allocations.fetch_add(1, Relaxed);
            Vec::new()
        });
        // Release all remaining idle producer buffers so total allocation never
        // exceeds the job's reserved payload permit budget.
        free.clear();
        drop(free);
        let len = (self.config.block_bytes * 4)
            .min(1_048_576)
            .min(self.reserved_bytes());
        buf.resize(len, 0);
        buf
    }
    pub fn finish(&self, stats: &mut DiskStats) {
        stats.reserved_bytes = self.reserved_bytes();
        stats.assembly_allocations = self.allocations.load(Relaxed);
        stats.copied_bytes = self.copies.load(Relaxed);
        stats.queue_stalls = self.waits.load(Relaxed);
    }
}

pub(super) enum Block {
    Shared(Bytes),
    Owned(Vec<u8>),
}
impl AsRef<[u8]> for Block {
    fn as_ref(&self) -> &[u8] {
        match self {
            Self::Shared(b) => b,
            Self::Owned(v) => v,
        }
    }
}
#[derive(Clone)]
pub(super) struct Pipe {
    pub resume: Vec<(shared_types::DownloadSegment, u64)>,
    pub sender: mpsc::Sender<Message>,
    pub buffers: Arc<Buffers>,
    /// Global and per-task limits, each applied to every received chunk.
    pub limits: [crate::SpeedLimit; 2],
}

pub(super) fn prepare(
    file: &File,
    parent: &Path,
    length: Option<u64>,
    config: DiskConfig,
) -> Result<u64, Error> {
    let available = fs2::available_space(parent.canonicalize().map_err(disk("resolve volume"))?)
        .map_err(disk("query space"))?;
    let allocated = if file.metadata().map_err(disk("inspect partial"))?.len() > 0 {
        fs2::FileExt::allocated_size(file).map_err(disk("allocated size"))?
    } else {
        0
    };
    if length.unwrap_or(1).saturating_sub(allocated) > available {
        return Err(Error::Disk("available space", ErrorKind::StorageFull));
    }
    if let Some(n) = length.filter(|&n| n > 0 && config.preallocate) {
        if n > i64::MAX as u64 {
            return Err(Error::Disk("preallocate", ErrorKind::FileTooLarge));
        }
        fs2::FileExt::allocate(file, n).map_err(disk("preallocate"))?;
        return Ok(n);
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    #[test]
    fn rejects_invalid_capacity() {
        for (block_bytes, memory_bytes) in [
            (0, 0),
            (65535, 1 << 20),
            (98304, 1 << 20),
            (1 << 21, 1 << 25),
            (65536, 262143),
        ] {
            assert!(matches!(
                Budget::new(DiskConfig {
                    block_bytes,
                    memory_bytes,
                    ..Default::default()
                }),
                Err(Error::InvalidDiskConfig)
            ));
        }
    }
    #[tokio::test]
    async fn default_budget_admits_the_maximum_worker_count() {
        let b = Budget::new(DiskConfig::default()).unwrap();
        let mut limit = shared_types::DownloadConfig::MAX_WORKERS;
        let r = b
            .reserve(&mut limit, &CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(limit, shared_types::DownloadConfig::MAX_WORKERS);
        drop(r);
    }
    #[tokio::test]
    async fn reservation_is_atomic_cancellable_and_released() {
        let cfg = DiskConfig {
            memory_bytes: 8 * 65536,
            block_bytes: 65536,
            ..Default::default()
        };
        let b = Budget::new(cfg).unwrap();
        let token = CancellationToken::new();
        let mut n = 1;
        let a = b.reserve(&mut n, &token).await.unwrap();
        let c = b.reserve(&mut n, &token).await.unwrap();
        let wait = token.child_token();
        let mut workers = 8;
        let pending = b.reserve(&mut workers, &wait);
        tokio::pin!(pending);
        drop(a);
        tokio::select! {biased; _=&mut pending=>panic!("partial reservation"),_=tokio::task::yield_now()=>{}}
        wait.cancel();
        assert!(matches!(pending.await, Err(Error::Cancelled)));
        drop(c);
        let mut limit = 64;
        let all = b.reserve(&mut limit, &token).await.unwrap();
        assert_eq!(limit, 5);
        assert_eq!(all.permit.num_permits(), 8);
    }
    #[test]
    fn reservation_is_real_and_unknown_length_stays_empty() {
        let dir = tempfile::tempdir().unwrap();
        let f = partial(dir.path()).unwrap();
        let cfg = DiskConfig {
            preallocate: true,
            ..Default::default()
        };
        assert_eq!(prepare(f.as_file(), dir.path(), None, cfg), Ok(0));
        assert_eq!(f.as_file().metadata().unwrap().len(), 0);
        let n = 1048593;
        assert_eq!(prepare(f.as_file(), dir.path(), Some(n), cfg), Ok(n));
        assert_eq!(f.as_file().metadata().unwrap().len(), n);
        assert!(fs2::FileExt::allocated_size(f.as_file()).unwrap() >= n);
    }
    #[cfg(windows)]
    #[test]
    fn windows_sharing_and_access_errors() {
        let d = tempfile::tempdir().unwrap();
        let f = partial(d.path()).unwrap();
        let err = File::options().write(true).open(f.path()).unwrap_err();
        assert_eq!(
            disk("open")(err),
            Error::Disk("open", ErrorKind::WouldBlock)
        );
        let path = d.path().join("read.bin");
        std::fs::write(&path, b"ok").unwrap();
        let err = File::open(&path).unwrap().write_all(b"bad").unwrap_err();
        assert_eq!(
            disk("write")(err),
            Error::Disk("write", ErrorKind::PermissionDenied)
        );
        assert_eq!(std::fs::read(path).unwrap(), b"ok");
        for code in [39, 112] {
            assert_eq!(
                disk("write")(std::io::Error::from_raw_os_error(code)),
                Error::Disk("write", ErrorKind::StorageFull)
            );
        }
    }
    #[tokio::test]
    async fn verify_buffer_respects_reserved_budget_and_drops_spares() {
        let token = CancellationToken::new();
        let small = Budget::new(DiskConfig {
            block_bytes: 65_536,
            memory_bytes: 4 * 65_536,
            ..Default::default()
        })
        .unwrap();
        let mut limit = 1;
        let small_bufs = small
            .reserve(&mut limit, &token)
            .await
            .unwrap()
            .into_shared(1);
        for _ in 0..3 {
            small_bufs.recycle(vec![0; 65_536]);
        }
        let v = small_bufs.take_verify_buffer();
        assert_eq!(v.len(), 256 * 1024);
        assert!(v.len() <= small_bufs.reserved_bytes());
        assert!(small_bufs.free.lock().unwrap().is_empty());

        let large = Budget::new(DiskConfig {
            block_bytes: 256 * 1024,
            memory_bytes: 64 * 1024 * 1024,
            ..Default::default()
        })
        .unwrap();
        let mut limit = 8;
        let large_bufs = large
            .reserve(&mut limit, &token)
            .await
            .unwrap()
            .into_shared(8);
        for _ in 0..4 {
            large_bufs.recycle(vec![0; 256 * 1024]);
        }
        let v = large_bufs.take_verify_buffer();
        assert_eq!(v.len(), 1_048_576);
        assert!(v.len() <= large_bufs.reserved_bytes());
        assert!(large_bufs.free.lock().unwrap().is_empty());
    }
}
