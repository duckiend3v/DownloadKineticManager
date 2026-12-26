//! HLS playlists (RFC 8216).
use crate::{
    ByteRange, Catalog, Choice, Kind, MAX_SEGMENTS, MediaError, Protocol, Result, Segment, Source,
    Track, join,
};
use url::Url;

/// Split an attribute list, honouring quoted values.
pub(crate) fn attributes(s: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    let mut rest = s.trim();
    while !rest.is_empty() {
        let Some(eq) = rest.find('=') else { break };
        let key = rest[..eq].trim().to_ascii_uppercase();
        rest = &rest[eq + 1..];
        let value;
        if let Some(stripped) = rest.strip_prefix('"') {
            let end = stripped.find('"').unwrap_or(stripped.len());
            value = stripped[..end].to_string();
            rest = stripped.get(end + 1..).unwrap_or("");
            rest = rest.trim_start().strip_prefix(',').unwrap_or(rest);
        } else {
            let end = rest.find(',').unwrap_or(rest.len());
            value = rest[..end].trim().to_string();
            rest = rest.get(end + 1..).unwrap_or("");
        }
        out.push((key, value));
        rest = rest.trim_start();
    }
    out
}
fn get<'a>(a: &'a [(String, String)], k: &str) -> Option<&'a str> {
    a.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str())
}

fn lines(text: &str) -> Result<Vec<&str>> {
    let text = text.trim_start_matches('\u{feff}');
    let mut it = text.lines().map(str::trim).filter(|l| !l.is_empty());
    if it.next() != Some("#EXTM3U") {
        return Err(MediaError::Manifest("missing #EXTM3U".into()));
    }
    Ok(it.collect())
}

/// Signals encryption or DRM. Every key method other than NONE is refused:
/// DKM does not decrypt content.
fn key_protected(attrs: &str) -> bool {
    let a = attributes(attrs);
    !get(&a, "METHOD").is_some_and(|m| m.eq_ignore_ascii_case("NONE"))
}

fn audio_only_codecs(codecs: &str) -> bool {
    !codecs.is_empty()
        && codecs.split(',').map(str::trim).all(|c| {
            let c = c.to_ascii_lowercase();
            c.starts_with("mp4a")
                || c.starts_with("ac-3")
                || c.starts_with("ec-3")
                || c == "opus"
                || c == "flac"
                || c.starts_with("mp3")
        })
}

/// Parse either playlist form into a catalog.
pub fn parse(base: &Url, text: &str) -> Result<Catalog> {
    let lines = lines(text)?;
    if lines.iter().any(|l| l.starts_with("#EXT-X-STREAM-INF")) {
        master(base, &lines)
    } else {
        let track = media(base, text, Kind::Muxed)?;
        Ok(Catalog {
            protocol: Protocol::Hls,
            duration: track.duration,
            choices: vec![Choice {
                id: "0".into(),
                kind: Kind::Muxed,
                bandwidth: None,
                width: None,
                height: None,
                codecs: None,
                mime: None,
                language: None,
                name: None,
                audio_group: None,
                group: None,
                default: true,
                duration: None,
                source: Source::Track(track),
            }],
        })
    }
}

