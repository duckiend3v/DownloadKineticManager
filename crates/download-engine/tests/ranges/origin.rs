use std::{
    io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering::SeqCst},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::{JoinHandle, JoinSet},
    time::{sleep, timeout},
};

// A non-power-of-two period makes misplaced chunks and 32-bit wrap observable.
pub fn pattern() -> Vec<u8> {
    (0..65521u32)
        .map(|i| (i.wrapping_mul(101) ^ (i >> 8)) as u8)
        .collect()
}
pub struct Origin {
    pub url: String,
    pub stats: Arc<Stats>,
    task: JoinHandle<()>,
}
#[derive(Default)]
pub struct Stats {
    pub revision: AtomicUsize,
    pub intervals: Mutex<Vec<(u64, u64)>>,
    pub active: AtomicUsize,
    pub peak: AtomicUsize,
    pub full: AtomicUsize,
    pub probes: AtomicUsize,
}
struct Active(Arc<Stats>);
impl Drop for Active {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, SeqCst);
    }
}
impl Drop for Origin {
    fn drop(&mut self) {
        self.task.abort()
    }
}
impl Origin {
    pub async fn new(mode: &'static str, len: u64) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/fixture.bin", listener.local_addr().unwrap());
        let stats = Arc::new(Stats::default());
        let shared = stats.clone();
        let data = Arc::new(pattern());
        let task = tokio::spawn(async move {
            let mut jobs = JoinSet::new();
            loop {
                while jobs.try_join_next().is_some() {}
                if jobs.len() >= 128 {
                    jobs.join_next().await;
                    continue;
                }
                let Ok((socket, _)) = listener.accept().await else {
                    break;
                };
                let stats = shared.clone();
                let data = data.clone();
                jobs.spawn(async move {
                    let _ = timeout(
                        Duration::from_secs(180),
                        serve(socket, mode, len, stats, &data),
                    )
                    .await;
                });
            }
        });
        Self { url, stats, task }
    }
}

