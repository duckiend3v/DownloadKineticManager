//! MPEG-DASH static manifests (ISO/IEC 23009-1), single period.
use crate::{
    ByteRange, Catalog, Choice, Kind, MAX_SEGMENTS, MediaError, Protocol, Result, Segment, Source,
    Track, join,
    xml::{self, Element},
};
use url::Url;

fn bad(s: &str) -> MediaError {
    MediaError::Manifest(s.into())
}

/// Parse an ISO 8601 duration such as `PT1H2M3.5S` or `P1DT2S` into seconds.
pub fn duration(s: &str) -> Option<f64> {
    let rest = s.trim().strip_prefix('P')?;
    let (date, time) = rest.split_once('T').unwrap_or((rest, ""));
    let mut total = 0f64;
    let mut take = |part: &str, units: &[(char, f64)]| -> Option<()> {
        let mut num = String::new();
        for c in part.chars() {
            if c.is_ascii_digit() || c == '.' {
                num.push(c);
            } else {
                let (_, mult) = units.iter().find(|(u, _)| *u == c)?;
                total += num.parse::<f64>().ok()? * mult;
                num.clear();
            }
        }
        num.is_empty().then_some(())
    };
    take(date, &[('D', 86400.0)])?;
    take(time, &[('H', 3600.0), ('M', 60.0), ('S', 1.0)])?;
    total.is_finite().then_some(total)
}

/// Expand `$RepresentationID$`, `$Number$`, `$Bandwidth$`, `$Time$` and `$$`,
/// including printf-style widths such as `$Number%05d$`.
pub fn expand(
    template: &str,
    id: &str,
    bandwidth: Option<u64>,
    number: Option<u64>,
    time: Option<u64>,
) -> Result<String> {
    let mut out = String::new();
    let mut rest = template;
    while let Some(start) = rest.find('$') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let end = after
            .find('$')
            .ok_or_else(|| bad("unterminated template identifier"))?;
        let token = &after[..end];
        rest = &after[end + 1..];
        if token.is_empty() {
            out.push('$');
            continue;
        }
        let (name, format) = match token.split_once('%') {
            Some((n, f)) => (n, Some(f)),
            None => (token, None),
        };
        let value = match name {
            "RepresentationID" if format.is_none() => {
                out.push_str(id);
                continue;
            }
            "Number" => number,
            "Bandwidth" => bandwidth,
            "Time" => time,
            _ => return Err(bad("unknown template identifier")),
        }
        .ok_or_else(|| bad("template identifier not available"))?;
        match format {
            None => out.push_str(&value.to_string()),
            Some(f) => {
                let width: usize = f
                    .strip_prefix('0')
                    .and_then(|w| w.strip_suffix('d'))
                    .and_then(|w| w.parse().ok())
                    .filter(|w| *w <= 32)
                    .ok_or_else(|| bad("bad template width"))?;
                out.push_str(&format!("{value:0width$}"));
            }
        }
    }
    out.push_str(rest);
    Ok(out)
}

#[derive(Default, Clone)]
struct Template {
    media: Option<String>,
    init: Option<String>,
    start_number: Option<u64>,
    timescale: Option<u64>,
    duration: Option<u64>,
    timeline: Option<Vec<(Option<u64>, u64, i64)>>,
}
fn num<T: std::str::FromStr>(e: &Element, k: &str) -> Result<Option<T>> {
    e.attr(k)
        .map(|v| v.trim().parse().map_err(|_| bad("bad number")))
        .transpose()
}
impl Template {
    fn merge(&self, e: Option<&Element>) -> Result<Self> {
        let Some(e) = e else { return Ok(self.clone()) };
        let timeline = match e.child("SegmentTimeline") {
            Some(tl) => Some(
                tl.all("S")
                    .map(|s| {
                        let d: u64 = num(s, "d")?.ok_or_else(|| bad("S without d"))?;
                        if d == 0 {
                            return Err(bad("zero segment duration"));
                        }
                        Ok((num(s, "t")?, d, num(s, "r")?.unwrap_or(0)))
                    })
                    .collect::<Result<Vec<_>>>()?,
            ),
            None => self.timeline.clone(),
        };
        Ok(Self {
            media: e.attr("media").map(Into::into).or(self.media.clone()),
            init: e
                .attr("initialization")
                .map(Into::into)
                .or(self.init.clone()),
            start_number: num(e, "startNumber")?.or(self.start_number),
            timescale: num(e, "timescale")?.or(self.timescale),
            duration: num(e, "duration")?.or(self.duration),
            timeline,
        })
    }
}

