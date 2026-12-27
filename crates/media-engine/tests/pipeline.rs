//! End-to-end media pipeline against a local HTTP server and fixtures that
//! FFmpeg synthesises from test sources (no third-party content).
use media_engine::{
    Kind, MediaError, Protocol, Selection,
    fetch::{Auth, Fetcher},
    job::{self, Options, Progress, Stage},
    tools::Tools,
    tracks::{self, TrackRef},
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::watch,
};
use tokio_util::sync::CancellationToken;
use url::Url;

// ---------- fixtures ----------

struct Fixtures {
    dir: PathBuf,
    tools: Tools,
}

fn tools() -> Option<Tools> {
    match Tools::locate(None) {
        Ok(t) => Some(t),
        Err(_) if std::env::var_os("DKM_REQUIRE_FFMPEG").is_some() => {
            panic!("FFmpeg and FFprobe are required")
        }
        Err(_) => {
            eprintln!(
                "SKIP: FFmpeg/FFprobe not on PATH (set DKM_REQUIRE_FFMPEG=1 to fail instead)"
            );
            None
        }
    }
}

fn ffmpeg(t: &Tools, dir: &Path, args: &[&str]) {
    let out = Command::new(&t.ffmpeg)
        .current_dir(dir)
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "ffmpeg {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn fixtures() -> Option<&'static Fixtures> {
    static F: OnceLock<Option<Fixtures>> = OnceLock::new();
    F.get_or_init(|| {
        let tools = tools()?;
        let dir = std::env::temp_dir().join(format!("dkm-media-fixtures-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let t = &tools;
        // 6 s synthetic source, one keyframe per second.
        ffmpeg(t, &dir, &["-f", "lavfi", "-i", "testsrc2=size=320x180:rate=25:duration=6", "-f", "lavfi", "-i", "sine=frequency=440:duration=6",
            "-c:v", "mpeg4", "-q:v", "6", "-g", "25", "-c:a", "aac", "-b:a", "64k", "-shortest", "src.mp4"]);
        ffmpeg(t, &dir, &["-f", "lavfi", "-i", "testsrc2=size=160x90:rate=25:duration=6", "-c:v", "mpeg4", "-g", "25", "lo.mp4"]);
        // HLS (MPEG-TS): master with a video variant and a separate audio group.
        std::fs::create_dir_all(dir.join("hls")).unwrap();
        ffmpeg(t, &dir.join("hls"), &["-i", "../src.mp4", "-map", "0:v", "-map", "0:a", "-c", "copy", "-bsf:v", "dump_extra", "-f", "hls", "-hls_time", "1",
            "-hls_playlist_type", "vod", "-var_stream_map", "v:0,agroup:aud a:0,agroup:aud,default:yes",
            "-master_pl_name", "master.m3u8", "-hls_segment_filename", "s_%v_%03d.ts", "p_%v.m3u8"]);
        // HLS muxed TS, single media playlist.
        std::fs::create_dir_all(dir.join("muxed")).unwrap();
        ffmpeg(t, &dir.join("muxed"), &["-i", "../src.mp4", "-c", "copy", "-bsf:v", "dump_extra", "-f", "hls", "-hls_time", "1", "-hls_playlist_type", "vod",
            "-hls_segment_filename", "m_%03d.ts", "index.m3u8"]);
        // HLS fMP4 in one file addressed by byte ranges and EXT-X-MAP.
        std::fs::create_dir_all(dir.join("ranged")).unwrap();
        ffmpeg(t, &dir.join("ranged"), &["-i", "../src.mp4", "-c", "copy", "-f", "hls", "-hls_time", "1", "-hls_playlist_type", "vod",
            "-hls_segment_type", "fmp4", "-hls_flags", "single_file", "-hls_fmp4_init_filename", "init.mp4", "index.m3u8"]);
        // DASH with SegmentTimeline and with plain $Number$ templates.
        for (name, timeline) in [("dash", "1"), ("dashnum", "0")] {
            std::fs::create_dir_all(dir.join(name)).unwrap();
            ffmpeg(t, &dir.join(name), &["-i", "../src.mp4", "-i", "../lo.mp4", "-map", "0:v", "-map", "1:v", "-map", "0:a", "-c", "copy", "-f", "dash",
                "-seg_duration", "1", "-use_template", "1", "-use_timeline", timeline, "-adaptation_sets", "id=0,streams=v id=1,streams=a", "manifest.mpd"]);
        }
        // Whole per-track files, as MediaSource players fetch them by script.
        std::fs::create_dir_all(dir.join("tracks")).unwrap();
        let frag = "frag_keyframe+empty_moov+default_base_moof";
        ffmpeg(t, &dir.join("tracks"), &["-i", "../src.mp4", "-map", "0:v", "-c", "copy", "-movflags", frag, "v.mp4"]);
        ffmpeg(t, &dir.join("tracks"), &["-i", "../src.mp4", "-map", "0:a", "-c", "copy", "-movflags", frag, "a.mp4"]);
        ffmpeg(t, &dir.join("tracks"), &["-i", "../src.mp4", "-c", "copy", "-movflags", "+faststart", "m.mp4"]);
        ffmpeg(t, &dir.join("tracks"), &["-f", "lavfi", "-i", "sine=frequency=220:duration=3", "-c:a", "aac", "-movflags", frag, "short.mp4"]);
        let mut enc = b"\0\0\0\x10ftypisom\0\0\0\0\0\0\0\x10moovencv\0\0\0\0".to_vec();
        enc.extend_from_slice(&[0; 64]);
        std::fs::write(dir.join("tracks/enc.mp4"), enc).unwrap();
        std::fs::write(dir.join("drm.mpd"), r#"<MPD type="static" mediaPresentationDuration="PT6S"><Period><AdaptationSet mimeType="video/mp4"><ContentProtection schemeIdUri="urn:mpeg:dash:mp4protection:2011" value="cenc"/><Representation id="v"><BaseURL>v.mp4</BaseURL></Representation></AdaptationSet></Period></MPD>"#).unwrap();
        std::fs::write(dir.join("aes.m3u8"), "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\"\n#EXTINF:1,\nmuxed/m_000.ts\n#EXT-X-ENDLIST\n").unwrap();
        std::fs::write(dir.join("live.m3u8"), "#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXTINF:1,\nmuxed/m_000.ts\n").unwrap();
        Some(Fixtures { dir, tools })
    })
    .as_ref()
}

/// Per-stream MD5 of packet payloads, independent of container.
fn stream_hashes(t: &Tools, file: &Path, streams: &[&str]) -> Vec<String> {
    streams
        .iter()
        .map(|s| {
            let out = Command::new(&t.ffmpeg)
                .args(["-hide_banner", "-loglevel", "error", "-i"])
                .arg(file)
                .args([
                    "-map",
                    &format!("0:{s}:0"),
                    "-c",
                    "copy",
                    "-f",
                    "hash",
                    "-hash",
                    "md5",
                    "-",
                ])
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8(out.stdout).unwrap().trim().to_string()
        })
        .collect()
}

// ---------- server ----------

#[derive(Default)]
struct Rules {
    /// Remaining 503 responses per path, each with Retry-After: 0.
    flaky: HashMap<String, u32>,
    /// Paths that always answer 404.
    missing: Vec<String>,
    /// Paths answered slowly, to force out-of-order completion.
    slow: Vec<String>,
    hits: HashMap<String, u32>,
    ranged: u32,
    /// Cookie and Referer of the last request per path.
    headers: HashMap<String, (Option<String>, Option<String>)>,
    /// Paths answered with a redirect to another URL.
    redirects: HashMap<String, String>,
}
type Shared = Arc<Mutex<Rules>>;

async fn serve(root: PathBuf) -> (Url, Shared) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    let rules: Shared = Arc::default();
    let shared = rules.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = listener.accept().await else {
                return;
            };
            let (root, rules) = (root.clone(), rules.clone());
            tokio::spawn(async move {
                let mut buf = vec![0; 8192];
                let mut n = 0;
                while !buf[..n].windows(4).any(|w| w == b"\r\n\r\n") {
                    match s.read(&mut buf[n..]).await {
                        Ok(0) | Err(_) => return,
                        Ok(k) => n += k,
                    }
                }
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let target = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                let path = target
                    .split('?')
                    .next()
                    .unwrap()
                    .trim_start_matches('/')
                    .to_string();
                let range = req.lines().find_map(|l| {
                    l.to_ascii_lowercase()
                        .strip_prefix("range: bytes=")
                        .map(String::from)
                });
                let header = |name: &str| {
                    req.lines().find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.eq_ignore_ascii_case(name).then(|| v.trim().to_string())
                    })
                };
                let redirect = {
                    let mut r = rules.lock().unwrap();
                    r.headers
                        .insert(path.clone(), (header("cookie"), header("referer")));
                    r.redirects.get(&path).cloned()
                };
                if let Some(to) = redirect {
                    let _ = s
                        .write_all(format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes())
                        .await;
                    return;
                }
                let (status, delay) = {
                    let mut r = rules.lock().unwrap();
                    *r.hits.entry(path.clone()).or_default() += 1;
                    if range.is_some() {
                        r.ranged += 1;
                    }
                    let delay = r.slow.contains(&path);
                    if r.missing.contains(&path) {
                        (404, delay)
                    } else if let Some(left) = r.flaky.get_mut(&path).filter(|l| **l > 0) {
                        *left -= 1;
                        (503, delay)
                    } else {
                        (200, delay)
                    }
                };
                if delay {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                }
                let head = |code: &str, extra: &str, len: usize| {
                    format!(
                        "HTTP/1.1 {code}\r\nContent-Length: {len}\r\nConnection: close\r\n{extra}\r\n"
                    )
                };
                if status != 200 {
                    let code = if status == 404 {
                        "404 Not Found"
                    } else {
                        "503 Service Unavailable"
                    };
                    let _ = s
                        .write_all(head(code, "Retry-After: 0\r\n", 0).as_bytes())
                        .await;
                    return;
                }
                let Ok(data) = tokio::fs::read(root.join(&path)).await else {
                    let _ = s.write_all(head("404 Not Found", "", 0).as_bytes()).await;
                    return;
                };
                let (code, extra, body) = match range {
                    Some(r) => {
                        let (a, b) = r.trim().split_once('-').unwrap();
                        let a: usize = a.parse().unwrap();
                        let b: usize = b.parse::<usize>().unwrap().min(data.len() - 1);
                        (
                            "206 Partial Content",
                            format!("Content-Range: bytes {a}-{b}/{}\r\n", data.len()),
                            data[a..=b].to_vec(),
                        )
                    }
                    None => ("200 OK", String::new(), data),
                };
                let _ = s.write_all(head(code, &extra, body.len()).as_bytes()).await;
                let _ = s.write_all(&body).await;
            });
        }
    });
    (base, shared)
}

