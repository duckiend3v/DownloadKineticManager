//! External FFmpeg and FFprobe processes.
//!
//! Arguments are built from fixed flags and paths that DKM generates; no
//! caller text reaches a command line. Children are killed on cancellation.
use crate::{Kind, MediaError, Result};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio_util::sync::CancellationToken;

/// Inputs are downloaded files, so their content is untrusted. Only local
/// files may be opened, and only as plain media containers: playlist and
/// concat demuxers (HLS, ffconcat, image2 patterns) would make FFmpeg open
/// other files or URLs named inside them.
const INPUT_GUARD: [&str; 4] = [
    "-protocol_whitelist",
    "file",
    "-format_whitelist",
    "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,mpegts,aac,mp3,ogg,flac,wav,flv",
];

const PROBE_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone)]
pub struct Tools {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
}

fn exe(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.into()
    }
}

impl Tools {
    /// Use `dir` when configured, otherwise the first PATH directory that
    /// contains both executables.
    pub fn locate(dir: Option<&Path>) -> Result<Self> {
        let pair = |d: &Path| {
            let t = Self {
                ffmpeg: d.join(exe("ffmpeg")),
                ffprobe: d.join(exe("ffprobe")),
            };
            (t.ffmpeg.is_file() && t.ffprobe.is_file()).then_some(t)
        };
        if let Some(d) = dir {
            if !d.is_absolute() {
                return Err(MediaError::ToolsMissing);
            }
            return pair(d).ok_or(MediaError::ToolsMissing);
        }
        let path = std::env::var_os("PATH").ok_or(MediaError::ToolsMissing)?;
        std::env::split_paths(&path)
            .filter(|d| d.is_absolute())
            .find_map(|d| pair(&d))
            .ok_or(MediaError::ToolsMissing)
    }

    fn command(program: &Path) -> tokio::process::Command {
        let mut c = tokio::process::Command::new(program);
        c.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        c
    }

