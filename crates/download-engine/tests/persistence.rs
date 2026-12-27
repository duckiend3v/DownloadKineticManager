#[path = "ranges/origin.rs"]
mod origin;
use download_engine::{
    Control, DiskConfig, DownloadTask, DynamicConfig, Engine, Progress, Receipt, Store,
};
use origin::Origin;
use sha2::{Digest, Sha256};
use shared_types::{DownloadConfig, DownloadError as Error};
use std::{
    num::{NonZeroU16, NonZeroU64},
    path::PathBuf,
    sync::atomic::Ordering::SeqCst,
    time::Duration,
};
use tokio::sync::watch;

const LEN: u64 = 3 * 1024 * 1024 + 71;
fn source(revision: bool) -> Vec<u8> {
    let mut data = origin::pattern();
    if revision {
        for b in &mut data {
            *b ^= 0xa5
        }
    }
    data.into_iter().cycle().take(LEN as usize).collect()
}

struct Case {
    dir: tempfile::TempDir,
    server: Origin,
    store: Store,
    engine: Engine,
}
impl Case {
    async fn new(mode: &'static str, workers: u16, signed: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let server = Origin::new(mode, LEN).await;
        let store = Store::open(dir.path().join("jobs.sqlite")).await.unwrap();
        let url = format!(
            "{}{}",
            server.url,
            if signed { "?secret_signature" } else { "" }
        );
        let config = DownloadConfig {
            max_segments: NonZeroU16::new(workers).unwrap(),
            max_retries: 0,
            ..Default::default()
        };
        let task =
            DownloadTask::new(NonZeroU64::MIN, &url, dir.path().join("out.bin"), config).unwrap();
        let expected = if signed {
            Some(Sha256::digest(source(false)).into())
        } else {
            None
        };
        store.insert(&task, expected, 3).await.unwrap();
        let engine = Engine::default()
            .with_disk(DiskConfig {
                preallocate: true,
                ..Default::default()
            })
            .unwrap();
        Self {
            dir,
            server,
            store,
            engine,
        }
    }
    fn db(&self) -> PathBuf {
        self.dir.path().join("jobs.sqlite")
    }
    fn out(&self) -> PathBuf {
        self.dir.path().join("out.bin")
    }
    fn part(&self) -> Option<PathBuf> {
        self.dir
            .path()
            .read_dir()
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.extension().is_some_and(|s| s == "part"))
    }
    async fn info(&self) -> download_engine::JobInfo {
        self.store.list().await.unwrap().remove(0)
    }
    async fn reopen(&mut self) {
        self.server.stats.intervals.lock().unwrap().clear();
        self.store = Store::open(self.db()).await.unwrap();
    }
    async fn stop(&self, delete: Option<bool>, signed: bool) -> u64 {
        let ctl = Control::default();
        let (tx, mut rx) = watch::channel(None::<Progress>);
        let url = signed.then(|| format!("{}?secret_signature", self.server.url));
        let running = self.store.run(&self.engine, 1, url, ctl.clone(), tx);
        let trigger = async {
            rx.wait_for(|p| p.is_some_and(|s| s.bytes.written() > 0))
                .await
                .unwrap();
            let busy = self.store.cancel(1, true).await;
            assert!(
                matches!(busy, Err(Error::Busy)),
                "cancel while running: {busy:?}"
            );
            match delete {
                Some(value) => ctl.cancel(value),
                None => ctl.pause(),
            }
        };
        let (r, ()) = tokio::time::timeout(Duration::from_secs(10), async {
            tokio::join!(running, trigger)
        })
        .await
        .unwrap();
        let info = self.info().await;
        if delete.is_some() {
            assert!(matches!(r, Err(Error::Cancelled)));
            assert_eq!(info.state, "Cancelled");
        } else {
            assert!(matches!(r, Err(Error::Paused)));
            assert_eq!(info.state, "Paused");
            assert!(
                (1..LEN).contains(&info.written),
                "paused with {} of {LEN} bytes",
                info.written
            );
        }
        assert!(!self.out().exists());
        info.written
    }
    async fn run(&self, url: Option<String>) -> Result<Receipt, Error> {
        self.store
            .run(
                &self.engine,
                1,
                url,
                Control::default(),
                watch::channel(None).0,
            )
            .await
    }
    fn requested(&self) -> u64 {
        self.server
            .stats
            .intervals
            .lock()
            .unwrap()
            .iter()
            .map(|(a, b)| b - a)
            .sum()
    }
    async fn verify(&self, new: bool) {
        let bytes = tokio::fs::read(self.out()).await.unwrap();
        assert_eq!(Sha256::digest(bytes), Sha256::digest(source(new)));
        assert_eq!(self.info().await.state, "Completed");
        assert!(self.part().is_none());
    }
}

