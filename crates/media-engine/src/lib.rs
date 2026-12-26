//! Media detection and download for unprotected HLS, DASH and direct files.
//!
//! The crate parses manifests, resolves a chosen quality into ordered
//! segment lists, downloads segments with bounded parallelism, and uses an
//! external FFmpeg to remux by stream copy. It never decrypts content:
//! encrypted or DRM-signalled streams are reported as [`MediaError::Protected`].
//! It has no dependency on Tauri or a browser.
pub mod dash;
pub mod fetch;
pub mod hls;
pub mod job;
pub mod tools;
pub mod tracks;
mod xml;

use serde::{Deserialize, Serialize};
use url::Url;

/// Upper bound for a manifest body.
pub const MANIFEST_LIMIT: usize = 16 * 1024 * 1024;
/// Upper bound for segments in one track.
pub const MAX_SEGMENTS: usize = 200_000;

#[derive(Debug, thiserror::Error, Clone, PartialEq, Eq)]
pub enum MediaError {
    #[error("protected content is not supported: {0}")]
    Protected(&'static str),
    #[error("live streams are not supported")]
    Live,
    #[error("unsupported media: {0}")]
    Unsupported(&'static str),
    #[error("invalid manifest: {0}")]
    Manifest(String),
    #[error("invalid URL")]
    Url,
    #[error("HTTP status {0}")]
    Status(u16),
    #[error("network error: {0}")]
    Network(String),
    #[error("response does not match the request: {0}")]
    Mismatch(&'static str),
    #[error("too large")]
    TooLarge,
    #[error("unknown quality selection")]
    Selection,
    #[error("FFmpeg and FFprobe were not found")]
    ToolsMissing,
    #[error("FFmpeg failed: {0}")]
    Ffmpeg(String),
    #[error("output verification failed: {0}")]
    Verify(String),
    #[error("disk error: {0}")]
    Io(String),
    #[error("cancelled")]
    Cancelled,
    #[error("the same request is already being added")]
    Busy,
}
impl MediaError {
    /// Stable short code for IPC.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Protected(_) => "protected",
            Self::Live => "live",
            Self::Unsupported(_) => "unsupported",
            Self::Manifest(_) => "manifest",
            Self::Url => "url",
            Self::Status(_) => "status",
            Self::Network(_) => "network",
            Self::Mismatch(_) => "mismatch",
            Self::TooLarge => "tooLarge",
            Self::Selection => "selection",
            Self::ToolsMissing => "ffmpegMissing",
            Self::Ffmpeg(_) => "ffmpeg",
            Self::Verify(_) => "verify",
            Self::Io(_) => "disk",
            Self::Cancelled => "cancelled",
            Self::Busy => "busy",
        }
    }
}
pub(crate) fn io(e: std::io::Error) -> MediaError {
    MediaError::Io(e.kind().to_string())
}
pub type Result<T> = std::result::Result<T, MediaError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Protocol {
    Hls,
    Dash,
    /// Whole video and audio files that a page player fetched by script.
    Tracks,
}

/// What a choice carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// Video and audio in one stream.
    Muxed,
    Video,
    Audio,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ByteRange {
    pub start: u64,
    pub len: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Segment {
    pub url: String,
    pub range: Option<ByteRange>,
}

/// An ordered list of segments that concatenate into one playable stream.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub kind: Kind,
    pub init: Option<Segment>,
    pub segments: Vec<Segment>,
    pub duration: Option<f64>,
    /// Site cookies and referrer for this track. Held in memory only, never
    /// saved with the plan or logged.
    #[serde(skip)]
    pub auth: Option<std::sync::Arc<fetch::Auth>>,
}

/// Where the segments of a choice come from.
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    /// An HLS media playlist that still has to be fetched.
    Playlist(Url),
    /// A DASH representation, already resolved.
    Track(Track),
}

/// One selectable stream, as reported by the manifest.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub id: String,
    pub kind: Kind,
    pub bandwidth: Option<u64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub codecs: Option<String>,
    pub mime: Option<String>,
    pub language: Option<String>,
    pub name: Option<String>,
    /// HLS audio group required by a video variant.
    pub audio_group: Option<String>,
    /// HLS audio rendition group membership.
    pub group: Option<String>,
    pub default: bool,
    /// Seconds, when known per choice (page tracks).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
    #[serde(skip)]
    pub source: Source,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    pub protocol: Protocol,
    pub duration: Option<f64>,
    pub choices: Vec<Choice>,
}

/// A user's quality choice.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Selection {
    /// A muxed or video-only choice.
    pub video: Option<String>,
    /// An audio choice. Defaults to the matching HLS group default.
    pub audio: Option<String>,
    /// Keep only audio from a muxed choice.
    #[serde(default)]
    pub audio_only: bool,
}

/// Validate a manifest or segment URL. Query strings are allowed because
/// stream URLs commonly carry them; credentials and other schemes are not.
pub fn check_url(url: &Url) -> Result<()> {
    if !matches!(url.scheme(), "http" | "https")
        || !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.as_str().len() > 8192
    {
        return Err(MediaError::Url);
    }
    Ok(())
}

