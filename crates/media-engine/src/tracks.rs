//! Whole video and audio files that a page's own player fetched by script.
//!
//! Players that feed MediaSource often fetch progressive MP4 files, or one
//! file per video and audio track, in byte ranges. The browser extension
//! reports the file URLs it saw, without their range parameters. Each file is
//! identified from its first bytes with FFprobe, so nothing depends on page
//! markup or a site's own data formats. Encrypted tracks are refused.
use crate::{
    Catalog, Choice, Kind, MediaError, Protocol, Result, Segment, Source, Track,
    fetch::{Auth, Fetcher},
    tools::Tools,
};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use url::Url;

/// Most files considered for one page.
pub const MAX_TRACKS: usize = 8;
/// Bytes read from each file to identify it.
pub const HEAD_LIMIT: u64 = 1024 * 1024;
/// Audio and video whose durations differ by more than this are not paired.
const PAIR_TOLERANCE: f64 = 1.5;

#[derive(Debug, Clone)]
pub struct TrackRef {
    pub url: Url,
    pub auth: Option<Arc<Auth>>,
}

/// Encryption signalled in ISO BMFF metadata: protected sample entries or a
/// PSSH box. Only boxes before the first `mdat` are scanned, so compressed
/// media data cannot cause a false match.
pub fn encrypted(head: &[u8]) -> bool {
    let mut at = 0usize;
    while at + 8 <= head.len() {
        let size = u32::from_be_bytes(head[at..at + 4].try_into().unwrap_or_default()) as usize;
        let kind = &head[at + 4..at + 8];
        if kind == b"mdat" {
            break;
        }
        let end = match size {
            0 => head.len(),
            1 if at + 16 <= head.len() => {
                let big = u64::from_be_bytes(head[at + 8..at + 16].try_into().unwrap_or_default());
                usize::try_from(big).map_or(head.len(), |b| at.saturating_add(b))
            }
            n if n >= 8 => at.saturating_add(n),
            _ => break,
        }
        .min(head.len());
        if kind == b"pssh"
            || head[at + 8..end]
                .windows(4)
                .any(|w| w == b"encv" || w == b"enca" || w == b"pssh")
        {
            return true;
        }
        at = end;
    }
    false
}

struct Info {
    kind: Kind,
    width: Option<u32>,
    height: Option<u32>,
    codecs: String,
    duration: Option<f64>,
}

static PROBE_ID: AtomicU64 = AtomicU64::new(0);

async fn identify(
    fetcher: &Fetcher,
    tools: &Tools,
    r: &TrackRef,
    cancel: &CancellationToken,
) -> Result<Option<Info>> {
    let head = fetcher
        .head(&r.url, r.auth.as_deref(), HEAD_LIMIT, cancel)
        .await?;
    if encrypted(&head) {
        return Err(MediaError::Protected("encrypted track"));
    }
    let path: PathBuf = std::env::temp_dir().join(format!(
        "dkm-probe-{}-{}.bin",
        std::process::id(),
        PROBE_ID.fetch_add(1, Ordering::Relaxed)
    ));
    tokio::fs::write(&path, &head).await.map_err(crate::io)?;
    let probed = tools.probe(&path, cancel).await;
    let _ = tokio::fs::remove_file(&path).await;
    // A file FFprobe cannot read from its start is not offered.
    let Ok(p) = probed else { return Ok(None) };
    let kind = match (p.video.is_empty(), p.audio.is_empty()) {
        (false, false) => Kind::Muxed,
        (false, true) => Kind::Video,
        (true, false) => Kind::Audio,
        (true, true) => return Ok(None),
    };
    Ok(Some(Info {
        kind,
        width: p.width,
        height: p.height,
        codecs: p
            .video
            .iter()
            .chain(&p.audio)
            .cloned()
            .collect::<Vec<_>>()
            .join(","),
        duration: p.duration,
    }))
}

