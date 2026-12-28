//! Files a server sends with `Content-Encoding: gzip` whatever the request
//! asks for (ADR-031): the coded bytes are fetched in ranges, then expanded,
//! so the saved file is the one a browser would save.
use download_engine::{CancellationToken, Control, DownloadTask, Engine, Store, TransferOptions};
use flate2::{Compression, write::GzEncoder};
use sha2::{Digest, Sha256};
use shared_types::{DownloadConfig, DownloadError as Error};
use std::{
    io::Write,
    num::{NonZeroU16, NonZeroU64},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::SeqCst},
    },
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::watch,
};

fn original() -> Vec<u8> {
    // Large enough for several segments once compressed, not all one value.
    (0..3_000_000u32)
        .map(|i| (i.wrapping_mul(2654435761) >> 13) as u8 & 0x3f)
        .collect()
}
fn gzip(data: &[u8]) -> Vec<u8> {
    let mut e = GzEncoder::new(Vec::new(), Compression::fast());
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

struct Served {
    url: String,
    ranged: Arc<AtomicUsize>,
}

/// Serves `body` as a coded entity: strong ETag, byte ranges over the coded
/// bytes, and the given Content-Encoding on every response, as Overwolf's
/// CDN does.
async fn serve(body: Vec<u8>, coding: &'static str) -> Served {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "http://{}/OverwolfInstaller.exe",
        listener.local_addr().unwrap()
    );
    let body = Arc::new(body);
    let ranged = Arc::new(AtomicUsize::new(0));
    let count = ranged.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = listener.accept().await else {
                return;
            };
            let body = body.clone();
            let count = count.clone();
            tokio::spawn(async move {
                let mut head = Vec::new();
                let mut b = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") {
                    if s.read(&mut b).await.unwrap_or(0) == 0 {
                        return;
                    }
                    head.push(b[0]);
                }
                let text = String::from_utf8_lossy(&head).to_ascii_lowercase();
                let len = body.len();
                let range = text.lines().find_map(|l| {
                    let r = l.strip_prefix("range: bytes=")?;
                    let (a, z) = r.trim().split_once('-')?;
                    let a: usize = a.parse().ok()?;
                    let z: usize = z.parse().unwrap_or(len - 1).min(len - 1);
                    Some((a, z))
                });
                let common = format!(
                    "ETag: \"coded-1\"\r\nAccept-Ranges: bytes\r\nContent-Encoding: {coding}\r\n\
                     Content-Type: application/octet-stream\r\nConnection: close\r\n"
                );
                let (status, extra, slice) = match range {
                    Some((a, z)) => {
                        count.fetch_add(1, SeqCst);
                        (
                            "206 Partial Content",
                            format!("Content-Range: bytes {a}-{z}/{len}\r\n"),
                            &body[a..=z],
                        )
                    }
                    None => ("200 OK", String::new(), &body[..]),
                };
                let reply = format!(
                    "HTTP/1.1 {status}\r\n{common}{extra}Content-Length: {}\r\n\r\n",
                    slice.len()
                );
                let _ = s.write_all(reply.as_bytes()).await;
                if !text.starts_with("head ") {
                    let _ = s.write_all(slice).await;
                }
                let _ = s.shutdown().await;
            });
        }
    });
    Served { url, ranged }
}

fn task(url: &str, dir: &Path, segments: u16) -> DownloadTask {
    let config = DownloadConfig {
        max_segments: NonZeroU16::new(segments).unwrap(),
        max_retries: 0,
        ..Default::default()
    };
    DownloadTask::new(
        NonZeroU64::MIN,
        url,
        dir.join("OverwolfInstaller.exe"),
        config,
    )
    .unwrap()
}
fn options(expected: Option<[u8; 32]>) -> TransferOptions {
    TransferOptions {
        max_redirects: 2,
        expected_sha256: expected,
        additional_ca_pem: None,
        profile: Default::default(),
        speed_limit: Default::default(),
    }
}
fn files(dir: &Path) -> Vec<String> {
    dir.read_dir()
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

#[tokio::test]
async fn gzip_coded_file_is_fetched_in_ranges_and_saved_decoded() {
    let data = original();
    let digest: [u8; 32] = Sha256::digest(&data).into();
    let server = serve(gzip(&data), "gzip").await;
    let dir = tempfile::tempdir().unwrap();
    let mut t = task(&server.url, dir.path(), 4);
    let receipt = Engine::default()
        .download(
            &mut t,
            options(Some(digest)),
            CancellationToken::new(),
            watch::channel(None).0,
        )
        .await
        .unwrap();
    assert_eq!(receipt.sha256, digest, "the receipt names the saved bytes");
    assert_eq!(std::fs::read(&receipt.path).unwrap(), data);
    assert!(
        receipt.workers > 1,
        "coded bytes still download in parallel"
    );
    assert!(server.ranged.load(SeqCst) > 1);
    assert_eq!(files(dir.path()), ["OverwolfInstaller.exe"]);
}

#[tokio::test]
async fn journaled_jobs_decode_into_their_own_partial() {
    let data = original();
    let server = serve(gzip(&data), "gzip").await;
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("jobs.sqlite")).await.unwrap();
    store
        .insert(&task(&server.url, dir.path(), 4), None, 3)
        .await
        .unwrap();
    let receipt = store
        .run(
            &Engine::default(),
            1,
            None,
            Control::default(),
            watch::channel(None).0,
        )
        .await
        .unwrap();
    assert_eq!(std::fs::read(&receipt.path).unwrap(), data);
    assert_eq!(store.list().await.unwrap()[0].state, "Completed");
    // Reopening runs recovery: the published file must match the journal.
    let store = Store::open(dir.path().join("jobs.sqlite")).await.unwrap();
    assert_eq!(store.list().await.unwrap()[0].state, "Completed");
    let mut names = files(dir.path());
    names.retain(|n| !n.starts_with("jobs.sqlite"));
    assert_eq!(names, ["OverwolfInstaller.exe"]);
}

#[tokio::test]
async fn a_corrupt_gzip_body_fails_and_leaves_no_file() {
    let mut coded = gzip(&original());
    let mid = coded.len() / 2;
    coded[mid] ^= 0x55;
    let server = serve(coded, "gzip").await;
    let dir = tempfile::tempdir().unwrap();
    let mut t = task(&server.url, dir.path(), 4);
    let r = Engine::default()
        .download(
            &mut t,
            options(None),
            CancellationToken::new(),
            watch::channel(None).0,
        )
        .await;
    assert!(matches!(r, Err(Error::Integrity)), "{:?}", r.err());
    assert!(files(dir.path()).is_empty());
}

#[tokio::test]
async fn other_codings_are_refused_rather_than_saved_coded() {
    let server = serve(b"compressed by brotli".to_vec(), "br").await;
    let dir = tempfile::tempdir().unwrap();
    let mut t = task(&server.url, dir.path(), 1);
    let r = Engine::default()
        .download(
            &mut t,
            options(None),
            CancellationToken::new(),
            watch::channel(None).0,
        )
        .await;
    assert!(matches!(r, Err(Error::InvalidResponse(_))), "{:?}", r.err());
    assert!(files(dir.path()).is_empty());
}