/// Resolve a reference against a base and validate it.
pub(crate) fn join(base: &Url, reference: &str) -> Result<Url> {
    let reference = reference.trim();
    if reference.is_empty() || reference.chars().any(char::is_control) {
        return Err(MediaError::Url);
    }
    let mut url = base.join(reference).map_err(|_| MediaError::Url)?;
    url.set_fragment(None);
    check_url(&url)?;
    Ok(url)
}

/// Hide the query and fragment, which often carry access tokens.
pub fn redact(url: &str) -> String {
    match Url::parse(url) {
        Ok(mut u) => {
            let hidden = u.query().is_some();
            u.set_query(None);
            u.set_fragment(None);
            let _ = u.set_username("");
            let _ = u.set_password(None);
            let mut s = u.to_string();
            if hidden {
                s.push_str("?…");
            }
            s
        }
        Err(_) => "<invalid url>".into(),
    }
}

impl Catalog {
    pub fn choice(&self, id: &str) -> Option<&Choice> {
        self.choices.iter().find(|c| c.id == id)
    }
    /// Map a selection to the choices it needs, validating combinations.
    pub fn select(&self, s: &Selection) -> Result<Vec<&Choice>> {
        let video = s
            .video
            .as_deref()
            .map(|id| self.choice(id).ok_or(MediaError::Selection))
            .transpose()?;
        let mut out = vec![];
        match video {
            Some(v) if v.kind == Kind::Audio => return Err(MediaError::Selection),
            Some(v) if s.audio_only && v.kind != Kind::Muxed => return Err(MediaError::Selection),
            Some(v) => out.push(v),
            None if s.audio_only => return Err(MediaError::Selection),
            None => {}
        }
        let audio = match s.audio.as_deref() {
            Some(id) => {
                let a = self.choice(id).ok_or(MediaError::Selection)?;
                if a.kind != Kind::Audio || video.is_some_and(|v| v.kind == Kind::Muxed) {
                    return Err(MediaError::Selection);
                }
                if let Some(group) = video.and_then(|v| v.audio_group.as_deref())
                    && a.group.as_deref() != Some(group)
                {
                    return Err(MediaError::Selection);
                }
                Some(a)
            }
            None => match video {
                Some(v) if v.kind == Kind::Video => match v.audio_group.as_deref() {
                    Some(g) => {
                        let members = self
                            .choices
                            .iter()
                            .filter(|c| c.group.as_deref() == Some(g));
                        members
                            .clone()
                            .find(|c| c.default)
                            .or(members.clone().next())
                    }
                    // DASH: separate audio sets have no group; use the best one.
                    None => self
                        .choices
                        .iter()
                        .filter(|c| c.kind == Kind::Audio && c.group.is_none())
                        .max_by_key(|c| c.bandwidth.unwrap_or(0)),
                },
                _ => None,
            },
        };
        out.extend(audio);
        if out.is_empty() {
            return Err(MediaError::Selection);
        }
        Ok(out)
    }
}

/// How a manifest-looking resource should be treated.
pub fn sniff(url: &Url, content_type: Option<&str>, head: &[u8]) -> Option<Protocol> {
    let mime = content_type
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let path = url.path().to_ascii_lowercase();
    let text = String::from_utf8_lossy(&head[..head.len().min(512)]);
    let text = text.trim_start_matches('\u{feff}').trim_start();
    if text.starts_with("#EXTM3U") {
        return Some(Protocol::Hls);
    }
    if text.starts_with('<')
        && (text.contains("<MPD") || mime == "application/dash+xml" || path.ends_with(".mpd"))
    {
        return Some(Protocol::Dash);
    }
    if matches!(
        mime.as_str(),
        "application/vnd.apple.mpegurl" | "application/x-mpegurl" | "audio/mpegurl"
    ) || path.ends_with(".m3u8")
    {
        return Some(Protocol::Hls);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn urls_allow_query_but_not_credentials_or_other_schemes() {
        let base = Url::parse("https://cdn.example/v/master.m3u8?token=abc").unwrap();
        assert_eq!(
            join(&base, "720p/index.m3u8?sig=1#frag").unwrap().as_str(),
            "https://cdn.example/v/720p/index.m3u8?sig=1"
        );
        assert_eq!(
            join(&base, "/a.ts").unwrap().as_str(),
            "https://cdn.example/a.ts"
        );
        for bad in [
            "file:///c:/x",
            "https://u:p@h/x",
            "data:,x",
            "",
            "a\nb",
            "blob:https://h/x",
        ] {
            assert!(join(&base, bad).is_err(), "{bad}");
        }
        assert_eq!(
            redact("https://h/p.m3u8?token=s3cret"),
            "https://h/p.m3u8?…"
        );
        assert!(!redact("https://u:pw@h/p").contains("pw"));
    }
    #[test]
    fn sniffs_by_body_before_type_and_extension() {
        let u = Url::parse("https://h/x").unwrap();
        assert_eq!(sniff(&u, None, b"#EXTM3U\n"), Some(Protocol::Hls));
        assert_eq!(
            sniff(&u, Some("text/plain"), b"\xef\xbb\xbf<?xml?><MPD>"),
            Some(Protocol::Dash)
        );
        assert_eq!(sniff(&u, Some("video/mp4"), b"\0\0\0 ftyp"), None);
        let m = Url::parse("https://h/list.M3U8?x").unwrap();
        assert_eq!(sniff(&m, None, b""), Some(Protocol::Hls));
    }
}