fn master(base: &Url, lines: &[&str]) -> Result<Catalog> {
    let mut choices: Vec<Choice> = vec![];
    let mut pending: Option<Vec<(String, String)>> = None;
    let mut audio_with_uri = std::collections::HashSet::new();
    for line in lines {
        if let Some(rest) = line.strip_prefix("#EXT-X-SESSION-KEY:") {
            if key_protected(rest) {
                return Err(MediaError::Protected("HLS session key"));
            }
        } else if let Some(rest) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            pending = Some(attributes(rest));
        } else if let Some(rest) = line.strip_prefix("#EXT-X-MEDIA:") {
            let a = attributes(rest);
            if !get(&a, "TYPE").is_some_and(|t| t.eq_ignore_ascii_case("AUDIO")) {
                continue;
            }
            let (Some(uri), Some(group)) = (get(&a, "URI"), get(&a, "GROUP-ID")) else {
                continue;
            };
            audio_with_uri.insert(group.to_string());
            choices.push(Choice {
                id: format!("a{}", choices.len()),
                kind: Kind::Audio,
                bandwidth: None,
                width: None,
                height: None,
                codecs: None,
                mime: None,
                language: get(&a, "LANGUAGE").map(Into::into),
                name: get(&a, "NAME").map(Into::into),
                audio_group: None,
                group: Some(group.into()),
                default: get(&a, "DEFAULT").is_some_and(|d| d.eq_ignore_ascii_case("YES")),
                duration: None,
                source: Source::Playlist(join(base, uri)?),
            });
        } else if !line.starts_with('#')
            && let Some(a) = pending.take()
        {
            let resolution = get(&a, "RESOLUTION").and_then(|r| {
                let (w, h) = r.split_once(['x', 'X'])?;
                Some((w.parse().ok()?, h.parse().ok()?))
            });
            let codecs = get(&a, "CODECS").map(String::from);
            let audio_only =
                resolution.is_none() && codecs.as_deref().is_some_and(audio_only_codecs);
            choices.push(Choice {
                id: format!("v{}", choices.len()),
                kind: if audio_only { Kind::Audio } else { Kind::Muxed },
                bandwidth: get(&a, "BANDWIDTH").and_then(|b| b.parse().ok()),
                width: resolution.map(|r| r.0),
                height: resolution.map(|r| r.1),
                codecs,
                mime: None,
                language: None,
                name: None,
                audio_group: get(&a, "AUDIO").map(String::from),
                group: None,
                default: false,
                duration: None,
                source: Source::Playlist(join(base, line)?),
            });
        }
    }
    // A variant whose audio lives in a rendition group carries video only.
    for c in &mut choices {
        match &c.audio_group {
            Some(g) if audio_with_uri.contains(g) && c.kind == Kind::Muxed => c.kind = Kind::Video,
            Some(g) if !audio_with_uri.contains(g) => c.audio_group = None,
            _ => {}
        }
    }
    if choices.is_empty() {
        return Err(MediaError::Manifest("no variants".into()));
    }
    Ok(Catalog {
        protocol: Protocol::Hls,
        duration: None,
        choices,
    })
}

/// Parse a media playlist into an ordered track.
pub fn media(base: &Url, text: &str, kind: Kind) -> Result<Track> {
    let lines = lines(text)?;
    if lines.iter().any(|l| l.starts_with("#EXT-X-STREAM-INF")) {
        return Err(MediaError::Manifest("expected a media playlist".into()));
    }
    let mut init: Option<Segment> = None;
    let mut segments = vec![];
    let mut duration = 0f64;
    let mut pending_duration: Option<f64> = None;
    let mut pending_range: Option<(u64, Option<u64>)> = None;
    let mut last_end: Option<(String, u64)> = None;
    let mut ended = false;
    let mut gap = false;
    for line in &lines {
        if let Some(rest) = line.strip_prefix("#EXT-X-KEY:") {
            if key_protected(rest) {
                return Err(MediaError::Protected("HLS key"));
            }
        } else if let Some(rest) = line.strip_prefix("#EXTINF:") {
            let d: f64 = rest
                .split(',')
                .next()
                .unwrap_or("")
                .trim()
                .parse()
                .map_err(|_| MediaError::Manifest("bad EXTINF".into()))?;
            if !d.is_finite() || d < 0.0 {
                return Err(MediaError::Manifest("bad EXTINF".into()));
            }
            pending_duration = Some(d);
        } else if let Some(rest) = line.strip_prefix("#EXT-X-BYTERANGE:") {
            pending_range = Some(byterange(rest)?);
        } else if let Some(rest) = line.strip_prefix("#EXT-X-MAP:") {
            let a = attributes(rest);
            let url = join(
                base,
                get(&a, "URI").ok_or_else(|| MediaError::Manifest("MAP without URI".into()))?,
            )?;
            let range = match get(&a, "BYTERANGE") {
                Some(r) => match byterange(r)? {
                    (len, Some(start)) => Some(ByteRange { start, len }),
                    _ => return Err(MediaError::Manifest("MAP range needs an offset".into())),
                },
                None => None,
            };
            let next = Segment {
                url: url.into(),
                range,
            };
            if init.as_ref().is_some_and(|i| *i != next) {
                return Err(MediaError::Unsupported(
                    "HLS initialization section changes",
                ));
            }
            init = Some(next);
        } else if *line == "#EXT-X-ENDLIST" {
            ended = true;
        } else if *line == "#EXT-X-GAP" {
            gap = true;
        } else if line.starts_with("#EXT-X-STREAM-INF") || line.starts_with("#EXT-X-MEDIA:") {
            return Err(MediaError::Manifest("expected a media playlist".into()));
        } else if !line.starts_with('#') {
            if gap {
                return Err(MediaError::Unsupported("HLS gaps"));
            }
            let d = pending_duration
                .take()
                .ok_or_else(|| MediaError::Manifest("segment without EXTINF".into()))?;
            let url = join(base, line)?.to_string();
            let range = match pending_range.take() {
                None => None,
                Some((len, offset)) => {
                    let start = match offset {
                        Some(o) => o,
                        None => match &last_end {
                            Some((u, end)) if *u == url => *end,
                            _ => {
                                return Err(MediaError::Manifest(
                                    "byte range without offset".into(),
                                ));
                            }
                        },
                    };
                    let end = start
                        .checked_add(len)
                        .ok_or_else(|| MediaError::Manifest("byte range overflow".into()))?;
                    last_end = Some((url.clone(), end));
                    Some(ByteRange { start, len })
                }
            };
            duration += d;
            segments.push(Segment { url, range });
            if segments.len() > MAX_SEGMENTS {
                return Err(MediaError::TooLarge);
            }
        }
    }
    if !ended {
        return Err(MediaError::Live);
    }
    if segments.is_empty() {
        return Err(MediaError::Manifest("no segments".into()));
    }
    Ok(Track {
        auth: None,
        kind,
        init,
        segments,
        duration: Some(duration),
    })
}