    async fn run(
        mut c: tokio::process::Command,
        cancel: &CancellationToken,
        limit: Option<Duration>,
    ) -> Result<Vec<u8>> {
        let child = c.spawn().map_err(|_| MediaError::ToolsMissing)?;
        let wait = child.wait_with_output();
        let out = tokio::select! {
            _ = cancel.cancelled() => return Err(MediaError::Cancelled),
            r = async {
                match limit {
                    Some(l) => tokio::time::timeout(l, wait).await.map_err(|_| MediaError::Ffmpeg("timed out".into()))?,
                    None => wait.await,
                }
                .map_err(crate::io)
            } => r?,
        };
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            let tail: String = err
                .trim()
                .chars()
                .rev()
                .take(400)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            return Err(MediaError::Ffmpeg(tail));
        }
        Ok(out.stdout)
    }

    pub async fn probe(&self, file: &Path, cancel: &CancellationToken) -> Result<Probe> {
        let mut c = Self::command(&self.ffprobe);
        c.args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type,codec_name,width,height:format=duration,format_name",
            "-of",
            "json",
        ])
        .args(INPUT_GUARD)
        .arg(file);
        let out = Self::run(c, cancel, Some(PROBE_TIMEOUT)).await?;
        Probe::parse(&out)
    }

    /// Stream-copy `inputs` into `out`. No transcoding is performed.
    pub async fn remux(
        &self,
        inputs: &[(PathBuf, Kind)],
        audio_only: bool,
        container: Container,
        out: &Path,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let mut c = Self::command(&self.ffmpeg);
        c.args(["-nostdin", "-hide_banner", "-loglevel", "error", "-y"]);
        for (path, _) in inputs {
            c.args(INPUT_GUARD).arg("-i").arg(path);
        }
        for (i, (_, kind)) in inputs.iter().enumerate() {
            let maps: &[&str] = match (kind, audio_only) {
                (Kind::Muxed, true) => &["a:0"],
                (Kind::Muxed, false) => &["v:0?", "a:0?"],
                (Kind::Video, _) => &["v:0"],
                (Kind::Audio, _) => &["a:0"],
            };
            for m in maps {
                c.arg("-map").arg(format!("{i}:{m}"));
            }
        }
        c.args(["-c", "copy", "-f", container.format()]);
        if container.format() == "mp4" {
            c.args(["-movflags", "+faststart"]);
        }
        c.arg(out);
        Self::run(c, cancel, None).await.map(drop)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Probe {
    pub video: Vec<String>,
    pub audio: Vec<String>,
    pub duration: Option<f64>,
    pub format: String,
    /// Size of the first video stream.
    pub width: Option<u32>,
    pub height: Option<u32>,
}
impl Probe {
    pub fn parse(json: &[u8]) -> Result<Self> {
        let v: serde_json::Value = serde_json::from_slice(json)
            .map_err(|_| MediaError::Verify("unreadable probe".into()))?;
        let mut p = Probe {
            video: vec![],
            audio: vec![],
            duration: None,
            format: String::new(),
            width: None,
            height: None,
        };
        for s in v["streams"].as_array().into_iter().flatten() {
            let name = s["codec_name"].as_str().unwrap_or("").to_string();
            match s["codec_type"].as_str() {
                Some("video") => {
                    if p.video.is_empty() {
                        let dim = |k: &str| s[k].as_u64().and_then(|v| u32::try_from(v).ok());
                        p.width = dim("width");
                        p.height = dim("height");
                    }
                    p.video.push(name)
                }
                Some("audio") => p.audio.push(name),
                _ => {}
            }
        }
        p.duration = v["format"]["duration"]
            .as_str()
            .and_then(|d| d.parse().ok())
            .filter(|d: &f64| d.is_finite());
        p.format = v["format"]["format_name"].as_str().unwrap_or("").into();
        Ok(p)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container {
    Mp4,
    M4a,
    Mp3,
    Webm,
    Mkv,
    Mka,
}
impl Container {
    pub fn format(self) -> &'static str {
        match self {
            Self::Mp4 | Self::M4a => "mp4",
            Self::Mp3 => "mp3",
            Self::Webm => "webm",
            Self::Mkv | Self::Mka => "matroska",
        }
    }
    pub fn extension(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::M4a => "m4a",
            Self::Mp3 => "mp3",
            Self::Webm => "webm",
            Self::Mkv => "mkv",
            Self::Mka => "mka",
        }
    }
    /// Matroska accepts every codec stream copy can produce here.
    pub fn fallback(self) -> Self {
        if matches!(self, Self::M4a | Self::Mp3 | Self::Mka) {
            Self::Mka
        } else {
            Self::Mkv
        }
    }
    /// Choose the most widely playable container that can hold the codecs
    /// without re-encoding.
    pub fn choose(video: &[String], audio: &[String]) -> Self {
        let all = |set: &[String], ok: &[&str]| set.iter().all(|c| ok.contains(&c.as_str()));
        if video.is_empty() {
            return if audio.is_empty() {
                Self::Mka
            } else if all(audio, &["aac", "alac"]) {
                Self::M4a
            } else if all(audio, &["mp3"]) {
                Self::Mp3
            } else if all(audio, &["opus", "vorbis"]) {
                Self::Webm
            } else {
                Self::Mka
            };
        }
        if all(video, &["h264", "hevc", "av1", "mpeg4"])
            && all(audio, &["aac", "mp3", "ac3", "eac3", "opus", "alac"])
        {
            Self::Mp4
        } else if all(video, &["vp8", "vp9", "av1"]) && all(audio, &["opus", "vorbis"]) {
            Self::Webm
        } else {
            Self::Mkv
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }
    #[test]
    fn container_choice_prefers_copy_compatible_targets() {
        assert_eq!(
            Container::choose(&s(&["h264"]), &s(&["aac"])),
            Container::Mp4
        );
        assert_eq!(
            Container::choose(&s(&["vp9"]), &s(&["opus"])),
            Container::Webm
        );
        assert_eq!(
            Container::choose(&s(&["vp9"]), &s(&["aac"])),
            Container::Mkv
        );
        assert_eq!(
            Container::choose(&s(&["mpeg2video"]), &s(&["mp2"])),
            Container::Mkv
        );
        assert_eq!(Container::choose(&[], &s(&["aac"])), Container::M4a);
        assert_eq!(Container::choose(&[], &s(&["mp3"])), Container::Mp3);
        assert_eq!(Container::choose(&[], &s(&["flac"])), Container::Mka);
        assert_eq!(Container::Mp4.fallback(), Container::Mkv);
        assert_eq!(Container::M4a.fallback(), Container::Mka);
    }
    #[test]
    fn probe_json_and_missing_tools() {
        let p = Probe::parse(br#"{"streams":[{"codec_type":"video","codec_name":"h264"},{"codec_type":"audio","codec_name":"aac"},{"codec_type":"data"}],"format":{"duration":"4.02","format_name":"mov,mp4"}}"#).unwrap();
        assert_eq!(
            (p.video, p.audio, p.duration),
            (s(&["h264"]), s(&["aac"]), Some(4.02))
        );
        assert!(Probe::parse(b"oops").is_err());
        let dir = tempfile::tempdir().unwrap();
        assert!(Tools::locate(Some(dir.path())).is_err());
        assert!(Tools::locate(Some(Path::new("relative"))).is_err());
    }
}