#[tokio::test]
async fn replaced_partial_is_not_deleted_or_overwritten() {
    for delete in [true, false] {
        let c = Case::new("durable", 1, false).await;
        c.stop(None, false).await;
        let part = c.part().unwrap();
        let other = c.dir.path().join("other.bin");
        tokio::fs::write(&other, b"unrelated").await.unwrap();
        tokio::fs::remove_file(&part).await.unwrap();
        tokio::fs::rename(&other, &part).await.unwrap();
        if delete {
            c.store.cancel(1, true).await.unwrap();
        } else {
            c.run(None).await.unwrap();
            assert_eq!(tokio::fs::read(c.out()).await.unwrap(), source(false));
        }
        assert_eq!(tokio::fs::read(part).await.unwrap(), b"unrelated");
    }
}

#[tokio::test]
async fn hard_link_cannot_redirect_partial_writes() {
    let c = Case::new("durable", 1, false).await;
    c.stop(None, false).await;
    let part = c.part().unwrap();
    let other = c.dir.path().join("linked.bin");
    tokio::fs::hard_link(&part, &other).await.unwrap();
    let original = tokio::fs::read(&other).await.unwrap();
    c.run(None).await.unwrap();
    assert_eq!(tokio::fs::read(c.out()).await.unwrap(), source(false));
    assert_eq!(
        Sha256::digest(tokio::fs::read(other).await.unwrap()),
        Sha256::digest(original)
    );
}

#[tokio::test]
async fn invalid_probe_preserves_last_good_checkpoint() {
    let mut c = Case::new("durable", 1, false).await;
    let bytes = c.stop(None, false).await;
    c.server.stats.revision.store(4, SeqCst);
    assert!(matches!(c.run(None).await, Err(Error::InvalidResponse(_))));
    c.reopen().await;
    assert_eq!(c.info().await.written, bytes);
    c.server.stats.revision.store(0, SeqCst);
    c.run(None).await.unwrap();
    assert_eq!(c.requested(), LEN - bytes);
    c.verify(false).await;
}

#[tokio::test]
async fn v1_upgrade_validates_and_resumes_existing_segments() {
    let mut c = Case::new("durable", 2, false).await;
    let saved = c.stop(None, false).await;
    let db_path = c.db();
    tokio::task::spawn_blocking(move || {
        let db = rusqlite::Connection::open(db_path).unwrap();
        db.execute_batch(
            "ALTER TABLE tasks DROP COLUMN file_key;
            DELETE FROM migrations WHERE version=2; PRAGMA user_version=1;",
        )
        .unwrap();
    })
    .await
    .unwrap();
    c.reopen().await;
    assert_eq!(c.info().await.written, saved);
    c.run(None).await.unwrap();
    assert_eq!(c.requested(), LEN - saved);
    c.verify(false).await;
}