fn range(s: &str) -> Result<ByteRange> {
    let (a, b) = s.trim().split_once('-').ok_or_else(|| bad("bad range"))?;
    let (a, b): (u64, u64) = (
        a.parse().map_err(|_| bad("bad range"))?,
        b.parse().map_err(|_| bad("bad range"))?,
    );
    if b < a {
        return Err(bad("bad range"));
    }
    Ok(ByteRange {
        start: a,
        len: b - a + 1,
    })
}
fn base_of(base: &Url, e: &Element) -> Result<(Url, bool)> {
    match e.child("BaseURL") {
        Some(b) => Ok((join(base, &b.text)?, true)),
        None => Ok((base.clone(), false)),
    }
}

pub fn parse(manifest: &Url, text: &str) -> Result<Catalog> {
    let root = xml::parse(text)?;
    if root.name != "MPD" {
        return Err(bad("root is not MPD"));
    }
    if root.attr("type").is_some_and(|t| t == "dynamic") {
        return Err(MediaError::Live);
    }
    if root.any_descendant("ContentProtection") {
        return Err(MediaError::Protected("DASH ContentProtection"));
    }
    let mut periods = root.all("Period");
    let period = periods.next().ok_or_else(|| bad("no Period"))?;
    if periods.next().is_some() {
        return Err(MediaError::Unsupported("multi-period DASH"));
    }
    let total = period
        .attr("duration")
        .or(root.attr("mediaPresentationDuration"))
        .map(|d| duration(d).ok_or_else(|| bad("bad duration")))
        .transpose()?;
    let (mpd_base, _) = base_of(manifest, &root)?;
    let (period_base, _) = base_of(&mpd_base, period)?;
    let period_t = Template::default().merge(period.child("SegmentTemplate"))?;
    let mut choices = vec![];
    for set in period.all("AdaptationSet") {
        let (set_base, set_has) = base_of(&period_base, set)?;
        let set_t = period_t.merge(set.child("SegmentTemplate"))?;
        for rep in set.all("Representation") {
            let attr = |k: &str| rep.attr(k).or(set.attr(k));
            let mime = attr("mimeType").map(String::from);
            let content = set.attr("contentType").map(String::from).or_else(|| {
                mime.as_deref()
                    .and_then(|m| m.split('/').next())
                    .map(String::from)
            });
            let codecs = attr("codecs").map(String::from);
            let kind = match content.as_deref() {
                Some("video")
                    if codecs.as_deref().is_some_and(|c| {
                        c.split(',')
                            .any(|x| x.trim().starts_with("mp4a") || x.trim() == "opus")
                    }) =>
                {
                    Kind::Muxed
                }
                Some("video") => Kind::Video,
                Some("audio") => Kind::Audio,
                _ => continue,
            };
            let id = rep
                .attr("id")
                .ok_or_else(|| bad("Representation without id"))?;
            let bandwidth: Option<u64> = num(rep, "bandwidth")?;
            let (rep_base, rep_has) = base_of(&set_base, rep)?;
            let t = set_t.merge(rep.child("SegmentTemplate"))?;
            let list = rep.child("SegmentList").or(set.child("SegmentList"));
            let track = if let Some(media) = &t.media {
                template_track(&rep_base, &t, media, id, bandwidth, total, kind)?
            } else if let Some(list) = list {
                list_track(&rep_base, list, kind, total)?
            } else if rep_has || set_has {
                Track {
                    auth: None,
                    kind,
                    init: None,
                    segments: vec![Segment {
                        url: rep_base.to_string(),
                        range: None,
                    }],
                    duration: total,
                }
            } else {
                return Err(MediaError::Unsupported(
                    "DASH representation without addressable media",
                ));
            };
            choices.push(Choice {
                id: format!("d{}", choices.len()),
                kind,
                bandwidth,
                width: num(rep, "width")?.or(num(set, "width")?),
                height: num(rep, "height")?.or(num(set, "height")?),
                codecs,
                mime,
                language: set.attr("lang").map(String::from),
                name: set
                    .child("Label")
                    .map(|l| l.text.clone())
                    .or_else(|| set.attr("label").map(String::from)),
                audio_group: None,
                group: None,
                default: false,
                duration: None,
                source: Source::Track(track),
            });
        }
    }
    if choices.is_empty() {
        return Err(bad("no audio or video representations"));
    }
    Ok(Catalog {
        protocol: Protocol::Dash,
        duration: total,
        choices,
    })
}

