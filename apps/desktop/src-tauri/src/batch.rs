//! Batch import from TXT/CSV, history export and clipboard URL detection.
use serde::{Deserialize, Serialize};
use url::Url;

pub const MAX_ROWS: usize = 10_000;
pub const MAX_IMPORT_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct ImportRow {
    pub line: usize,
    pub url: String,
    pub file_name: Option<String>,
    pub directory: Option<String>,
    pub checksum: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ImportIssue {
    pub line: usize,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreview {
    pub rows: Vec<ImportRow>,
    pub issues: Vec<ImportIssue>,
}

fn valid_url(raw: &str) -> Result<Url, &'static str> {
    let u = Url::parse(raw.trim()).map_err(|_| "not a valid URL")?;
    if !matches!(u.scheme(), "http" | "https") || !u.has_host() {
        return Err("only HTTP and HTTPS URLs can be downloaded");
    }
    if !u.username().is_empty() || u.password().is_some() {
        return Err("URLs must not embed credentials");
    }
    Ok(u)
}

/// Split one CSV record (RFC 4180 quoting) that fits on a line.
fn csv_fields(line: &str) -> Result<Vec<String>, &'static str> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = line.chars().peekable();
    let mut quoted = false;
    let mut started = false;
    while let Some(c) = chars.next() {
        match (quoted, c) {
            (true, '"') if chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            (true, '"') => quoted = false,
            (true, c) => cur.push(c),
            (false, '"') if !started => {
                quoted = true;
                started = true;
            }
            (false, '"') => return Err("unexpected quote"),
            (false, ',') => {
                out.push(std::mem::take(&mut cur).trim().to_owned());
                started = false;
            }
            (false, c) => {
                if !c.is_whitespace() {
                    started = true;
                }
                cur.push(c)
            }
        }
    }
    if quoted {
        return Err("unterminated quote");
    }
    out.push(cur.trim().to_owned());
    Ok(out)
}

/// Parse a TXT (one URL per line, `#` comments) or CSV list.
/// CSV columns: url, file name, folder, checksum; a header row is optional.
pub fn parse_import(text: &str, csv: bool) -> ImportPreview {
    let mut p = ImportPreview::default();
    let mut seen = std::collections::HashSet::new();
    for (i, raw) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = i + 1;
        let t = raw.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if p.rows.len() >= MAX_ROWS {
            p.issues.push(ImportIssue {
                line,
                message: format!("only the first {MAX_ROWS} downloads are imported"),
            });
            break;
        }
        let fields = if csv {
            match csv_fields(t) {
                Ok(f) => f,
                Err(e) => {
                    p.issues.push(ImportIssue {
                        line,
                        message: e.into(),
                    });
                    continue;
                }
            }
        } else {
            vec![t.to_owned()]
        };
        if csv && line == 1 && fields[0].eq_ignore_ascii_case("url") {
            continue;
        }
        let opt = |n: usize| {
            fields
                .get(n)
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        let url = match valid_url(&fields[0]) {
            Ok(u) => u.to_string(),
            Err(e) => {
                p.issues.push(ImportIssue {
                    line,
                    message: e.into(),
                });
                continue;
            }
        };
        let row = ImportRow {
            line,
            url,
            file_name: opt(1),
            directory: opt(2),
            checksum: opt(3),
        };
        if let Some(n) = &row.file_name
            && !http_transport::safe_component(n)
        {
            p.issues.push(ImportIssue {
                line,
                message: "invalid file name".into(),
            });
            continue;
        }
        if let Some(d) = &row.directory
            && !std::path::Path::new(d).is_absolute()
        {
            p.issues.push(ImportIssue {
                line,
                message: "folder must be an absolute path".into(),
            });
            continue;
        }
        if let Some(c) = &row.checksum
            && let Err(e) = download_engine::checksum::Checksum::parse(c)
        {
            p.issues.push(ImportIssue {
                line,
                message: e.to_string(),
            });
            continue;
        }
        if !seen.insert(row.url.clone()) {
            p.issues.push(ImportIssue {
                line,
                message: "duplicate URL in this list".into(),
            });
            continue;
        }
        p.rows.push(row);
    }
    p
}