#[tokio::test]
async fn first_stop_wins_and_unknown_jobs_leave_no_lock() {
    let c = Case::new("durable", 1, false).await;
    assert!(c.store.cancel(987, true).await.is_err());
    assert!(!c.db().with_extension("sqlite.987.lock").exists());
    let control = Control::default();
    control.pause();
    control.cancel(true);
    let result = c
        .store
        .run(&c.engine, 1, None, control, watch::channel(None).0)
        .await;
    assert!(matches!(result, Err(Error::Paused)));
    assert_eq!(c.info().await.state, "Paused");
    assert_eq!(c.server.stats.probes.load(SeqCst), 0);
    c.run(None).await.unwrap();
    c.verify(false).await;
}

#[tokio::test]
async fn interrupted_publication_requires_consistent_durable_evidence() {
    for change in [
        "UPDATE checkpoints SET written=0",
        "UPDATE settings SET expected=zeroblob(32)",
    ] {
        let mut c = Case::new("normal", 1, false).await;
        c.run(None).await.unwrap();
        let part = c.dir.path().join(".velocitydm-pending.part");
        tokio::fs::rename(c.out(), &part).await.unwrap();
        let db = rusqlite::Connection::open(c.db()).unwrap();
        db.execute(
            "UPDATE tasks SET state='Finalizing', part=?",
            [part.to_str().unwrap()],
        )
        .unwrap();
        db.execute(change, []).unwrap();
        drop(db);
        c.reopen().await;
        assert_eq!(c.info().await.state, "Failed");
        assert!(!c.out().exists());
        assert!(part.exists());
    }
}

#[tokio::test]
async fn replacement_during_transfer_cannot_be_published() {
    let mut c = Case::new("durable", 1, false).await;
    let (tx, mut rx) = watch::channel(None::<Progress>);
    let run = c.store.run(&c.engine, 1, None, Control::default(), tx);
    let replace = async {
        rx.wait_for(|p| p.is_some_and(|p| p.bytes.written() > 0))
            .await
            .unwrap();
        let path = c.part().unwrap();
        tokio::fs::rename(&path, c.dir.path().join("moved.bin"))
            .await
            .unwrap();
        tokio::fs::write(&path, b"unrelated").await.unwrap();
    };
    let (r, ()) = tokio::join!(run, replace);
    assert!(matches!(r, Err(Error::Storage("managed file replaced"))));
    c.reopen().await;
    assert_ne!(c.info().await.state, "Completed");
    assert!(!c.out().exists());
    assert_eq!(
        tokio::fs::read(c.part().unwrap()).await.unwrap(),
        b"unrelated"
    );
}

