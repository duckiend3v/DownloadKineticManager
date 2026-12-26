//! File categories, automatic folder organization, duplicate handling and the
//! executable guard used before opening a downloaded file.
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Category {
    pub name: String,
    /// Lowercase extensions without the dot.
    pub extensions: Vec<String>,
    /// A subfolder of the download folder, or an absolute folder.
    pub folder: String,
}

fn cat(name: &str, folder: &str, ext: &str) -> Category {
    Category {
        name: name.into(),
        extensions: ext.split_whitespace().map(str::to_owned).collect(),
        folder: folder.into(),
    }
}

/// Sensible defaults; users edit, add and remove categories in Settings.
pub fn default_categories() -> Vec<Category> {
    vec![
        cat(
            "Video",
            "Video",
            "mp4 mkv webm avi mov wmv flv m4v ts mpg mpeg 3gp",
        ),
        cat("Music", "Music", "mp3 m4a aac flac wav ogg opus wma"),
        cat(
            "Documents",
            "Documents",
            "pdf doc docx xls xlsx ppt pptx odt ods txt rtf epub csv",
        ),
        cat(
            "Compressed",
            "Compressed",
            "zip rar 7z tar gz bz2 xz zst iso",
        ),
        cat("Programs", "Programs", "exe msi msix appx apk dmg deb rpm"),
        cat(
            "Pictures",
            "Pictures",
            "jpg jpeg png gif webp bmp svg heic tiff",
        ),
    ]
}

pub const MAX_CATEGORIES: usize = 32;

pub fn validate(categories: &[Category]) -> Result<(), String> {
    if categories.len() > MAX_CATEGORIES {
        return Err(format!("At most {MAX_CATEGORIES} categories"));
    }
    let mut seen_names = std::collections::HashSet::new();
    let mut seen_ext = std::collections::HashMap::new();
    for c in categories {
        let name = c.name.trim();
        if name.is_empty() || name.len() > 40 || name.chars().any(char::is_control) {
            return Err("Category names must be 1 to 40 characters".into());
        }
        if !seen_names.insert(name.to_lowercase()) {
            return Err(format!("Duplicate category {name}"));
        }
        if c.extensions.is_empty() || c.extensions.len() > 64 {
            return Err(format!("{name}: list 1 to 64 extensions"));
        }
        for e in &c.extensions {
            if e.is_empty()
                || e.len() > 16
                || !e
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            {
                return Err(format!(
                    "{name}: extensions are lowercase letters and digits, without dots"
                ));
            }
            if let Some(other) = seen_ext.insert(e.clone(), name.to_owned()) {
                return Err(format!(".{e} is in both {other} and {name}"));
            }
        }
        let folder = Path::new(c.folder.trim());
        let relative_ok = !folder.as_os_str().is_empty()
            && folder.components().all(|p| matches!(p, Component::Normal(s) if http_transport::safe_component(&s.to_string_lossy())));
        if !folder.is_absolute() && !relative_ok {
            return Err(format!(
                "{name}: folder must be an absolute path or a plain subfolder name"
            ));
        }
    }
    Ok(())
}

fn extension(file_name: &str) -> Option<String> {
    Path::new(file_name)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
}

pub fn category_for<'a>(file_name: &str, categories: &'a [Category]) -> Option<&'a Category> {
    let ext = extension(file_name)?;
    categories.iter().find(|c| c.extensions.contains(&ext))
}

/// The folder a new download goes to.
pub fn folder_for(
    base: &Path,
    file_name: &str,
    categories: &[Category],
    organize: bool,
) -> PathBuf {
    if !organize {
        return base.to_owned();
    }
    match category_for(file_name, categories) {
        Some(c) if Path::new(&c.folder).is_absolute() => PathBuf::from(&c.folder),
        Some(c) => base.join(c.folder.trim()),
        None => base.to_owned(),
    }
}

/// What to do when the destination file already exists.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum Duplicate {
    /// Save as "name (1).ext".
    #[default]
    Rename,
    /// Do not add the download.
    Skip,
    /// Replace the existing file; requires explicit confirmation.
    Overwrite,
}

/// What enqueueing does about an existing destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DuplicateAction {
    /// Go ahead (Rename picks a free name later).
    Proceed,
    /// Delete the existing file first.
    Replace,
}