/// One history row as exported. URLs are always redacted.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryRow {
    pub id: u64,
    pub file_name: String,
    pub destination: String,
    pub source: String,
    pub state: String,
    pub size: Option<u64>,
    pub sha256: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

fn csv_cell(s: &str) -> String {
    // Quote always, and defuse spreadsheet formula injection.
    let s = if s.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{s}")
    } else {
        s.to_owned()
    };
    format!("\"{}\"", s.replace('"', "\"\""))
}

pub fn export_history(rows: &[HistoryRow], csv: bool) -> Result<String, String> {
    if !csv {
        return serde_json::to_string_pretty(rows).map_err(|e| e.to_string());
    }
    let mut out =
        String::from("id,file_name,destination,source,state,size,sha256,created_at,updated_at\r\n");
    for r in rows {
        let cells = [
            r.id.to_string(),
            csv_cell(&r.file_name),
            csv_cell(&r.destination),
            csv_cell(&r.source),
            csv_cell(&r.state),
            r.size.map(|n| n.to_string()).unwrap_or_default(),
            r.sha256.clone().unwrap_or_default(),
            r.created_at.to_string(),
            r.updated_at.to_string(),
        ];
        out.push_str(&cells.join(","));
        out.push_str("\r\n");
    }
    Ok(out)
}

