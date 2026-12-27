//! Mark-of-the-Web: tag a downloaded file as coming from the Internet so
//! Windows SmartScreen, Office Protected View and script hosts treat it as
//! untrusted, as browsers do. The tag is the `Zone.Identifier` NTFS stream.
use std::path::Path;

/// Internet zone, as written by browsers for downloads.
const INTERNET: u8 = 3;

/// The stream text. `source` must already be redacted: it is stored with
/// the file and readable by anyone who can read the file.
pub fn zone_identifier(source: Option<&str>) -> String {
    let mut text = format!("[ZoneTransfer]\r\nZoneId={INTERNET}\r\n");
    if let Some(s) = source.filter(|s| !s.chars().any(char::is_control)) {
        text.push_str("HostUrl=");
        text.push_str(s);
        text.push_str("\r\n");
    }
    text
}

/// Write the mark on `path`. Volumes without alternate streams (FAT32,
/// some network shares) return an error the caller may log and ignore.
#[cfg(windows)]
pub fn mark_downloaded(path: &Path, source: Option<&str>) -> std::io::Result<()> {
    let mut stream = path.as_os_str().to_owned();
    stream.push(":Zone.Identifier");
    std::fs::write(stream, zone_identifier(source))
}
#[cfg(not(windows))]
pub fn mark_downloaded(_path: &Path, _source: Option<&str>) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn writes_the_internet_zone_without_control_characters() {
        assert_eq!(
            zone_identifier(Some("https://h.test/a.zip")),
            "[ZoneTransfer]\r\nZoneId=3\r\nHostUrl=https://h.test/a.zip\r\n"
        );
        assert!(!zone_identifier(Some("https://h/a\r\nZoneId=0")).contains("ZoneId=0"));
        #[cfg(windows)]
        {
            let dir = std::env::temp_dir().join(format!("dkm-zone-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let file = dir.join("f.exe");
            std::fs::write(&file, b"data").unwrap();
            mark_downloaded(&file, Some("https://h.test/f.exe")).unwrap();
            let mut stream = file.as_os_str().to_owned();
            stream.push(":Zone.Identifier");
            let text = std::fs::read_to_string(stream).unwrap();
            assert!(text.contains("ZoneId=3"));
            // The data stream is unchanged.
            assert_eq!(std::fs::read(&file).unwrap(), b"data");
            std::fs::remove_dir_all(dir).unwrap();
        }
    }
}