/// Decide what to do with `name` under `policy`. `reserved` means another
/// download in the list owns that path.
pub fn duplicate_action(
    policy: Duplicate,
    name: &str,
    exists: bool,
    reserved: bool,
    confirmed: bool,
) -> Result<DuplicateAction, String> {
    match policy {
        Duplicate::Rename => Ok(DuplicateAction::Proceed),
        Duplicate::Skip if exists || reserved => Err(format!("Skipped: {name} already exists")),
        Duplicate::Skip => Ok(DuplicateAction::Proceed),
        Duplicate::Overwrite if reserved => Err(format!(
            "{name} belongs to another download in the list; remove that one first"
        )),
        Duplicate::Overwrite if exists && !confirmed => {
            Err(format!("Confirm replacing the existing file {name}"))
        }
        Duplicate::Overwrite if exists => Ok(DuplicateAction::Replace),
        Duplicate::Overwrite => Ok(DuplicateAction::Proceed),
    }
}

/// Extensions Windows can execute or that run code when opened.
const EXECUTABLE: &[&str] = &[
    "exe",
    "msi",
    "msix",
    "msixbundle",
    "appx",
    "appxbundle",
    "bat",
    "cmd",
    "com",
    "scr",
    "pif",
    "cpl",
    "ps1",
    "psm1",
    "vbs",
    "vbe",
    "js",
    "jse",
    "wsf",
    "wsh",
    "hta",
    "jar",
    "lnk",
    "reg",
    "inf",
    "application",
    "gadget",
    "msc",
    "msp",
    "scf",
    "url",
    "library-ms",
    "settingcontent-ms",
];

pub fn is_executable(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .and_then(extension)
        .is_some_and(|e| EXECUTABLE.contains(&e.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn defaults_are_valid_and_route_by_extension() {
        let c = default_categories();
        validate(&c).unwrap();
        let base = Path::new(r"C:\Users\me\Downloads");
        assert_eq!(folder_for(base, "Clip.MP4", &c, true), base.join("Video"));
        assert_eq!(
            folder_for(base, "a.tar.gz", &c, true),
            base.join("Compressed")
        );
        assert_eq!(folder_for(base, "noext", &c, true), base);
        assert_eq!(folder_for(base, "x.unknown", &c, true), base);
        assert_eq!(folder_for(base, "Clip.mp4", &c, false), base);
        let abs = vec![cat("Iso", r"D:\Images", "iso")];
        assert_eq!(
            folder_for(base, "w.iso", &abs, true),
            PathBuf::from(r"D:\Images")
        );
    }
    #[test]
    fn rejects_invalid_rules() {
        for bad in [
            vec![cat("", "V", "mp4")],
            vec![cat("V", "V", "")],
            vec![cat("V", "V", ".mp4")],
            vec![cat("V", "V", "MP4")],
            vec![cat("V", "..", "mp4")],
            vec![cat("V", r"a\..\b", "mp4")],
            vec![cat("V", "CON", "mp4")],
            vec![cat("V", "V", "mp4"), cat("W", "W", "mp4")],
            vec![cat("V", "V", "mp4"), cat("v", "W", "mkv")],
        ] {
            assert!(validate(&bad).is_err(), "{bad:?}");
        }
        assert!(validate(&vec![cat("V", "V", "mp4"); MAX_CATEGORIES + 1]).is_err());
        validate(&[cat("V", r"Media\Video", "mp4")]).unwrap();
    }
    #[test]
    fn duplicate_policy_decides_before_any_byte_is_written() {
        use Duplicate::*;
        use DuplicateAction::*;
        let d = |p, e, r, c| duplicate_action(p, "a.bin", e, r, c);
        assert_eq!(d(Rename, true, true, false), Ok(Proceed));
        assert_eq!(d(Skip, false, false, false), Ok(Proceed));
        assert!(
            d(Skip, true, false, false)
                .unwrap_err()
                .starts_with("Skipped")
        );
        assert!(d(Skip, false, true, false).is_err());
        assert!(
            d(Overwrite, true, false, false)
                .unwrap_err()
                .starts_with("Confirm replacing")
        );
        assert_eq!(d(Overwrite, true, false, true), Ok(Replace));
        assert_eq!(d(Overwrite, false, false, false), Ok(Proceed));
        assert!(d(Overwrite, true, true, true).is_err());
    }
    #[test]
    fn executables_are_recognized() {
        for e in [
            "setup.exe",
            "A.MSI",
            "run.bat",
            "x.ps1",
            "s.lnk",
            "y.js",
            "z.hta",
        ] {
            assert!(is_executable(Path::new(e)), "{e}");
        }
        for e in ["movie.mp4", "doc.pdf", "archive.zip", "exe", "readme"] {
            assert!(!is_executable(Path::new(e)), "{e}");
        }
    }
}