fn template_track(
    base: &Url,
    t: &Template,
    media: &str,
    id: &str,
    bw: Option<u64>,
    total: Option<f64>,
    kind: Kind,
) -> Result<Track> {
    let timescale = t.timescale.unwrap_or(1).max(1);
    let start = t.start_number.unwrap_or(1);
    let mut segments = vec![];
    let mut push = |n: u64, time: u64| -> Result<()> {
        if segments.len() >= MAX_SEGMENTS {
            return Err(MediaError::TooLarge);
        }
        let url = join(base, &expand(media, id, bw, Some(n), Some(time))?)?;
        segments.push(Segment {
            url: url.into(),
            range: None,
        });
        Ok(())
    };
    let mut seconds = 0f64;
    if let Some(timeline) = &t.timeline {
        let end_ticks = total.map(|d| (d * timescale as f64).round() as u64);
        let mut time = 0u64;
        let mut n = start;
        for (i, (at, d, r)) in timeline.iter().enumerate() {
            if let Some(at) = at {
                time = *at;
            }
            let repeats = if *r >= 0 {
                *r as u64 + 1
            } else {
                // Repeat until the next S or the period end.
                let stop = match timeline.get(i + 1).and_then(|s| s.0) {
                    Some(next) => next,
                    None => end_ticks.ok_or_else(|| bad("open repeat without duration"))?,
                };
                stop.saturating_sub(time).div_ceil(*d)
            };
            if repeats > MAX_SEGMENTS as u64 {
                return Err(MediaError::TooLarge);
            }
            for _ in 0..repeats {
                push(n, time)?;
                time = time.checked_add(*d).ok_or_else(|| bad("time overflow"))?;
                n += 1;
                seconds += *d as f64 / timescale as f64;
            }
        }
    } else {
        let d = t
            .duration
            .filter(|d| *d > 0)
            .ok_or_else(|| bad("SegmentTemplate without duration"))?;
        let total = total.ok_or_else(|| bad("unknown presentation duration"))?;
        let count = (total * timescale as f64 / d as f64).ceil() as u64;
        if count == 0 || count > MAX_SEGMENTS as u64 {
            return Err(MediaError::TooLarge);
        }
        for i in 0..count {
            push(start + i, i * d)?;
        }
        seconds = total;
    }
    let init = t
        .init
        .as_deref()
        .map(|i| -> Result<Segment> {
            Ok(Segment {
                url: join(base, &expand(i, id, bw, None, None)?)?.into(),
                range: None,
            })
        })
        .transpose()?;
    Ok(Track {
        auth: None,
        kind,
        init,
        segments,
        duration: Some(total.unwrap_or(seconds)),
    })
}