#[tokio::test]
async fn resume_exact_suffixes_including_one_worker() {
    for workers in [1, 3] {
        let mut c = Case::new("durable", workers, false).await;
        if workers == 3 {
            c.engine = c.engine.with_dynamic(DynamicConfig::default());
        }
        let written = c.stop(None, false).await;
        c.reopen().await;
        let db = rusqlite::Connection::open(c.db()).unwrap();
        let mut q = db
            .prepare("SELECT cursor,stop FROM segments WHERE cursor<stop ORDER BY cursor")
            .unwrap();
        let suffixes = q
            .query_map([], |r| Ok((r.get::<_, u64>(0)?, r.get::<_, u64>(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        c.run(None).await.unwrap();
        assert_eq!(c.requested(), LEN - written);
        let mut actual = c.server.stats.intervals.lock().unwrap().clone();
        actual.sort_unstable();
        assert_eq!(actual, suffixes);
        c.verify(false).await;
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM history WHERE state='Completed'",
                [],
                |r| r.get::<_, u32>(0)
            )
            .unwrap(),
            1
        );
        tokio::fs::write(c.out(), b"short").await.unwrap();
        c.reopen().await;
        assert_ne!(c.info().await.state, "Completed");
    }
}

#[tokio::test]
async fn missing_or_corrupt_partial_is_never_trusted() {
    for missing in [true, false] {
        let mut c = Case::new("durable", 1, false).await;
        c.stop(None, false).await;
        let path = c.part().unwrap();
        if missing {
            tokio::fs::remove_file(path).await.unwrap()
        } else {
            use tokio::io::AsyncWriteExt;
            let mut f = tokio::fs::OpenOptions::new()
                .write(true)
                .open(path)
                .await
                .unwrap();
            f.write_all(b"corrupt").await.unwrap();
            f.sync_all().await.unwrap();
        }
        c.reopen().await;
        assert_eq!(c.info().await.written, 0);
        c.run(None).await.unwrap();
        assert_eq!(c.requested(), LEN);
        c.verify(false).await;
    }
}

#[tokio::test]
async fn changed_etag_modified_or_range_support_discards_old_bytes() {
    for rev in [1, 2, 3] {
        let mut c = Case::new("durable", 2, false).await;
        c.stop(None, false).await;
        c.server.stats.revision.store(rev, SeqCst);
        c.reopen().await;
        c.run(None).await.unwrap();
        assert_eq!(c.requested(), if rev == 3 { 0 } else { LEN });
        c.verify(rev == 1).await;
    }
}

#[tokio::test]
async fn signed_url_renewal_keeps_only_validated_bytes() {
    let mut c = Case::new("durable", 2, true).await;
    let written = c.stop(None, true).await;
    c.reopen().await;
    assert!(matches!(c.run(None).await, Err(Error::UrlRequired)));
    assert!(matches!(
        c.run(Some(format!("{}?expired", c.server.url))).await,
        Err(Error::UrlRequired)
    ));
    assert_eq!(c.info().await.state, "UrlRequired");
    assert_eq!(c.info().await.written, written);
    c.run(Some(format!("{}?renewed", c.server.url)))
        .await
        .unwrap();
    assert_eq!(c.requested(), LEN - written);
    c.verify(false).await;
    let db = rusqlite::Connection::open(c.db()).unwrap();
    assert!(
        db.query_row("SELECT source IS NULL FROM tasks", [], |r| r
            .get::<_, bool>(0))
            .unwrap()
    );
}
#[tokio::test]
async fn cancel_keeps_or_removes_managed_data() {
    for delete in [false, true] {
        let mut c = Case::new("durable", 1, false).await;
        c.stop(Some(delete), false).await;
        c.reopen().await;
        assert_eq!(c.part().is_none(), delete);
        assert!(c.run(None).await.is_err());
        c.store.cancel(1, true).await.unwrap();
        assert!(c.part().is_none());
    }
}
#[tokio::test]
async fn dropped_network_resumes_from_durable_cursor() {
    let mut c = Case::new("interrupt", 1, false).await;
    assert!(c.run(None).await.is_err());
    let n = c.info().await.written;
    assert!(n > 0 && n < LEN);
    assert!(!c.out().exists());
    c.reopen().await;
    c.run(None).await.unwrap();
    assert_eq!(c.requested(), LEN - n);
    c.verify(false).await;
}

#[tokio::test]
async fn migration_and_wal_reader_observe_only_committed_state() {
    let c = Case::new("normal", 1, false).await;
    let mut db = rusqlite::Connection::open(c.db()).unwrap();
    assert_eq!(
        db.query_row("SELECT count(*) FROM migrations", [], |r| r
            .get::<_, u32>(0))
            .unwrap(),
        2
    );
    let tx = db.transaction().unwrap();
    tx.execute("UPDATE tasks SET state='Running'", []).unwrap();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(1), c.info())
            .await
            .unwrap()
            .state,
        "Pending"
    );
    tx.rollback().unwrap();
    db.pragma_update(None, "user_version", 999).unwrap();
    assert!(matches!(
        Store::open(c.db()).await,
        Err(Error::Storage("unsupported schema"))
    ));
}

#[tokio::test]
async fn bad_expected_digest_cannot_mark_completed() {
    let c = Case::new("normal", 2, false).await;
    let db = rusqlite::Connection::open(c.db()).unwrap();
    db.execute("UPDATE settings SET expected=zeroblob(32)", [])
        .unwrap();
    assert!(matches!(c.run(None).await, Err(Error::Integrity)));
    assert_eq!(c.info().await.state, "Failed");
    assert_eq!(c.info().await.written, 0);
    assert!(!c.out().exists());
}

