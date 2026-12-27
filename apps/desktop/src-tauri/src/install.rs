//! Browser native-host registration and uninstall cleanup.
//!
//! The desktop registers itself on every start, for the signed-in user
//! (HKCU), so NSIS, MSI and portable copies all work without elevation.
//! `dkm.exe --uninstall [--purge]` undoes it; the installers call it.
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// Extension ID pinned by the public `key` in the extension manifest.
pub const EXTENSION_ID: &str = "fbimkpaaakkbcfhbibhhfoceenbjmekg";
const HOST: &str = "app.dkm.desktop";
const BROWSERS: [&str; 3] = [
    "Google\\Chrome",
    "Microsoft\\Edge",
    "BraveSoftware\\Brave-Browser",
];
const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
/// The autostart plugin names its Run value after the product.
const RUN_VALUE: &str = "DKM - Download Kinetic Manager";

/// Where one profile's registration lives.
pub struct Integration {
    /// Registry path under HKCU holding the browsers' keys ("Software").
    pub registry: String,
    /// Host name; an isolated profile (DKM_DATA_DIR) gets its own.
    pub name: String,
    /// `<data>\Native`, which holds host.json.
    pub native: PathBuf,
}

impl Integration {
    /// The running profile: same rules as `dkm_native::root`.
    pub fn current() -> Result<Self, String> {
        let isolated = std::env::var_os("DKM_DATA_DIR").filter(|v| !v.is_empty());
        let base = match &isolated {
            Some(p) => PathBuf::from(p),
            None => dirs::data_local_dir()
                .ok_or("Could not resolve local application data")?
                .join("DKM"),
        };
        if !base.is_absolute() {
            return Err("The data directory must be absolute".into());
        }
        Ok(Self {
            registry: "Software".into(),
            name: if isolated.is_some() {
                format!("{HOST}.isolated")
            } else {
                HOST.into()
            },
            native: base.join("Native"),
        })
    }

    fn manifest(&self) -> PathBuf {
        self.native.join("host.json")
    }
    fn key(&self, browser: &str) -> String {
        format!(
            "{}\\{browser}\\NativeMessagingHosts\\{}",
            self.registry, self.name
        )
    }

    /// Point every browser at `host_exe`, keeping extension IDs already
    /// allowed (development registrations) and adding the pinned one.
    /// Browsers registered to another manifest are left alone.
    pub fn register(&self, host_exe: &Path) -> Result<Vec<&'static str>, String> {
        if !host_exe.is_absolute() || !host_exe.is_file() {
            return Err(format!("Native host not found at {}", host_exe.display()));
        }
        let created = !self.native.exists();
        std::fs::create_dir_all(&self.native).map_err(|e| format!("Native folder: {e}"))?;
        if self.native.is_symlink() {
            return Err("The native messaging folder is a link".into());
        }
        if created {
            restrict_to_user(&self.native);
        }
        let manifest = self.manifest();
        let mut origins = vec![format!("chrome-extension://{EXTENSION_ID}/")];
        if let Ok(old) = std::fs::read(&manifest)
            && let Ok(v) = serde_json::from_slice::<Value>(&old)
            && let Some(list) = v["allowed_origins"].as_array()
        {
            for o in list.iter().filter_map(Value::as_str) {
                if dkm_native::authorized_shape(o) && !origins.iter().any(|x| x == o) {
                    origins.push(o.to_owned());
                }
            }
        }
        let body = json!({
            "name": self.name,
            "description": "DKM Browser Integration",
            "path": host_exe,
            "type": "stdio",
            "allowed_origins": origins,
        });
        write_atomic(
            &manifest,
            &serde_json::to_vec_pretty(&body).unwrap_or_default(),
        )?;
        let target = manifest.to_string_lossy().into_owned();
        let mut done = Vec::new();
        for browser in BROWSERS {
            let path = self.key(browser);
            let key = windows_registry::CURRENT_USER
                .create(&path)
                .map_err(|e| format!("Registry {path}: {e}"))?;
            match key.get_string("") {
                Ok(v) if !v.is_empty() && !v.eq_ignore_ascii_case(&target) => {
                    tracing::warn!(
                        browser,
                        "native host registered by another install; left as is"
                    );
                }
                _ => {
                    key.set_string("", &target)
                        .map_err(|e| format!("Registry {path}: {e}"))?;
                    done.push(browser);
                }
            }
        }
        Ok(done)
    }

    /// Remove this profile's registrations and manifest. Keys that point to
    /// another manifest are kept.
    pub fn unregister(&self) -> Result<(), String> {
        let target = self.manifest().to_string_lossy().into_owned();
        for browser in BROWSERS {
            let path = self.key(browser);
            let Ok(key) = windows_registry::CURRENT_USER.open(&path) else {
                continue;
            };
            if key
                .get_string("")
                .is_ok_and(|v| v.eq_ignore_ascii_case(&target))
            {
                drop(key);
                windows_registry::CURRENT_USER
                    .remove_tree(&path)
                    .map_err(|e| format!("Registry {path}: {e}"))?;
            }
        }
        match std::fs::remove_file(self.manifest()) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("host.json: {e}")),
        }
    }
}