// ---------- helpers ----------

struct Run {
    output: PathBuf,
    progress: Vec<Progress>,
}

async fn download(
    base: &Url,
    manifest: &str,
    sel: Selection,
    work: &Path,
    dest: &Path,
    cancel: &CancellationToken,
) -> Result<Run, MediaError> {
    let f = fixtures().unwrap();
    let fetcher = Fetcher::new(3)
        .unwrap()
        .with_backoff(Duration::from_millis(10));
    let catalog = job::inspect(&fetcher, &base.join(manifest).unwrap(), cancel).await?;
    let plan = job::plan(&fetcher, &catalog, &sel, cancel).await?;
    run_plan(&fetcher, &f.tools, &plan, work, dest, cancel).await
}

async fn run_plan(
    fetcher: &Fetcher,
    tools: &Tools,
    plan: &job::Plan,
    work: &Path,
    dest: &Path,
    cancel: &CancellationToken,
) -> Result<Run, MediaError> {
    let (tx, mut rx) = watch::channel(Progress {
        stage: Stage::Downloading,
        done: 0,
        total: 0,
        bytes: 0,
    });
    let seen = tokio::spawn(async move {
        let mut v = vec![rx.borrow().clone()];
        while rx.changed().await.is_ok() {
            v.push(rx.borrow().clone());
        }
        v
    });
    let opts = Options {
        concurrency: 4,
        tick: Duration::from_millis(20),
    };
    let r = job::run(fetcher, tools, plan, work, dest, "clip", &opts, &tx, cancel).await;
    drop(tx);
    let progress = seen.await.unwrap();
    r.map(|output| Run { output, progress })
}