#[tokio::test]
async fn cli_starts_and_reopens_without_disclosing_signed_url() {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let server = Origin::new("normal", LEN).await;
    let url = format!("{}?signature=private", server.url);
    tokio::task::spawn_blocking(move || {
        let dir = tempfile::tempdir().unwrap();
        let cli = || {
            let mut c = Command::new(env!("CARGO_BIN_EXE_velocitydm-jobs"));
            c.current_dir(dir.path()).args(["--db", "jobs.sqlite"]);
            c
        };
        let mut child = cli()
            .args(["start", "7", "file.bin"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        writeln!(child.stdin.take().unwrap(), "{url}").unwrap();
        let result = child.wait_with_output().unwrap();
        assert!(
            result.status.success(),
            "{:?}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(!String::from_utf8_lossy(&result.stdout).contains("private"));
        assert!(!String::from_utf8_lossy(&result.stderr).contains("private"));
        let list = cli().arg("list").output().unwrap();
        let rows: serde_json::Value = serde_json::from_slice(&list.stdout).unwrap();
        assert_eq!(rows[0]["state"], "Completed");
        assert_eq!(rows[0]["needs_url"], false);
        assert_eq!(rows[0]["written"], LEN);
        assert_eq!(
            Sha256::digest(std::fs::read(dir.path().join("file.bin")).unwrap()),
            Sha256::digest(source(false))
        );
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn resume_with_span0_at_zero_and_nonzero_other_span_seeks_correctly() {
    // "durable" paces the body so the pause lands before the download ends.
    let mut c = Case::new("durable", 2, false).await;
    // Pause after writing into both spans, then rewind span 0 in SQLite while
    // leaving span 1 with committed bytes. On resume, prepare() hashes span 1,
    // leaving the OS file cursor past offset 0. Span 0 must seek back to 0.
    c.stop(None, false).await;
    let db = rusqlite::Connection::open(c.db()).unwrap();
    let empty_digest: [u8; 32] = Sha256::digest([]).into();
    let (s0_start, s0_stop): (i64, i64) = db
        .query_row(
            "SELECT start, stop FROM segments WHERE task=1 ORDER BY start LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(s0_start, 0);
    let (s1_start, s1_cursor): (i64, i64) = db
        .query_row(
            "SELECT start, cursor FROM segments WHERE task=1 ORDER BY start DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    // Ensure span 1 actually holds committed data (if the race stopped span 1
    // at its start, seed one 64 KiB block from source directly into the partial).
    let span1_written = if s1_cursor > s1_start {
        s1_cursor - s1_start
    } else {
        use std::io::{Seek, SeekFrom, Write};
        let part_path = c.part().unwrap();
        let data = source(false);
        let chunk = &data[s1_start as usize..(s1_start as usize) + 65_536];
        let mut f = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(part_path)
            .unwrap();
        f.seek(SeekFrom::Start(s1_start as u64)).unwrap();
        f.write_all(chunk).unwrap();
        f.sync_all().unwrap();
        let d1: [u8; 32] = Sha256::digest(chunk).into();
        db.execute(
            "UPDATE segments SET cursor=?1, digest=?2 WHERE task=1 AND start=?3",
            rusqlite::params![s1_start + 65_536, d1.as_slice(), s1_start],
        )
        .unwrap();
        65_536
    };
    assert!(s0_stop > 0 && span1_written > 0);
    db.execute(
        "UPDATE segments SET cursor=0, digest=?1 WHERE task=1 AND start=0",
        [empty_digest.as_slice()],
    )
    .unwrap();
    db.execute(
        "UPDATE checkpoints SET written=?1 WHERE task=1",
        [span1_written],
    )
    .unwrap();
    drop(db);
    c.reopen().await;
    c.run(None).await.unwrap();
    assert_eq!(c.info().await.state, "Completed");
    assert_eq!(
        Sha256::digest(std::fs::read(c.out()).unwrap()),
        Sha256::digest(source(false))
    );
}