/// The first downloadable URL in clipboard text: an HTTP(S) URL whose path
/// ends with one of `extensions`. Text over 4 KiB is ignored.
pub fn clipboard_url(text: &str, extensions: &[String]) -> Option<String> {
    if text.len() > 4096 {
        return None;
    }
    text.split_whitespace()
        .map(|w| w.trim_matches(|c: char| matches!(c, '<' | '>' | '"' | '\'' | '(' | ')' | ',')))
        .filter_map(|w| valid_url(w).ok())
        .find(|u| {
            u.path_segments()
                .and_then(|mut s| s.next_back())
                .and_then(|n| n.rsplit_once('.'))
                .is_some_and(|(_, e)| extensions.iter().any(|x| x.eq_ignore_ascii_case(e)))
        })
        .map(|u| u.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn txt_import_validates_with_line_numbers() {
        let p = parse_import(
            "\u{feff}https://a.example/x.zip\n\n# note\nftp://b/x\nnot a url\nhttps://u:p@c/x\nhttps://a.example/x.zip\nhttp://d.example/y",
            false,
        );
        assert_eq!(p.rows.iter().map(|r| r.line).collect::<Vec<_>>(), [1, 8]);
        assert_eq!(
            p.issues.iter().map(|i| i.line).collect::<Vec<_>>(),
            [4, 5, 6, 7]
        );
    }
    #[test]
    fn csv_import_reads_columns_and_quotes() {
        let p = parse_import(
            "url,file,folder,checksum\nhttps://a/x.bin,\"my, file.bin\",C:\\D,md5:900150983cd24fb0d6963f7d28e17f72\nhttps://a/y,\"bad\"x\"\nhttps://a/z,../evil\nhttps://a/w,,rel\\dir\nhttps://a/v,,,md5:12",
            true,
        );
        assert_eq!(p.rows.len(), 1);
        assert_eq!(p.rows[0].file_name.as_deref(), Some("my, file.bin"));
        assert_eq!(p.rows[0].directory.as_deref(), Some("C:\\D"));
        assert_eq!(
            p.issues.iter().map(|i| i.line).collect::<Vec<_>>(),
            [3, 4, 5, 6]
        );
        assert_eq!(csv_fields(r#""a ""q"" b",c"#).unwrap(), ["a \"q\" b", "c"]);
    }
    #[test]
    fn import_is_bounded() {
        let text: String = (0..MAX_ROWS + 5)
            .map(|i| format!("https://h/{i}.bin\n"))
            .collect();
        let p = parse_import(&text, false);
        assert_eq!(p.rows.len(), MAX_ROWS);
        assert_eq!(p.issues.len(), 1);
    }
    #[test]
    fn history_export_quotes_and_defuses_formulas() {
        let rows = vec![HistoryRow {
            id: 1,
            file_name: "=cmd|' /C calc'!A0".into(),
            destination: "C:\\a \"b\".bin".into(),
            source: "https://h/x?token=***".into(),
            state: "Completed".into(),
            size: Some(3),
            sha256: None,
            created_at: 1,
            updated_at: 2,
        }];
        let csv = export_history(&rows, true).unwrap();
        assert!(csv.contains("\"'=cmd|' /C calc'!A0\""));
        assert!(csv.contains("\"C:\\a \"\"b\"\".bin\""));
        let json = export_history(&rows, false).unwrap();
        assert!(json.contains("token=***"));
    }
    #[test]
    fn clipboard_detection_only_offers_downloadable_links() {
        let ext: Vec<String> = ["zip", "mp4"].map(String::from).into();
        assert_eq!(
            clipboard_url("see <https://h.example/a/b.ZIP?x=1> now", &ext).as_deref(),
            Some("https://h.example/a/b.ZIP?x=1")
        );
        assert_eq!(clipboard_url("https://h.example/page.html", &ext), None);
        assert_eq!(clipboard_url("javascript:alert(1).zip", &ext), None);
        assert_eq!(clipboard_url("file:///c/x.zip", &ext), None);
        assert_eq!(clipboard_url(&"x".repeat(5000), &ext), None);
    }
}

#[cfg(test)]
mod properties {
    use super::*;
    use proptest::prelude::*;

    fn quote(field: &str) -> String {
        format!("\"{}\"", field.replace('"', "\"\""))
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(2000))]
        /// RFC 4180 quoting round-trips through the parser, including
        /// commas and doubled quotes inside fields.
        #[test]
        fn quoted_fields_round_trip(fields in proptest::collection::vec("[a-zA-Z0-9 ,\"=;:/._-]{0,20}", 1..6)) {
            let line = fields.iter().map(|f| quote(f)).collect::<Vec<_>>().join(",");
            let parsed = csv_fields(&line).unwrap();
            let trimmed: Vec<String> = fields.iter().map(|f| f.trim().to_owned()).collect();
            prop_assert_eq!(parsed, trimmed);
        }

        /// Any file content yields only valid rows: HTTP(S) URLs without
        /// credentials, safe names, absolute folders, unique URLs, and line
        /// numbers inside the file.
        #[test]
        fn imported_rows_are_always_valid(
            text in "([ -~]{0,60}(\r?\n)){0,30}",
            prefix in prop::sample::select(vec!["", "https://h.test/", "http://u:p@h/", "file:///C:/", "\"https://h/a,b\","]),
            csv in any::<bool>(),
        ) {
            let text = format!("{prefix}{text}");
            let lines = text.lines().count().max(1);
            let p = parse_import(&text, csv);
            let mut seen = std::collections::HashSet::new();
            for r in &p.rows {
                let u = Url::parse(&r.url).unwrap();
                prop_assert!(matches!(u.scheme(), "http" | "https"));
                prop_assert!(u.username().is_empty() && u.password().is_none());
                prop_assert!(r.file_name.as_deref().is_none_or(http_transport::safe_component));
                prop_assert!(r.directory.as_deref().is_none_or(|d| std::path::Path::new(d).is_absolute()));
                prop_assert!(seen.insert(r.url.clone()));
                prop_assert!(r.line >= 1 && r.line <= lines);
            }
        }
    }
}