fn sel(video: Option<&str>, audio: Option<&str>, audio_only: bool) -> Selection {
    Selection {
        video: video.map(String::from),
        audio: audio.map(String::from),
        audio_only,
    }
}

fn check_progress(p: &[Progress]) {
    let last = p.last().unwrap();
    assert_eq!(last.stage, Stage::Completed);
    assert_eq!(last.done, last.total);
    assert!(last.bytes > 0);
    assert!(
        p.windows(2)
            .all(|w| w[1].done >= w[0].done && w[1].bytes >= w[0].bytes),
        "progress went backwards"
    );
}

// ---------- tests ----------

#[tokio::test(flavor = "multi_thread")]
async fn hls_separate_audio_is_merged_in_order_by_stream_copy() {
    let Some(f) = fixtures() else { return };
    let (base, rules) = serve(f.dir.clone()).await;
    // Delay early segments so later ones complete first.
    rules.lock().unwrap().slow = vec![
        "hls/s_0_000.ts".into(),
        "hls/s_0_001.ts".into(),
        "hls/s_1_000.ts".into(),
    ];
    let tmp = tempfile::tempdir().unwrap();
    let c = CancellationToken::new();
    let fetcher = Fetcher::new(3).unwrap();
    let catalog = job::inspect(&fetcher, &base.join("hls/master.m3u8").unwrap(), &c)
        .await
        .unwrap();
    let video = catalog
        .choices
        .iter()
        .find(|c| c.kind == media_engine::Kind::Video)
        .unwrap()
        .id
        .clone();
    let run = download(
        &base,
        "hls/master.m3u8",
        sel(Some(&video), None, false),
        &tmp.path().join("w"),
        tmp.path(),
        &c,
    )
    .await
    .unwrap();
    check_progress(&run.progress);
    assert_eq!(run.output.extension().unwrap(), "mp4");
    // TS packets carry in-band headers, so compare with the same HLS read locally.
    assert_eq!(
        stream_hashes(&f.tools, &run.output, &["v"]),
        stream_hashes(&f.tools, &f.dir.join("hls/p_0.m3u8"), &["v"])
    );
    assert_eq!(
        stream_hashes(&f.tools, &run.output, &["a"]),
        stream_hashes(&f.tools, &f.dir.join("src.mp4"), &["a"])
    );
    assert!(
        !tmp.path().join("w").exists(),
        "temporary files were left behind"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn hls_byte_ranges_with_map_and_audio_only_extraction() {
    let Some(f) = fixtures() else { return };
    let (base, rules) = serve(f.dir.clone()).await;
    let tmp = tempfile::tempdir().unwrap();
    let c = CancellationToken::new();
    let run = download(
        &base,
        "ranged/index.m3u8",
        sel(Some("0"), None, false),
        &tmp.path().join("w"),
        tmp.path(),
        &c,
    )
    .await
    .unwrap();
    assert!(
        rules.lock().unwrap().ranged >= 6,
        "segments were not fetched by range"
    );
    assert_eq!(
        stream_hashes(&f.tools, &run.output, &["v", "a"]),
        stream_hashes(&f.tools, &f.dir.join("src.mp4"), &["v", "a"])
    );
    let audio = download(
        &base,
        "muxed/index.m3u8",
        sel(Some("0"), None, true),
        &tmp.path().join("w2"),
        tmp.path(),
        &c,
    )
    .await
    .unwrap();
    assert_eq!(audio.output.extension().unwrap(), "m4a");
    let p = f.tools.probe(&audio.output, &c).await.unwrap();
    assert!(p.video.is_empty() && p.audio == ["aac"]);
    assert_eq!(
        stream_hashes(&f.tools, &audio.output, &["a"]),
        stream_hashes(&f.tools, &f.dir.join("src.mp4"), &["a"])
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn dash_timeline_and_number_templates_with_quality_selection() {
    let Some(f) = fixtures() else { return };
    let (base, _) = serve(f.dir.clone()).await;
    let c = CancellationToken::new();
    let fetcher = Fetcher::new(3).unwrap();
    for manifest in ["dash/manifest.mpd", "dashnum/manifest.mpd"] {
        let tmp = tempfile::tempdir().unwrap();
        let catalog = job::inspect(&fetcher, &base.join(manifest).unwrap(), &c)
            .await
            .unwrap();
        let mut videos: Vec<_> = catalog
            .choices
            .iter()
            .filter(|c| c.kind == media_engine::Kind::Video)
            .collect();
        videos.sort_by_key(|c| c.height);
        assert_eq!(
            videos.iter().map(|v| v.height).collect::<Vec<_>>(),
            [Some(90), Some(180)],
            "{manifest}"
        );
        let high = videos[1].id.clone();
        let run = download(
            &base,
            manifest,
            sel(Some(&high), None, false),
            &tmp.path().join("w"),
            tmp.path(),
            &c,
        )
        .await
        .unwrap();
        check_progress(&run.progress);
        let src = f.dir.join("src.mp4");
        assert_eq!(
            stream_hashes(&f.tools, &run.output, &["v"]),
            stream_hashes(&f.tools, &src, &["v"]),
            "{manifest}"
        );
        if manifest.starts_with("dash/") {
            // SegmentTimeline lists every segment: audio is bit-exact.
            assert_eq!(
                stream_hashes(&f.tools, &run.output, &["a"]),
                stream_hashes(&f.tools, &src, &["a"])
            );
        } else {
            // $Number$ templates follow the declared duration (PT6.0S), so
            // FFmpeg's trailing 23 ms audio segment is outside the period.
            let p = f.tools.probe(&run.output, &c).await.unwrap();
            assert_eq!(p.audio, ["aac"]);
            assert!((p.duration.unwrap() - 6.0).abs() < 0.1);
        }
        let low = download(
            &base,
            manifest,
            sel(Some(&videos[0].id), None, false),
            &tmp.path().join("w2"),
            tmp.path(),
            &c,
        )
        .await
        .unwrap();
        assert_eq!(
            stream_hashes(&f.tools, &low.output, &["v"]),
            stream_hashes(&f.tools, &f.dir.join("lo.mp4"), &["v"])
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn transient_errors_are_retried_and_permanent_ones_fail_cleanly() {
    let Some(f) = fixtures() else { return };
    let (base, rules) = serve(f.dir.clone()).await;
    rules.lock().unwrap().flaky =
        HashMap::from([("muxed/m_002.ts".into(), 2), ("muxed/index.m3u8".into(), 1)]);
    let tmp = tempfile::tempdir().unwrap();
    let c = CancellationToken::new();
    download(
        &base,
        "muxed/index.m3u8",
        sel(Some("0"), None, false),
        &tmp.path().join("w"),
        tmp.path(),
        &c,
    )
    .await
    .unwrap();
    assert_eq!(rules.lock().unwrap().hits["muxed/m_002.ts"], 3);

    let before = rules.lock().unwrap().hits["muxed/m_003.ts"];
    rules.lock().unwrap().missing = vec!["muxed/m_003.ts".into()];
    let out = tmp.path().join("out");
    let err = download(
        &base,
        "muxed/index.m3u8",
        sel(Some("0"), None, false),
        &tmp.path().join("w2"),
        &out,
        &c,
    )
    .await
    .err()
    .unwrap();
    assert_eq!(err, MediaError::Status(404));
    assert_eq!(
        rules.lock().unwrap().hits["muxed/m_003.ts"],
        before + 1,
        "404 must not be retried"
    );
    assert!(!out.exists(), "no output is published after a failure");
    // Only verified, complete segments carry the .seg name.
    for e in std::fs::read_dir(tmp.path().join("w2")).unwrap() {
        let p = e.unwrap().path();
        if p.extension().unwrap() == "seg" {
            let i: usize = p.file_stem().unwrap().to_str().unwrap()[3..]
                .parse()
                .unwrap();
            assert_eq!(
                std::fs::read(&p).unwrap(),
                std::fs::read(f.dir.join(format!("muxed/m_{i:03}.ts"))).unwrap()
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelled_job_resumes_without_refetching_completed_segments() {
    let Some(f) = fixtures() else { return };
    let (base, rules) = serve(f.dir.clone()).await;
    let tmp = tempfile::tempdir().unwrap();
    let work = tmp.path().join("w");
    let fetcher = Fetcher::new(3).unwrap();
    let c = CancellationToken::new();
    let catalog = job::inspect(&fetcher, &base.join("muxed/index.m3u8").unwrap(), &c)
        .await
        .unwrap();
    let plan = job::plan(&fetcher, &catalog, &sel(Some("0"), None, false), &c)
        .await
        .unwrap();
    tokio::fs::create_dir_all(&work).await.unwrap();
    plan.save(&work).await.unwrap();
    // Make the tail slow, then cancel while it is in flight.
    rules.lock().unwrap().slow = (3..6).map(|i| format!("muxed/m_{i:03}.ts")).collect();
    let cancel = CancellationToken::new();
    let stopper = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(150)).await;
        stopper.cancel();
    });
    let err = run_plan(&fetcher, &f.tools, &plan, &work, tmp.path(), &cancel)
        .await
        .err()
        .unwrap();
    assert_eq!(err, MediaError::Cancelled);
    let kept = std::fs::read_dir(&work)
        .unwrap()
        .filter(|e| e.as_ref().unwrap().path().extension().unwrap() == "seg")
        .count();
    assert!((1..6).contains(&kept), "kept {kept} segments");
    let before = rules.lock().unwrap().hits.clone();

    let resumed = job::Plan::load(&work).await.unwrap();
    assert_eq!(resumed, plan);
    let run = run_plan(
        &fetcher,
        &f.tools,
        &resumed,
        &work,
        tmp.path(),
        &CancellationToken::new(),
    )
    .await
    .unwrap();
    let first = run.progress.iter().find(|p| p.total > 0).unwrap();
    assert!(
        first.done as usize >= kept && first.bytes > 0,
        "resume starts from kept segments: {first:?}"
    );
    let after = rules.lock().unwrap().hits.clone();
    let refetched = (0..6)
        .filter(|i| {
            let k = format!("muxed/m_{i:03}.ts");
            after.get(&k) != before.get(&k)
        })
        .count();
    assert_eq!(
        refetched,
        6 - kept,
        "completed segments were downloaded again"
    );
    assert_eq!(
        stream_hashes(&f.tools, &run.output, &["v"]),
        stream_hashes(&f.tools, &f.dir.join("muxed/index.m3u8"), &["v"])
    );
    assert_eq!(
        stream_hashes(&f.tools, &run.output, &["a"]),
        stream_hashes(&f.tools, &f.dir.join("src.mp4"), &["a"])
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn protected_live_and_non_manifest_resources_are_refused() {
    let Some(f) = fixtures() else { return };
    let (base, rules) = serve(f.dir.clone()).await;
    let fetcher = Fetcher::new(1).unwrap();
    let c = CancellationToken::new();
    let inspect = |p: &str| {
        let u = base.join(p).unwrap();
        let fetcher = fetcher.clone();
        let c = c.clone();
        async move { job::inspect(&fetcher, &u, &c).await }
    };
    assert!(matches!(
        inspect("drm.mpd").await,
        Err(MediaError::Protected(_))
    ));
    assert!(matches!(
        inspect("aes.m3u8").await,
        Err(MediaError::Protected(_))
    ));
    assert!(
        !rules.lock().unwrap().hits.contains_key("key.bin"),
        "a key must never be requested"
    );
    let live = inspect("live.m3u8").await.err();
    assert_eq!(live, Some(MediaError::Live));
    assert!(matches!(
        inspect("src.mp4").await,
        Err(MediaError::Unsupported(_)) | Err(MediaError::Manifest(_))
    ));
}

#[tokio::test]
async fn script_fetched_tracks_are_identified_paired_and_merged_with_site_cookies() {
    let Some(f) = fixtures() else { return };
    let (base, rules) = serve(f.dir.join("tracks")).await;
    let (other, other_rules) = serve(f.dir.join("tracks")).await;
    // A redirect to another origin must not carry the cookie along.
    rules
        .lock()
        .unwrap()
        .redirects
        .insert("hop.mp4".into(), other.join("v.mp4").unwrap().to_string());
    let auth = Some(Arc::new(
        Auth::new(Some("sid=s3cret"), Some("https://site.example/watch")).unwrap(),
    ));
    let refs: Vec<TrackRef> = ["v.mp4", "a.mp4", "m.mp4", "short.mp4", "hop.mp4"]
        .iter()
        .map(|p| TrackRef {
            url: base.join(p).unwrap(),
            auth: auth.clone(),
        })
        .collect();
    let fetcher = Fetcher::new(2)
        .unwrap()
        .with_backoff(Duration::from_millis(10));
    let cancel = CancellationToken::new();
    let cache = tracks::ProbeCache::default();
    let catalog = tracks::inspect(
        &fetcher,
        &f.tools,
        &refs,
        &cache,
        Duration::from_secs(30),
        &cancel,
    )
    .await
    .unwrap();
    assert_eq!(catalog.protocol, Protocol::Tracks);
    let kinds: Vec<_> = catalog
        .choices
        .iter()
        .map(|c| (c.id.as_str(), c.kind, c.height))
        .collect();
    assert_eq!(
        kinds,
        [
            ("t0", Kind::Video, Some(180)),
            ("t1", Kind::Audio, None),
            ("t2", Kind::Muxed, Some(180)),
            ("t3", Kind::Audio, None),
            ("t4", Kind::Video, Some(180)),
        ]
    );
    {
        let r = rules.lock().unwrap();
        assert_eq!(
            r.headers["v.mp4"],
            (
                Some("sid=s3cret".into()),
                Some("https://site.example/watch".into())
            )
        );
        assert!(r.ranged >= 4, "files are identified from a byte range");
    }
    assert_eq!(other_rules.lock().unwrap().headers["v.mp4"].0, None);

    // The 6 s video pairs with the 6 s audio, not the 3 s one.
    let selection = sel(Some("t0"), None, false);
    let chosen: Vec<_> = catalog
        .select(&selection)
        .unwrap()
        .iter()
        .map(|c| c.id.clone())
        .collect();
    assert_eq!(chosen, ["t0", "t1"]);
    let plan = job::plan(&fetcher, &catalog, &selection, &cancel)
        .await
        .unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let run = run_plan(
        &fetcher,
        &f.tools,
        &plan,
        &tmp.path().join("w"),
        tmp.path(),
        &cancel,
    )
    .await
    .unwrap();
    let probe = f.tools.probe(&run.output, &cancel).await.unwrap();
    assert_eq!((probe.video.len(), probe.audio.len()), (1, 1));
    assert!((probe.duration.unwrap() - 6.0).abs() < 0.5);
    check_progress(&run.progress);
    // A second inspect is answered from the cache without reading files.
    let before = rules.lock().unwrap().ranged;
    let again = tracks::inspect(
        &fetcher,
        &f.tools,
        &refs,
        &cache,
        Duration::from_secs(30),
        &cancel,
    )
    .await
    .unwrap();
    assert_eq!(again.choices.len(), catalog.choices.len());
    assert_eq!(rules.lock().unwrap().ranged, before);
    // A slow file is skipped once the budget runs out; the rest is offered.
    rules.lock().unwrap().slow.push("slow.mp4".into());
    std::fs::copy(f.dir.join("tracks/m.mp4"), f.dir.join("tracks/slow.mp4")).unwrap();
    let slow = [
        TrackRef {
            url: base.join("slow.mp4").unwrap(),
            auth: None,
        },
        refs[2].clone(),
    ];
    let partial = tracks::inspect(
        &fetcher,
        &f.tools,
        &slow,
        &cache,
        Duration::from_millis(150),
        &cancel,
    )
    .await
    .unwrap();
    assert_eq!(
        partial
            .choices
            .iter()
            .map(|c| c.id.as_str())
            .collect::<Vec<_>>(),
        ["t1"]
    );
    // Saved plans never contain the cookie.
    plan.save(tmp.path()).await.unwrap();
    let saved = std::fs::read_to_string(tmp.path().join("plan.json")).unwrap();
    assert!(!saved.contains("s3cret") && !saved.contains("site.example"));

    // Encrypted tracks are refused, whatever else the page has.
    let enc = [
        refs[0].clone(),
        TrackRef {
            url: base.join("enc.mp4").unwrap(),
            auth: None,
        },
    ];
    assert!(matches!(
        tracks::inspect(
            &fetcher,
            &f.tools,
            &enc,
            &tracks::ProbeCache::default(),
            Duration::from_secs(30),
            &cancel
        )
        .await,
        Err(MediaError::Protected(_))
    ));
    // Nothing playable: refused rather than offered.
    let none = [TrackRef {
        url: base.join("missing.mp4").unwrap(),
        auth: None,
    }];
    assert!(matches!(
        tracks::inspect(
            &fetcher,
            &f.tools,
            &none,
            &cache,
            Duration::from_secs(30),
            &cancel
        )
        .await,
        Err(MediaError::Unsupported(_))
    ));
}

/// A downloaded "track" is untrusted: an ffconcat playlist named like a
/// media file must not make FFmpeg open a file next to it.
#[tokio::test]
async fn ffmpeg_refuses_playlists_disguised_as_media() {
    let Some(t) = tools() else { return };
    let dir = tempfile::tempdir().unwrap();
    ffmpeg(
        &t,
        dir.path(),
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=d=1",
            "-c:a",
            "aac",
            "private.m4a",
        ],
    );
    let evil = dir.path().join("track.mp4");
    std::fs::write(&evil, "ffconcat version 1.0\nfile private.m4a\n").unwrap();
    let cancel = CancellationToken::new();
    assert!(t.probe(&evil, &cancel).await.is_err());
    let out = dir.path().join("out.m4a");
    let r = t
        .remux(
            &[(evil, media_engine::Kind::Audio)],
            true,
            media_engine::tools::Container::M4a,
            &out,
            &cancel,
        )
        .await;
    assert!(r.is_err(), "{r:?}");
    assert!(!out.exists() || std::fs::metadata(&out).unwrap().len() == 0);
    // A real file still works through the same guard.
    let p = t
        .probe(&dir.path().join("private.m4a"), &cancel)
        .await
        .unwrap();
    assert_eq!(p.audio.len(), 1);
}