/// Write through a temporary file in the same folder, then replace.
fn write_atomic(path: &Path, data: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let dir = path.parent().ok_or("No parent folder")?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| format!("{e}"))?;
    tmp.write_all(data).map_err(|e| format!("{e}"))?;
    tmp.as_file().sync_all().map_err(|e| format!("{e}"))?;
    tmp.persist(path).map_err(|e| format!("{}", e.error))?;
    Ok(())
}

/// Give only the current user access to a new IPC folder, as the
/// development script does. Best effort: the folder already sits in the
/// user's private local application data.
fn restrict_to_user(dir: &Path) {
    #[cfg(windows)]
    {
        let Some(sid) = current_sid() else { return };
        let ok = std::process::Command::new("icacls")
            .arg(dir)
            .args(["/inheritance:r", "/grant:r"])
            .arg(format!("*{sid}:(OI)(CI)F"))
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            tracing::warn!("could not restrict the native messaging folder");
        }
    }
    #[cfg(not(windows))]
    let _ = dir;
}

#[cfg(windows)]
fn current_sid() -> Option<String> {
    let out = std::process::Command::new("whoami")
        .args(["/user", "/fo", "csv", "/nh"])
        .output()
        .ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    let sid = text.trim().rsplit(',').next()?.trim_matches('"');
    (sid.starts_with("S-1-")
        && sid
            .bytes()
            .all(|b| b.is_ascii_digit() || b == b'-' || b == b'S'))
    .then(|| sid.to_owned())
}

