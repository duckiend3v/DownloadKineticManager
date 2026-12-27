use percent_encoding::percent_decode_str;
use url::Url;

/// Accept one portable Windows file component. Never turn a remote path into a path on disk.
pub fn safe_component(name: &str) -> bool {
    if name.is_empty()
        || name.trim() != name
        || name.ends_with('.')
        || name.encode_utf16().count() > 240
        || name.len() > 255
        || name.chars().any(|c| {
            c.is_control()
                || r#"<>:"/\|?*"#.contains(c)
                // Direction overrides and invisible marks can disguise
                // an extension ("photo\u{202e}gpj.exe").
                || matches!(
                    c,
                    '\u{200b}'..='\u{200f}'
                        | '\u{202a}'..='\u{202e}'
                        | '\u{2066}'..='\u{2069}'
                        | '\u{061c}'
                        | '\u{feff}'
                )
        })
    {
        return false;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    !matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) && !["COM", "LPT"].iter().any(|p| {
        stem.strip_prefix(p).is_some_and(|n| {
            matches!(
                n,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    })
}

fn disposition(header: &str) -> Option<String> {
    let mut quoted = false;
    let mut escaped = false;
    let parts = header.split(|c| {
        if escaped {
            escaped = false;
            return false;
        }
        match c {
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            ';' if !quoted => return true,
            _ => {}
        }
        false
    });
    let mut plain = None;
    let mut extended = None;
    for part in parts.skip(1) {
        let Some((key, value)) = part.trim().split_once('=') else {
            continue;
        };
        let value = value.trim();
        if key.trim().eq_ignore_ascii_case("filename*") {
            let mut fields = value.splitn(3, '\'');
            if fields.next()?.eq_ignore_ascii_case("UTF-8")
                && let Some(encoded) = fields.nth(1)
            {
                extended = percent_decode_str(encoded)
                    .decode_utf8()
                    .ok()
                    .map(|v| v.into_owned());
            }
        } else if key.trim().eq_ignore_ascii_case("filename") {
            let unquoted = value
                .strip_prefix('"')
                .and_then(|v| v.strip_suffix('"'))
                .unwrap_or(value);
            plain = Some(unquoted.to_owned());
        }
    }
    extended
        .filter(|v| safe_component(v))
        .or_else(|| plain.filter(|v| safe_component(v)))
}

pub fn suggested_name(url: &Url, header: Option<&str>) -> Option<String> {
    header.and_then(disposition).or_else(|| {
        let last = url.path_segments()?.next_back()?;
        let decoded = percent_decode_str(last).decode_utf8().ok()?;
        safe_component(&decoded).then(|| decoded.into_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_paths_devices_and_spoofing() {
        for name in [
            "..",
            "x.",
            "nul.txt",
            "CON .x",
            "COM¹",
            ".\\evil",
            "/abs",
            "a:b",
            "Lpt2.csv",
            "bad\u{202e}exe",
            "a\u{200f}b.pdf",
            "zero\u{200b}width.exe",
            "bom\u{feff}.txt",
            "f\0",
            "trail ",
        ] {
            assert!(!safe_component(name), "{name}");
        }
        assert!(safe_component("report 2.pdf"));
    }
    #[test]
    fn names_follow_precedence() {
        let url = Url::parse("https://example.test/a%20b.zip?q=private").unwrap();
        assert_eq!(
            suggested_name(
                &url,
                Some("attachment; filename=\"a;b\"; filename*=UTF-8'en'%E2%82%AC.zip")
            )
            .as_deref(),
            Some("€.zip")
        );
        assert_eq!(
            suggested_name(&url, Some("attachment; filename=\"a;b\"")).as_deref(),
            Some("a;b")
        );
        assert_eq!(
            suggested_name(&url, Some("attachment; filename*=UTF-8''..%2Fevil")).as_deref(),
            Some("a b.zip")
        );
        assert!(suggested_name(&url.join("%5Cevil").unwrap(), None).is_none());
    }
}

#[cfg(test)]
mod properties {
    use super::*;
    use proptest::prelude::*;
    use std::path::{Component, Path};

    /// Characters that matter to Windows paths, devices, streams, spoofing
    /// and header quoting, plus ordinary letters.
    fn hostile() -> impl Strategy<Value = String> {
        proptest::collection::vec(
            prop::sample::select(vec![
                'a', 'C', 'O', 'N', 'L', 'P', 'T', '1', '.', ' ', '/', '\\', ':', '"', '\'', ';',
                '=', '%', '2', 'F', '*', '?', '<', '|', '$', '\0', '\n', '\u{202e}', '\u{200f}',
                '\u{feff}', 'é', '€',
            ]),
            0..24,
        )
        .prop_map(|v| v.into_iter().collect())
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(4000))]
        /// An accepted name is one plain component that stays in its folder:
        /// no traversal, no drive or stream, no device and no trailing dot.
        #[test]
        fn accepted_names_stay_in_their_folder(name in hostile()) {
            if safe_component(&name) {
                let base = Path::new("C:\\downloads");
                let joined = base.join(&name);
                prop_assert_eq!(joined.parent(), Some(base));
                let mut parts = Path::new(&name).components();
                prop_assert!(matches!(parts.next(), Some(Component::Normal(_))));
                prop_assert!(parts.next().is_none());
                prop_assert!(!name.contains(':') && !name.ends_with('.') && !name.ends_with(' '));
            }
        }

        /// Whatever a server sends as Content-Disposition, the suggested
        /// name is either absent or a safe component.
        #[test]
        fn server_names_are_always_safe(
            plain in hostile(),
            ext in hostile(),
            quote in any::<bool>(),
            path in hostile(),
        ) {
            let encoded: String = percent_encoding::utf8_percent_encode(
                &ext,
                percent_encoding::NON_ALPHANUMERIC,
            )
            .to_string();
            let header = if quote {
                format!("attachment; filename=\"{plain}\"; filename*=UTF-8''{encoded}")
            } else {
                format!("attachment; filename={plain}; filename*=UTF-8''{ext}")
            };
            let url = Url::parse("https://h.test/").unwrap().join(&path);
            if let Ok(url) = url {
                if let Some(n) = suggested_name(&url, Some(&header)) {
                    prop_assert!(safe_component(&n), "{n:?}");
                }
                if let Some(n) = suggested_name(&url, None) {
                    prop_assert!(safe_component(&n), "{n:?}");
                }
            }
        }
    }
}