async fn serve(
    mut stream: TcpStream,
    mode: &str,
    len: u64,
    stats: Arc<Stats>,
    data: &[u8],
) -> io::Result<()> {
    let mut buf = [0; 8192];
    let mut n = 0;
    while n < buf.len() && !buf[..n].ends_with(b"\r\n\r\n") {
        let read = stream.read(&mut buf[n..]).await?;
        if read == 0 {
            return Ok(());
        }
        n += read;
    }
    let request = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
    let range = request
        .lines()
        .find_map(|s| s.strip_prefix("range: bytes="));
    if request.contains("?expired ") {
        stream
            .write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await?;
        return Ok(());
    }
    let revision = stats.revision.load(SeqCst);
    let mode = if revision == 3 { "ignored" } else { mode };
    // Without a validator a part is a range request other than the probe.
    let pinned = request.contains("\r\nif-match: ")
        || request.contains("\r\nif-unmodified-since: ")
        || (matches!(mode, "absent" | "absent-grown" | "weak")
            && range.is_some_and(|r| r != "0-0"));
    // "dated*": no ETag, only Last-Modified with a later Date.
    let now = httpdate::fmt_http_date(std::time::SystemTime::now());
    let dated = format!("Last-Modified: Wed, 21 Oct 2015 07:28:00 GMT\r\nDate: {now}\r\n");
    let fresh = format!("Last-Modified: {now}\r\nDate: {now}\r\n");
    let changed;
    let data = if revision == 1 {
        changed = data.iter().map(|b| b ^ 0xa5).collect::<Vec<_>>();
        &changed[..]
    } else {
        data
    };
    if pinned
        && mode == "durable"
        && !request.contains(if revision == 1 {
            "\r\nif-range: \"v2\"\r\n"
        } else {
            "\r\nif-range: \"v1\"\r\n"
        })
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let tag = match mode {
        "dated" | "dated-changed" => dated.as_str(),
        "fresh" => fresh.as_str(),
        _ if revision == 1 => "ETag: \"v2\"\r\n",
        _ if revision == 2 => "ETag: \"v1\"\r\nLast-Modified: Wed, 21 Oct 2015 07:28:00 GMT\r\n",
        "weak" => "ETag: W/\"v1\"\r\n",
        "absent" | "absent-grown" => "",
        _ => "ETag: \"v1\"\r\n",
    };
    let full = format!(
        "HTTP/1.1 200 OK\r\n{tag}Accept-Ranges: bytes\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n"
    );
    if request.starts_with("head ") {
        stream.write_all(full.as_bytes()).await?;
        return Ok(());
    }
    let mut start = 0;
    let mut end = len;
    let mut header = full;
    let mut _active = None;
    let mut chaos_cut = false;
    if let Some(field) = range {
        let (a, b) = field.split_once('-').unwrap();
        start = a.parse().unwrap();
        end = b.parse::<u64>().unwrap() + 1;
        if !pinned {
            if field != "0-0" {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            stats.probes.fetch_add(1, SeqCst);
        } else {
            let index = {
                let mut seen = stats.intervals.lock().unwrap();
                seen.push((start, end));
                seen.len()
            };
            // "chaos": a fixed pseudo-random share of range requests fail,
            // the same way on every run (fault injection for stress tests).
            if mode == "chaos" {
                match index.wrapping_mul(2_654_435_761) % 20 {
                    0 => {
                        stream.write_all(b"HTTP/1.1 503 Busy\r\nRetry-After: 0\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await?;
                        return Ok(());
                    }
                    // Reset before any byte, then mid-body below.
                    1 => return Err(io::ErrorKind::ConnectionReset.into()),
                    2 | 3 => chaos_cut = true,
                    _ => {}
                }
            }
            let active = stats.active.fetch_add(1, SeqCst) + 1;
            stats.peak.fetch_max(active, SeqCst);
            _active = Some(Active(stats.clone()));
            sleep(Duration::from_millis(if start == 0 { 18 } else { 8 })).await;
        }
        let stolen = pinned && start > 0 && start < len.div_ceil(2) && mode.starts_with("steal");
        if stolen && mode == "steal429" {
            stream.write_all(b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 60\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await?;
            return Ok(());
        }
        if (stolen && mode == "steal200")
            || mode == "ignored"
            || (mode == "late" && pinned && start == 0)
        {
            start = 0;
            end = len;
        } else if mode == "probe416" && !pinned || pinned && matches!(mode, "416" | "resized") {
            let total = if mode == "resized" { len - 1 } else { len };
            stream.write_all(format!("HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await?;
            return Ok(());
        } else if pinned && matches!(mode, "412" | "429") {
            stream.write_all(format!("HTTP/1.1 {mode} Rejected\r\nRetry-After: 120\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await?;
            return Ok(());
        } else {
            let tag = match (pinned, mode) {
                (true, "stealchanged") if stolen => "ETag: \"v2\"\r\n",
                (true, "changed") if start == 0 => "ETag: \"v2\"\r\n",
                (true, "changed-retry") if start > 0 && start < 524289 => "ETag: \"v2\"\r\n",
                (true, "missing-tag") => "",
                (true, "dated-changed") if start > 0 => {
                    "Last-Modified: Thu, 22 Oct 2015 07:28:00 GMT\r\n"
                }
                (true, "encoded") => "ETag: \"v1\"\r\nContent-Encoding: gzip\r\n",
                _ => tag,
            };
            let first = if (pinned && mode == "wrong") || (!pinned && revision == 4) {
                start + 1
            } else {
                start
            };
            let count = end - start;
            // "absent-grown": a later part reports a different total.
            let total = if mode == "absent-grown" && start > 0 {
                len + 1
            } else {
                len
            };
            header = format!(
                "HTTP/1.1 206 Partial Content\r\n{tag}Content-Range: bytes {first}-{}/{total}\r\nContent-Length: {count}\r\nConnection: close\r\n\r\n",
                end - 1
            );
            if pinned && matches!(mode, "interrupt" | "exhaust" | "changed-retry") && start == 0 {
                end = 300000.min(end)
            }
            if stolen && mode == "stealretry" && start == 262144 {
                end = start + 300000;
            }
            if pinned && mode == "exhaust" && start > 0 {
                end = start
            }
            if chaos_cut {
                // Drop the connection a third of the way into the body.
                end = start + (end - start) / 3;
            }
        }
    } else {
        stats.full.fetch_add(1, SeqCst);
    }
    stream.write_all(header.as_bytes()).await?;
    if pinned && mode == "stall" {
        sleep(Duration::from_secs(5)).await;
    }
    let slow = pinned
        && end < len
        && ((mode.starts_with("steal") && start == 0)
            || (mode == "multiple" && start < len / 2 && end - start == len / 4));
    if mode == "stealcancel" && pinned && start > 0 && start < len.div_ceil(2) {
        sleep(Duration::from_millis(300)).await;
    }
    if slow {
        let boundary = start + 262144;
        while start < boundary {
            let pos = (start % data.len() as u64) as usize;
            let n = (boundary - start).min((data.len() - pos) as u64) as usize;
            stream.write_all(&data[pos..pos + n]).await?;
            start += n as u64;
        }
        sleep(Duration::from_millis(800)).await;
    }
    while start < end {
        // Pace every durable response (about 2.6 MB/s) so a test that
        // pauses or cancels after the first committed block still finds
        // the job running: since 1 MiB blocks the first commit comes a
        // third of the way through, and an unpinned first request was not
        // paced at all, so the rest could finish before the pause.
        if mode == "durable" {
            sleep(Duration::from_millis(25)).await;
        }
        let pos = (start % data.len() as u64) as usize;
        let size = (end - start).min((data.len() - pos) as u64) as usize;
        stream.write_all(&data[pos..pos + size]).await?;
        start += size as u64;
    }
    stream.shutdown().await
}