/// Remove what DKM adds outside its install folder. With `purge`, also
/// delete the user's data folder and saved credentials.
pub fn uninstall(purge: bool) -> Result<(), String> {
    let mut errors = Vec::new();
    let integration = Integration::current()?;
    if let Err(e) = integration.unregister() {
        errors.push(e);
    }
    if let Ok(run) = windows_registry::CURRENT_USER.open(RUN_KEY)
        && run.get_string(RUN_VALUE).is_ok()
        && let Ok(run) = windows_registry::CURRENT_USER.create(RUN_KEY)
        && let Err(e) = run.remove_value(RUN_VALUE)
    {
        errors.push(format!("Autostart entry: {e}"));
    }
    if purge {
        if let Err(e) = crate::secrets::Secrets::app().delete_all() {
            errors.push(e);
        }
        let data = integration
            .native
            .parent()
            .map(Path::to_path_buf)
            .ok_or("No data folder")?;
        if let Err(e) = remove_data(&data) {
            errors.push(e);
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

/// Delete the data folder, refusing anything that does not look like it.
fn remove_data(data: &Path) -> Result<(), String> {
    if !data.exists() {
        return Ok(());
    }
    if data.is_symlink() || !data.join("settings.json").is_file() && !data.join("Native").is_dir() {
        return Err(format!(
            "{} does not look like a DKM data folder",
            data.display()
        ));
    }
    if let Some(inside) = user_folder_inside(data) {
        return Err(format!(
            "Kept {}: it contains the download folder {}",
            data.display(),
            inside.display()
        ));
    }
    std::fs::remove_dir_all(data).map_err(|e| format!("Data folder: {e}"))
}

/// A folder from the settings (download or category folder) that lies in
/// the data folder. Deleting the data folder would delete the user's files
/// there, for instance when Windows has no Downloads folder and DKM fell
/// back to its data folder.
fn user_folder_inside(data: &Path) -> Option<PathBuf> {
    fn walk(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::String(s) => out.push(s.clone()),
            Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
            Value::Object(o) => o.values().for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    let raw = std::fs::read(data.join("settings.json")).ok()?;
    let v: Value = serde_json::from_slice(&raw).ok()?;
    let mut strings = Vec::new();
    walk(&v, &mut strings);
    let base = data.to_string_lossy().to_lowercase();
    let base = base.trim_end_matches(['\\', '/']);
    strings
        .into_iter()
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .find(|p| {
            let p = p.to_string_lossy().to_lowercase();
            p == base || p.starts_with(&format!("{base}\\")) || p.starts_with(&format!("{base}/"))
        })
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn isolated() -> (Integration, tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("dkm-native.exe");
        std::fs::write(&exe, b"stub").unwrap();
        let i = Integration {
            registry: format!("Software\\DKM test {}", uuid::Uuid::new_v4()),
            name: HOST.into(),
            native: dir.path().join("data").join("Native"),
        };
        (i, dir, exe)
    }

    #[test]
    fn registers_merges_origins_and_unregisters_cleanly() {
        let (i, _dir, exe) = isolated();
        // A development registration allowed another extension.
        std::fs::create_dir_all(&i.native).unwrap();
        let dev = format!("chrome-extension://{}/", "a".repeat(32));
        std::fs::write(
            i.manifest(),
            json!({"allowed_origins": [dev, "https://evil.example/"]}).to_string(),
        )
        .unwrap();
        assert_eq!(i.register(&exe).unwrap().len(), 3);
        let v: Value = serde_json::from_slice(&std::fs::read(i.manifest()).unwrap()).unwrap();
        let origins: Vec<&str> = v["allowed_origins"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert_eq!(
            origins,
            [
                format!("chrome-extension://{EXTENSION_ID}/").as_str(),
                dev.as_str()
            ]
        );
        assert_eq!(v["path"], json!(exe));
        assert_eq!(v["name"], HOST);
        for b in BROWSERS {
            let key = windows_registry::CURRENT_USER.open(i.key(b)).unwrap();
            assert_eq!(key.get_string("").unwrap(), i.manifest().to_string_lossy());
        }
        // Registering again is idempotent.
        assert_eq!(i.register(&exe).unwrap().len(), 3);
        i.unregister().unwrap();
        for b in BROWSERS {
            assert!(windows_registry::CURRENT_USER.open(i.key(b)).is_err());
        }
        assert!(!i.manifest().exists());
        i.unregister().unwrap();
        windows_registry::CURRENT_USER
            .remove_tree(&i.registry)
            .unwrap();
    }

    #[test]
    fn foreign_registrations_are_kept() {
        let (i, _dir, exe) = isolated();
        let edge = i.key("Microsoft\\Edge");
        windows_registry::CURRENT_USER
            .create(&edge)
            .unwrap()
            .set_string("", "C:\\Other\\host.json")
            .unwrap();
        let done = i.register(&exe).unwrap();
        assert_eq!(done, ["Google\\Chrome", "BraveSoftware\\Brave-Browser"]);
        i.unregister().unwrap();
        let kept = windows_registry::CURRENT_USER.open(&edge).unwrap();
        assert_eq!(kept.get_string("").unwrap(), "C:\\Other\\host.json");
        windows_registry::CURRENT_USER
            .remove_tree(&i.registry)
            .unwrap();
    }

    #[test]
    fn missing_host_is_refused() {
        let (i, dir, _) = isolated();
        assert!(i.register(&dir.path().join("none.exe")).is_err());
        assert!(i.register(Path::new("dkm-native.exe")).is_err());
        assert!(!i.native.exists());
    }

    #[test]
    fn data_removal_refuses_unrelated_folders() {
        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().join("other");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("keep.txt"), b"x").unwrap();
        assert!(remove_data(&other).is_err());
        assert!(other.join("keep.txt").exists());
        let data = dir.path().join("DKM");
        std::fs::create_dir_all(data.join("Native")).unwrap();
        std::fs::write(data.join("settings.json"), b"{}").unwrap();
        remove_data(&data).unwrap();
        assert!(!data.exists());
        remove_data(&data).unwrap();
    }

    #[test]
    fn data_removal_keeps_a_download_folder_inside_it() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("DKM");
        std::fs::create_dir_all(data.join("Native")).unwrap();
        // Different case: Windows paths compare case-insensitively.
        let inside = data.to_string_lossy().to_uppercase();
        let settings = json!({"download_dir": inside, "categories": []});
        std::fs::write(data.join("settings.json"), settings.to_string()).unwrap();
        assert!(remove_data(&data).unwrap_err().contains("download folder"));
        assert!(data.join("Native").exists());
        let nested = json!({"download_dir": "D:\\Elsewhere", "categories": [{"folder": data.join("Videos")}]});
        std::fs::write(data.join("settings.json"), nested.to_string()).unwrap();
        assert!(remove_data(&data).is_err());
        // A sibling whose name starts with the same text is not inside.
        let sibling = json!({"download_dir": dir.path().join("DKM2"), "note": "not a path"});
        std::fs::write(data.join("settings.json"), sibling.to_string()).unwrap();
        remove_data(&data).unwrap();
        assert!(!data.exists());
    }
}