fn byterange(s: &str) -> Result<(u64, Option<u64>)> {
    let bad = || MediaError::Manifest("bad byte range".into());
    let (len, offset) = match s.trim().split_once('@') {
        Some((l, o)) => (l, Some(o.trim().parse().map_err(|_| bad())?)),
        None => (s.trim(), None),
    };
    let len: u64 = len.trim().parse().map_err(|_| bad())?;
    if len == 0 {
        return Err(bad());
    }
    Ok((len, offset))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn base() -> Url {
        Url::parse("https://cdn.example/show/master.m3u8?t=1").unwrap()
    }
    #[test]
    fn master_with_audio_groups_and_audio_only_variant() {
        let text = "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"aac\",NAME=\"English\",LANGUAGE=\"en\",DEFAULT=YES,URI=\"audio/en.m3u8\"\n\
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"aac\",NAME=\"Tiếng Việt\",LANGUAGE=\"vi\",URI=\"audio/vi.m3u8\"\n\
#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"s\",NAME=\"x\",URI=\"s.m3u8\"\n\
#EXT-X-STREAM-INF:BANDWIDTH=2000000,RESOLUTION=1280x720,CODECS=\"avc1.64001f,mp4a.40.2\",AUDIO=\"aac\"\nhd/index.m3u8\n\
#EXT-X-STREAM-INF:BANDWIDTH=64000,CODECS=\"mp4a.40.5\"\naudio-only.m3u8\n\
#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360,AUDIO=\"missing\"\nsd.m3u8\n";
        let c = parse(&base(), text).unwrap();
        let kinds: Vec<_> = c.choices.iter().map(|c| (c.id.as_str(), c.kind)).collect();
        assert_eq!(
            kinds,
            [
                ("a0", Kind::Audio),
                ("a1", Kind::Audio),
                ("v2", Kind::Video),
                ("v3", Kind::Audio),
                ("v4", Kind::Muxed)
            ]
        );
        let hd = c.choice("v2").unwrap();
        assert_eq!(
            (hd.width, hd.height, hd.bandwidth),
            (Some(1280), Some(720), Some(2_000_000))
        );
        assert_eq!(
            hd.source,
            Source::Playlist(Url::parse("https://cdn.example/show/hd/index.m3u8").unwrap())
        );
        assert_eq!(c.choice("a1").unwrap().name.as_deref(), Some("Tiếng Việt"));
        assert!(c.choice("v4").unwrap().audio_group.is_none());
        // Default audio is chosen for the video variant.
        let sel = c
            .select(&crate::Selection {
                video: Some("v2".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(
            sel.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            ["v2", "a0"]
        );
        let sel = c
            .select(&crate::Selection {
                video: Some("v2".into()),
                audio: Some("a1".into()),
                audio_only: false,
            })
            .unwrap();
        assert_eq!(sel[1].id, "a1");
        for bad in [
            crate::Selection {
                video: Some("a0".into()),
                ..Default::default()
            },
            crate::Selection {
                video: Some("v4".into()),
                audio: Some("a0".into()),
                audio_only: false,
            },
            crate::Selection {
                video: Some("v2".into()),
                audio_only: true,
                audio: None,
            },
            crate::Selection {
                video: Some("nope".into()),
                ..Default::default()
            },
            crate::Selection::default(),
        ] {
            assert!(c.select(&bad).is_err(), "{bad:?}");
        }
        assert!(
            c.select(&crate::Selection {
                video: Some("v4".into()),
                audio_only: true,
                audio: None
            })
            .is_ok()
        );
    }
    #[test]
    fn media_playlist_ranges_map_and_duration() {
        let text = "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXT-X-KEY:METHOD=NONE\n#EXT-X-MAP:URI=\"main.mp4\",BYTERANGE=\"720@0\"\n\
#EXTINF:4.0,\n#EXT-X-BYTERANGE:1000@720\nmain.mp4\n#EXTINF:3.5,\n#EXT-X-BYTERANGE:500\nmain.mp4\n#EXTINF:2,\nseg3.m4s?x=1\n#EXT-X-ENDLIST\n";
        let t = media(&base(), text, Kind::Muxed).unwrap();
        let init = t.init.unwrap();
        assert_eq!(init.range, Some(ByteRange { start: 0, len: 720 }));
        assert_eq!(
            t.segments[0].range,
            Some(ByteRange {
                start: 720,
                len: 1000
            })
        );
        assert_eq!(
            t.segments[1].range,
            Some(ByteRange {
                start: 1720,
                len: 500
            })
        );
        assert_eq!(t.segments[2].url, "https://cdn.example/show/seg3.m4s?x=1");
        assert_eq!(t.duration, Some(9.5));
    }
    #[test]
    fn refuses_protected_live_and_malformed_playlists() {
        let seg = "#EXTINF:4,\na.ts\n#EXT-X-ENDLIST\n";
        for key in [
            "#EXT-X-KEY:METHOD=AES-128,URI=\"k\"",
            "#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"skd://x\",KEYFORMAT=\"com.apple.streamingkeydelivery\"",
            "#EXT-X-KEY:METHOD=SAMPLE-AES-CTR,KEYFORMAT=\"urn:uuid:edef8ba9-79d6-4ace-a3c8-27dcd51d21ed\"",
        ] {
            let text = format!("#EXTM3U\n{key}\n{seg}");
            assert!(
                matches!(
                    media(&base(), &text, Kind::Muxed),
                    Err(MediaError::Protected(_))
                ),
                "{key}"
            );
        }
        let session = "#EXTM3U\n#EXT-X-SESSION-KEY:METHOD=SAMPLE-AES,URI=\"skd://k\"\n#EXT-X-STREAM-INF:BANDWIDTH=1\nv.m3u8\n";
        assert!(matches!(
            parse(&base(), session),
            Err(MediaError::Protected(_))
        ));
        assert_eq!(
            media(&base(), "#EXTM3U\n#EXTINF:4,\na.ts\n", Kind::Muxed),
            Err(MediaError::Live)
        );
        for bad in [
            "not a playlist",
            "#EXTM3U\na.ts\n#EXT-X-ENDLIST",
            "#EXTM3U\n#EXTINF:x,\na.ts\n#EXT-X-ENDLIST",
            "#EXTM3U\n#EXTINF:1,\n#EXT-X-BYTERANGE:10\na.ts\n#EXT-X-ENDLIST",
            "#EXTM3U\n#EXTINF:1,\n#EXT-X-BYTERANGE:0@0\na.ts\n#EXT-X-ENDLIST",
            "#EXTM3U\n#EXT-X-ENDLIST",
            "#EXTM3U\n#EXTINF:1,\nfile:///etc/passwd\n#EXT-X-ENDLIST",
        ] {
            assert!(media(&base(), bad, Kind::Muxed).is_err(), "{bad}");
        }
        let changing = "#EXTM3U\n#EXT-X-MAP:URI=\"a.mp4\"\n#EXTINF:1,\n1.m4s\n#EXT-X-MAP:URI=\"b.mp4\"\n#EXTINF:1,\n2.m4s\n#EXT-X-ENDLIST";
        assert!(matches!(
            media(&base(), changing, Kind::Muxed),
            Err(MediaError::Unsupported(_))
        ));
    }
    #[test]
    fn attribute_lists_keep_commas_inside_quotes() {
        let a = attributes("BANDWIDTH=1,CODECS=\"avc1.4d401e,mp4a.40.2\", RESOLUTION=1x2");
        assert_eq!(get(&a, "CODECS"), Some("avc1.4d401e,mp4a.40.2"));
        assert_eq!(get(&a, "RESOLUTION"), Some("1x2"));
    }
}
