use super::*;
use crate::{
    DiskConfig,
    origin::{Origin, pattern},
};
use std::{
    num::NonZeroU16,
    process::{Command, Stdio},
};

const SIZE: u64 = 12 * 1024 * 1024 + 131;
fn digest() -> [u8; 32] {
    let data = pattern();
    let mut hash = Sha256::new();
    for _ in 0..SIZE / data.len() as u64 {
        hash.update(&data)
    }
    hash.update(&data[..SIZE as usize % data.len()]);
    hash.finalize().into()
}
async fn setup(dir: &Path, url: &str) -> Store {
    let store = Store::open(dir.join("test.sqlite")).await.unwrap();
    let task = DownloadTask::new(
        NonZeroU64::MIN,
        url,
        dir.join("result.bin"),
        DownloadConfig {
            max_segments: NonZeroU16::new(3).unwrap(),
            ..Default::default()
        },
    )
    .unwrap();
    let expected = tokio::task::spawn_blocking(digest).await.unwrap();
    store.insert(&task, Some(expected), 3).await.unwrap();
    store
}
#[test]
#[ignore = "Only the kill_and_recover parent launches this process"]
fn crash_child() {
    let db = std::env::var_os("VDM_CRASH_DB").unwrap();
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let store = Store::open(db.into()).await.unwrap();
            store
                .run(
                    &Engine::default(),
                    1,
                    None,
                    Control::default(),
                    watch::channel(None).0,
                )
                .await
                .unwrap();
            panic!("missed fault barrier")
        });
}
async fn kill_at(point: &'static str) {
    let dir = tempfile::tempdir().unwrap();
    let server = Origin::new("normal", SIZE).await;
    let db = setup(dir.path(), &server.url).await.path;
    let marker = dir.path().join("barrier");
    let path = db.clone();
    tokio::task::spawn_blocking(move || {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "transfer::store::tests::crash_child",
                "--nocapture",
            ])
            .env("VDM_CRASH_DB", path)
            .env("VDM_CRASH_POINT", point)
            .env("VDM_CRASH_MARKER", &marker)
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        let start = Instant::now();
        while !marker.exists() && start.elapsed() < Duration::from_secs(20) {
            assert!(
                child.try_wait().unwrap().is_none(),
                "child exited before {point}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        child.kill().unwrap();
        let exit = child.wait().unwrap();
        assert!(!exit.success() && marker.exists(), "missed {point}");
    })
    .await
    .unwrap();
    let conn = Connection::open(&db).unwrap();
    let before: String = conn
        .query_row("SELECT state FROM tasks", [], |r| r.get(0))
        .unwrap();
    assert_ne!(before, "Completed");
    assert_eq!(
        conn.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "ok"
    );
    assert_eq!(
        conn.query_row("PRAGMA journal_mode", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "wal"
    );
    drop(conn);
    server.stats.intervals.lock().unwrap().clear();
    let store = Store::open(db).await.unwrap();
    let info = store.list().await.unwrap().remove(0);
    println!(
        "killed={point} persisted={before} recovered={} bytes={}",
        info.state, info.written
    );
    let out = dir.path().join("result.bin");
    if matches!(point, "intent" | "renamed") {
        assert_eq!(info.state, "Completed");
        assert!(server.stats.intervals.lock().unwrap().is_empty());
    } else {
        assert!(!out.exists());
        assert_eq!(info.state, "Paused");
        assert!((4 * 1024 * 1024..8 * 1024 * 1024).contains(&info.written));
        store
            .run(
                &Engine::default(),
                1,
                None,
                Control::default(),
                watch::channel(None).0,
            )
            .await
            .unwrap();
        assert_eq!(
            server
                .stats
                .intervals
                .lock()
                .unwrap()
                .iter()
                .map(|(a, b)| b - a)
                .sum::<u64>(),
            SIZE - info.written
        );
    }
    assert_eq!(store.list().await.unwrap()[0].state, "Completed");
    tokio::task::spawn_blocking(move || {
        let mut hash = Sha256::new();
        assert_eq!(
            std::io::copy(&mut File::open(out).unwrap(), &mut hash).unwrap(),
            SIZE
        );
        assert_eq!(<[u8; 32]>::from(hash.finalize()), digest());
    })
    .await
    .unwrap();
}
#[tokio::test]
async fn kill_and_recover() {
    for point in ["download", "checkpoint", "intent", "renamed"] {
        kill_at(point).await;
    }
}

#[tokio::test]
async fn identical_collision_does_not_claim_an_unrelated_file() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("jobs.sqlite");
    let store = Store::open(db_path.clone()).await.unwrap();
    let dest = dir.path().join("target.bin");
    let part = dir.path().join(".velocitydm-test.part");
    let task = DownloadTask::new(
        NonZeroU64::MIN,
        "http://localhost/file",
        dest.clone(),
        DownloadConfig::default(),
    )
    .unwrap();
    store.insert(&task, None, 1).await.unwrap();
    tokio::fs::write(&dest, b"abc").await.unwrap();
    tokio::fs::write(&part, b"abc").await.unwrap();
    let db = store.connect().unwrap();
    db.execute(
        "UPDATE tasks SET part=?,total=3,digest=?,state='Finalizing'",
        params![
            part.to_str().unwrap(),
            <[u8; 32]>::from(Sha256::digest(b"abc"))
        ],
    )
    .unwrap();
    checkpoint(&db, 1, 3).unwrap();
    drop(db);
    let reopened = Store::open(db_path.clone()).await.unwrap();
    assert_eq!(reopened.list().await.unwrap()[0].state, "Finalizing");
    assert!(part.exists());
    tokio::fs::rename(&dest, dir.path().join("other.bin"))
        .await
        .unwrap();
    let recovered = Store::open(db_path).await.unwrap();
    assert_eq!(recovered.list().await.unwrap()[0].state, "Completed");
    assert_eq!(tokio::fs::read(&dest).await.unwrap(), b"abc");
    assert!(!part.exists());
}
#[tokio::test]
async fn disk_full_preserves_previous_commit() {
    let dir = tempfile::tempdir().unwrap();
    let server = Origin::new("normal", SIZE).await;
    let store = setup(dir.path(), &server.url).await;
    let engine = Engine::default()
        .with_disk(DiskConfig {
            fail_after: Some(22),
            ..Default::default()
        })
        .unwrap();
    let r = store
        .run(&engine, 1, None, Control::default(), watch::channel(None).0)
        .await;
    assert!(matches!(
        r,
        Err(Error::Disk(_, std::io::ErrorKind::StorageFull))
    ));
    let info = store.list().await.unwrap().remove(0);
    assert_eq!(info.state, "Failed");
    assert!(info.written >= 4 * 1024 * 1024);
    assert!(!dir.path().join("result.bin").exists());
    server.stats.intervals.lock().unwrap().clear();
    let r = store
        .run(
            &Engine::default(),
            1,
            None,
            Control::default(),
            watch::channel(None).0,
        )
        .await
        .unwrap();
    assert_eq!(r.sha256, digest());
    assert_eq!(
        server
            .stats
            .intervals
            .lock()
            .unwrap()
            .iter()
            .map(|(a, b)| b - a)
            .sum::<u64>(),
        SIZE - info.written
    );
}
#[test]
fn redact_url_masks_credentials_tokens_and_fragments() {
    assert_eq!(
        redact_url("https://alice:secret@example.test/file.iso?token=abc&sig=xyz&bare#frag"),
        "https://example.test/file.iso?token=***&sig=***&***"
    );
    assert_eq!(
        redact_url("https://example.test/plain.bin"),
        "https://example.test/plain.bin"
    );
    assert_eq!(redact_url("not a url"), "[invalid URL]");
}
#[tokio::test]
async fn list_details_and_remove_enforce_terminal_state() {
    let dir = tempfile::tempdir().unwrap();
    let server = Origin::new("normal", SIZE).await;
    let store = setup(dir.path(), &server.url).await;
    let details = store.list_details().await.unwrap();
    assert_eq!(details.len(), 1);
    assert_eq!(details[0].file_name, "result.bin");
    assert_eq!(details[0].state, "Pending");
    assert!(matches!(store.remove(1).await, Err(Error::Busy)));

    let (ptx, _prx) = watch::channel(None);
    let (stx, srx) = watch::channel(Vec::new());
    let (mtx, mrx) = tokio::sync::oneshot::channel();
    store
        .run_with_telemetry(
            &Engine::default(),
            1,
            None,
            Control::default(),
            ptx,
            stx,
            mtx,
        )
        .await
        .unwrap();
    assert!(mrx.await.is_ok());
    let segs = srx.borrow().clone();
    assert!(!segs.is_empty());
    assert_eq!(segs.iter().map(|s| s.written).sum::<u64>(), SIZE);
    assert!(dir.path().join("result.bin").exists());
    store.remove(1).await.unwrap();
    assert!(store.list().await.unwrap().is_empty());
    assert!(dir.path().join("result.bin").exists());
}