/// Identify the files and offer them as choices. IDs follow the order of
/// `refs`, so the same list always yields the same IDs.
pub async fn inspect(
    fetcher: &Fetcher,
    tools: &Tools,
    refs: &[TrackRef],
    cancel: &CancellationToken,
) -> Result<Catalog> {
    if refs.is_empty() || refs.len() > MAX_TRACKS {
        return Err(MediaError::Selection);
    }
    let mut set = JoinSet::new();
    for (i, r) in refs.iter().enumerate() {
        let (f, t, r, c) = (fetcher.clone(), tools.clone(), r.clone(), cancel.clone());
        set.spawn(async move { (i, identify(&f, &t, &r, &c).await) });
    }
    let mut found: Vec<(usize, Info)> = vec![];
    while let Some(joined) = set.join_next().await {
        match joined {
            Ok((i, Ok(Some(info)))) => found.push((i, info)),
            Ok((_, Err(e @ (MediaError::Protected(_) | MediaError::Cancelled)))) => {
                set.abort_all();
                return Err(e);
            }
            Ok((_, Ok(None) | Err(_))) => {}
            Err(_) => return Err(MediaError::Cancelled),
        }
    }
    found.sort_by_key(|(i, _)| *i);
    let mut choices: Vec<Choice> = found
        .into_iter()
        .map(|(i, info)| Choice {
            id: format!("t{i}"),
            kind: info.kind,
            bandwidth: None,
            width: info.width,
            height: info.height,
            codecs: Some(info.codecs).filter(|c| !c.is_empty()),
            mime: None,
            language: None,
            name: None,
            audio_group: None,
            group: None,
            default: false,
            duration: info.duration,
            source: Source::Track(Track {
                kind: info.kind,
                init: None,
                segments: vec![Segment {
                    url: refs[i].url.to_string(),
                    range: None,
                }],
                duration: info.duration,
                auth: refs[i].auth.clone(),
            }),
        })
        .collect();
    pair(&mut choices);
    if choices.is_empty() {
        return Err(MediaError::Unsupported("no playable track"));
    }
    let duration = choices
        .iter()
        .filter_map(|c| match &c.source {
            Source::Track(t) => t.duration,
            Source::Playlist(_) => None,
        })
        .reduce(f64::max);
    Ok(Catalog {
        protocol: Protocol::Tracks,
        duration,
        choices,
    })
}

fn duration(c: &Choice) -> Option<f64> {
    match &c.source {
        Source::Track(t) => t.duration,
        Source::Playlist(_) => None,
    }
}

/// A page can hold several videos. Pair each video-only track with the audio
/// track of the closest duration; a video with no audio of similar length
/// gets none rather than another video's sound.
fn pair(choices: &mut [Choice]) {
    let audio: Vec<(String, Option<f64>)> = choices
        .iter()
        .filter(|c| c.kind == Kind::Audio)
        .map(|c| (c.id.clone(), duration(c)))
        .collect();
    if audio.is_empty() {
        return;
    }
    for c in choices.iter_mut() {
        if c.kind == Kind::Audio {
            c.group = Some(c.id.clone());
            continue;
        }
        if c.kind != Kind::Video {
            continue;
        }
        let Some(d) = duration(c) else { continue };
        let best = audio
            .iter()
            .filter_map(|(id, a)| a.map(|a| (id, (a - d).abs())))
            .filter(|(_, diff)| *diff <= PAIR_TOLERANCE)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        // An unknown group selects no audio; see `Catalog::select`.
        c.audio_group = Some(best.map_or_else(|| "none".into(), |(id, _)| id.clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn choice(id: &str, kind: Kind, d: Option<f64>) -> Choice {
        Choice {
            id: id.into(),
            kind,
            bandwidth: None,
            width: None,
            height: None,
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
                duration: d,
                auth: None,
            }),
        }
    }
    #[test]
    fn encryption_is_found_in_metadata_but_not_in_media_data() {
        let boxed = |kind: &[u8], body: &[u8]| {
            let mut b = ((body.len() + 8) as u32).to_be_bytes().to_vec();
            b.extend_from_slice(kind);
            b.extend_from_slice(body);
            b
        };
        let ftyp = boxed(b"ftyp", b"isom\0\0\0\0");
        let clear = [
            ftyp.clone(),
            boxed(b"moov", b"..avc1..mp4a.."),
            boxed(b"mdat", b"xxencvxxpssh"),
        ]
        .concat();
        assert!(!encrypted(&clear));
        let protected = [ftyp.clone(), boxed(b"moov", b"..trak..encv..")].concat();
        assert!(encrypted(&protected));
        let pssh = [ftyp, boxed(b"pssh", b"\0\0\0\0")].concat();
        assert!(encrypted(&pssh));
        assert!(!encrypted(b"\x1aE\xdf\xa3webm"));
    }
    #[test]
    fn video_tracks_pair_with_audio_of_the_same_length_only() {
        let mut c = vec![
            choice("t0", Kind::Video, Some(81.0)),
            choice("t1", Kind::Audio, Some(81.2)),
            choice("t2", Kind::Video, Some(30.0)),
            choice("t3", Kind::Audio, Some(12.0)),
            choice("t4", Kind::Video, Some(12.5)),
        ];
        pair(&mut c);
        let cat = Catalog {
            protocol: Protocol::Tracks,
            duration: None,
            choices: c,
        };
        let pick = |v: &str| {
            cat.select(&crate::Selection {
                video: Some(v.into()),
                ..Default::default()
            })
            .unwrap()
            .iter()
            .map(|c| c.id.clone())
            .collect::<Vec<_>>()
        };
        assert_eq!(pick("t0"), ["t0", "t1"]);
        assert_eq!(pick("t2"), ["t2"]);
        assert_eq!(pick("t4"), ["t4", "t3"]);
    }
}