fn list_track(base: &Url, list: &Element, kind: Kind, total: Option<f64>) -> Result<Track> {
    let init = match list.child("Initialization") {
        Some(i) => Some(Segment {
            url: match i.attr("sourceURL") {
                Some(s) => join(base, s)?.into(),
                None => base.to_string(),
            },
            range: i.attr("range").map(range).transpose()?,
        }),
        None => None,
    };
    let mut segments = vec![];
    for s in list.all("SegmentURL") {
        if segments.len() >= MAX_SEGMENTS {
            return Err(MediaError::TooLarge);
        }
        segments.push(Segment {
            url: match s.attr("media") {
                Some(m) => join(base, m)?.into(),
                None => base.to_string(),
            },
            range: s.attr("mediaRange").map(range).transpose()?,
        });
    }
    if segments.is_empty() {
        return Err(bad("empty SegmentList"));
    }
    Ok(Track {
        auth: None,
        kind,
        init,
        segments,
        duration: total,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn base() -> Url {
        Url::parse("https://cdn.example/v/manifest.mpd?token=t").unwrap()
    }
    fn track(c: &Choice) -> &Track {
        match &c.source {
            Source::Track(t) => t,
            _ => panic!(),
        }
    }
    #[test]
    fn durations_and_templates() {
        assert_eq!(duration("PT1H2M3.5S"), Some(3723.5));
        assert_eq!(duration("P1DT1S"), Some(86401.0));
        assert_eq!(duration("PT0.5S"), Some(0.5));
        assert_eq!(duration("1S"), None);
        assert_eq!(duration("PT5X"), None);
        assert_eq!(
            expand(
                "$RepresentationID$/s-$Number%05d$-$Time$-$Bandwidth$$$.m4s",
                "v1",
                Some(9),
                Some(7),
                Some(90)
            )
            .unwrap(),
            "v1/s-00007-90-9$.m4s"
        );
        assert!(expand("$Unknown$", "a", None, None, None).is_err());
        assert!(expand("$Number", "a", None, Some(1), None).is_err());
        assert!(expand("$Time$", "a", None, Some(1), None).is_err());
    }
    #[test]
    fn timeline_number_and_inherited_templates() {
        let mpd = r#"<?xml version="1.0"?>
<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static" mediaPresentationDuration="PT10S">
 <BaseURL>media/</BaseURL>
 <Period>
  <AdaptationSet contentType="video" mimeType="video/mp4">
   <SegmentTemplate timescale="1000" initialization="init-$RepresentationID$.mp4" media="chunk-$RepresentationID$-$Time$.m4s">
    <SegmentTimeline><S t="0" d="4000" r="1"/><S d="2000"/></SegmentTimeline>
   </SegmentTemplate>
   <Representation id="hd" bandwidth="3000000" width="1920" height="1080" codecs="avc1.640028"/>
   <Representation id="sd" bandwidth="800000" width="640" height="360" codecs="avc1.4d401e"/>
  </AdaptationSet>
  <AdaptationSet contentType="audio" lang="vi">
   <Representation id="aud" bandwidth="128000" mimeType="audio/mp4" codecs="mp4a.40.2">
    <SegmentTemplate timescale="48000" duration="192000" startNumber="5" initialization="a/init.mp4" media="a/$Number%03d$.m4s"/>
   </Representation>
  </AdaptationSet>
  <AdaptationSet contentType="text"><Representation id="sub"/></AdaptationSet>
 </Period>
</MPD>"#;
        let c = parse(&base(), mpd).unwrap();
        assert_eq!(c.duration, Some(10.0));
        assert_eq!(c.choices.len(), 3);
        let hd = &c.choices[0];
        assert_eq!(
            (hd.kind, hd.width, hd.height),
            (Kind::Video, Some(1920), Some(1080))
        );
        let t = track(hd);
        assert_eq!(
            t.init.as_ref().unwrap().url,
            "https://cdn.example/v/media/init-hd.mp4"
        );
        let urls: Vec<_> = t
            .segments
            .iter()
            .map(|s| s.url.rsplit('/').next().unwrap())
            .collect();
        assert_eq!(
            urls,
            ["chunk-hd-0.m4s", "chunk-hd-4000.m4s", "chunk-hd-8000.m4s"]
        );
        let a = &c.choices[2];
        assert_eq!((a.kind, a.language.as_deref()), (Kind::Audio, Some("vi")));
        let urls: Vec<_> = track(a)
            .segments
            .iter()
            .map(|s| s.url.rsplit('/').next().unwrap())
            .collect();
        assert_eq!(urls, ["005.m4s", "006.m4s", "007.m4s"]);
        // DASH video defaults to the best audio.
        let sel = c
            .select(&crate::Selection {
                video: Some("d1".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(
            sel.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            ["d1", "d2"]
        );
    }
    #[test]
    fn segment_list_ranges_and_single_file() {
        let mpd = r#"<MPD mediaPresentationDuration="PT4S"><Period>
<AdaptationSet mimeType="audio/mp4"><Representation id="a" bandwidth="1"><BaseURL>a.mp4?sig=x&amp;e=1</BaseURL>
 <SegmentList><Initialization range="0-99"/><SegmentURL mediaRange="100-199"/><SegmentURL mediaRange="200-250"/></SegmentList>
</Representation></AdaptationSet>
<AdaptationSet mimeType="video/webm"><Representation id="v" bandwidth="2" codecs="vp9"><BaseURL>v.webm</BaseURL><SegmentBase indexRange="10-20"/></Representation></AdaptationSet>
</Period></MPD>"#;
        let c = parse(&base(), mpd).unwrap();
        let a = track(&c.choices[0]);
        assert_eq!(
            a.init.as_ref().unwrap().range,
            Some(ByteRange { start: 0, len: 100 })
        );
        assert_eq!(
            a.init.as_ref().unwrap().url,
            "https://cdn.example/v/a.mp4?sig=x&e=1"
        );
        assert_eq!(
            a.segments[1].range,
            Some(ByteRange {
                start: 200,
                len: 51
            })
        );
        let v = track(&c.choices[1]);
        assert_eq!(
            v.segments,
            [Segment {
                url: "https://cdn.example/v/v.webm".into(),
                range: None
            }]
        );
        assert!(v.init.is_none());
    }
    #[test]
    fn open_repeat_uses_period_duration() {
        let mpd = r#"<MPD mediaPresentationDuration="PT9S"><Period><AdaptationSet mimeType="video/mp4">
<SegmentTemplate timescale="1" media="$Number$.m4s"><SegmentTimeline><S t="0" d="2" r="-1"/></SegmentTimeline></SegmentTemplate>
<Representation id="v"/></AdaptationSet></Period></MPD>"#;
        assert_eq!(
            track(&parse(&base(), mpd).unwrap().choices[0])
                .segments
                .len(),
            5
        );
    }
    #[test]
    fn refuses_drm_live_multi_period_and_bad_input() {
        let drm = r#"<MPD><Period><AdaptationSet mimeType="video/mp4"><ContentProtection schemeIdUri="urn:uuid:edef8ba9-79d6-4ace-a3c8-27dcd51d21ed"/><Representation id="v"><BaseURL>v.mp4</BaseURL></Representation></AdaptationSet></Period></MPD>"#;
        assert!(matches!(parse(&base(), drm), Err(MediaError::Protected(_))));
        assert_eq!(
            parse(&base(), r#"<MPD type="dynamic"><Period/></MPD>"#),
            Err(MediaError::Live)
        );
        assert!(matches!(
            parse(&base(), "<MPD><Period/><Period/></MPD>"),
            Err(MediaError::Unsupported(_))
        ));
        for bad in [
            "<html/>",
            "<MPD/>",
            r#"<MPD><Period><AdaptationSet mimeType="video/mp4"><Representation id="v"/></AdaptationSet></Period></MPD>"#,
            r#"<MPD><Period><AdaptationSet mimeType="video/mp4"><Representation id="v"><BaseURL>file:///x</BaseURL></Representation></AdaptationSet></Period></MPD>"#,
            r#"<MPD><Period><AdaptationSet mimeType="video/mp4"><SegmentTemplate media="$Number$" duration="2"/><Representation id="v"/></AdaptationSet></Period></MPD>"#,
            r#"<MPD mediaPresentationDuration="PT1S"><Period><AdaptationSet mimeType="video/mp4"><Representation id="v"><BaseURL>x</BaseURL><SegmentList><SegmentURL mediaRange="9-1"/></SegmentList></Representation></AdaptationSet></Period></MPD>"#,
        ] {
            assert!(parse(&base(), bad).is_err(), "{bad}");
        }
    }
}
