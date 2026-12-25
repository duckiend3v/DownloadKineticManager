use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};

fn default_language() -> String {
    "en".into()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DesktopSettings {
    pub download_dir: String,
    pub max_concurrent_downloads: u16,
    pub default_workers: u16,
    pub adaptive_concurrency: bool,
    pub dynamic_segmentation: bool,
    pub block_kib: usize,
    pub memory_mib: usize,
    pub preallocate: bool,
    pub progress_hz: u8,
    pub close_to_tray: bool,
    pub notify_on_complete: bool,
    pub max_retries: u16,
    #[serde(default = "default_language")]
    pub language: String,
    /// Folder containing ffmpeg and ffprobe. PATH is searched when unset.
    #[serde(default)]
    pub ffmpeg_dir: Option<String>,
}

impl DesktopSettings {
    pub fn default_for(download_dir: PathBuf) -> Self {
        Self {
            download_dir: download_dir.to_string_lossy().into_owned(),
            max_concurrent_downloads: 3,
            default_workers: 8,
            adaptive_concurrency: true,
            dynamic_segmentation: false,
            block_kib: 256,
            memory_mib: 64,
            preallocate: false,
            progress_hz: 6,
            close_to_tray: true,
            notify_on_complete: true,
            max_retries: 2,
            language: default_language(),
            ffmpeg_dir: None,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.download_dir.trim().is_empty() {
            return Err("Download directory is required".into());
        }
        let dir = Path::new(&self.download_dir);
        if !dir.is_absolute() {
            return Err("Download directory must be an absolute path".into());
        }
        if !(1..=8).contains(&self.max_concurrent_downloads) {
            return Err("Max concurrent downloads must be between 1 and 8".into());
        }
        if !(1..=64).contains(&self.default_workers) {
            return Err("Default workers must be between 1 and 64".into());
        }
        if !matches!(self.block_kib, 64 | 128 | 256 | 512 | 1024) {
            return Err("Disk block size must be 64, 128, 256, 512, or 1024 KiB".into());
        }
        let min_memory_mib = (self.block_kib * 4).div_ceil(1024).max(1);
        if self.memory_mib < min_memory_mib || self.memory_mib > 2048 {
            return Err(format!(
                "Memory budget must be between {min_memory_mib} and 2048 MiB"
            ));
        }
        if !(4..=10).contains(&self.progress_hz) {
            return Err("Progress update rate must be between 4 and 10 Hz".into());
        }
        if self.max_retries > 20 {
            return Err("Max retries must be between 0 and 20".into());
        }
        if let Some(d) = &self.ffmpeg_dir
            && (d.trim().is_empty() || !Path::new(d).is_absolute())
        {
            return Err("FFmpeg folder must be an absolute path".into());
        }
        if !matches!(self.language.as_str(), "en" | "vi") {
            return Err("Language must be 'en' or 'vi'".into());
        }
        Ok(())
    }

    pub fn tick_interval(&self) -> std::time::Duration {
        let hz = u64::from(self.progress_hz.clamp(4, 10));
        std::time::Duration::from_millis(1000 / hz)
    }
}

pub fn resolve_data_dir() -> Result<PathBuf, String> {
    for key in ["DKM_DATA_DIR", "VELOCITYDM_DATA_DIR"] {
        if let Some(custom) = std::env::var_os(key)
            && !custom.is_empty()
        {
            let path = PathBuf::from(custom);
            fs::create_dir_all(&path)
                .map_err(|e| format!("Failed to create data directory: {e}"))?;
            return Ok(path);
        }
    }
    let base =
        dirs::data_local_dir().ok_or("Could not resolve local application data directory")?;
    let path = base.join("DKM");
    fs::create_dir_all(&path).map_err(|e| format!("Failed to create data directory: {e}"))?;
    Ok(path)
}

pub fn resolve_default_download_dir() -> Result<PathBuf, String> {
    for key in ["DKM_DOWNLOAD_DIR", "VELOCITYDM_DOWNLOAD_DIR"] {
        if let Some(custom) = std::env::var_os(key)
            && !custom.is_empty()
        {
            let path = PathBuf::from(custom);
            fs::create_dir_all(&path)
                .map_err(|e| format!("Failed to create download directory: {e}"))?;
            return Ok(path);
        }
    }
    if let Some(dl) = dirs::download_dir() {
        let _ = fs::create_dir_all(&dl);
        return Ok(dl);
    }
    resolve_data_dir()
}

pub fn load_settings(data_dir: &Path) -> Result<DesktopSettings, String> {
    let default_dir = resolve_default_download_dir()?;
    let path = data_dir.join("settings.json");
    if !path.exists() {
        return Ok(DesktopSettings::default_for(default_dir));
    }
    let raw = fs::read_to_string(&path).map_err(|e| format!("Failed to read settings: {e}"))?;
    let parsed: DesktopSettings =
        serde_json::from_str(&raw).map_err(|e| format!("Failed to parse settings: {e}"))?;
    parsed.validate()?;
    Ok(parsed)
}

pub fn save_settings(data_dir: &Path, settings: &DesktopSettings) -> Result<(), String> {
    settings.validate()?;
    let target_dir = Path::new(&settings.download_dir);
    fs::create_dir_all(target_dir)
        .map_err(|e| format!("Failed to create download directory: {e}"))?;
    fs::create_dir_all(data_dir).map_err(|e| format!("Failed to create data directory: {e}"))?;
    let path = data_dir.join("settings.json");
    let temp = data_dir.join("settings.json.tmp");
    let json = serde_json::to_string_pretty(settings)
        .map_err(|e| format!("Failed to encode settings: {e}"))?;
    let mut file = File::create(&temp)
        .map_err(|e| format!("Failed to create temporary settings file: {e}"))?;
    file.write_all(json.as_bytes())
        .map_err(|e| format!("Failed to write settings: {e}"))?;
    file.sync_all()
        .map_err(|e| format!("Failed to sync settings: {e}"))?;
    drop(file);
    fs::rename(&temp, &path).map_err(|e| format!("Failed to save settings: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_progress_hz_language_and_limits() {
        let dir = std::env::temp_dir();
        let mut s = DesktopSettings::default_for(dir);
        assert_eq!(s.language, "en");
        assert!(s.validate().is_ok());
        assert_eq!(s.tick_interval(), std::time::Duration::from_millis(166));

        s.language = "vi".into();
        assert!(s.validate().is_ok());
        for bad_lang in ["", "fr", "EN", "vi-VN"] {
            s.language = bad_lang.into();
            assert!(s.validate().is_err(), "expected {bad_lang:?} to fail");
        }
        s.language = "en".into();

        for bad_hz in [0, 3, 11, 60] {
            s.progress_hz = bad_hz;
            assert!(s.validate().is_err());
        }
        s.progress_hz = 10;
        assert_eq!(s.tick_interval(), std::time::Duration::from_millis(100));

        s.block_kib = 300;
        assert!(s.validate().is_err());
        s.block_kib = 1024;
        s.memory_mib = 2;
        assert!(s.validate().is_err());
        s.memory_mib = 4;
        assert!(s.validate().is_ok());

        s.max_retries = 21;
        assert!(s.validate().is_err());
        s.max_retries = 2;

        s.download_dir = "relative/path".into();
        assert!(s.validate().is_err());
    }

    #[test]
    fn legacy_settings_default_language_and_roundtrip() {
        let dir = std::env::temp_dir().join(format!(
            "dkm-settings-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let legacy_json = serde_json::json!({
            "downloadDir": dir.to_string_lossy(),
            "maxConcurrentDownloads": 3,
            "defaultWorkers": 8,
            "adaptiveConcurrency": true,
            "dynamicSegmentation": false,
            "blockKib": 256,
            "memoryMib": 64,
            "preallocate": false,
            "progressHz": 6,
            "closeToTray": true,
            "notifyOnComplete": true,
            "maxRetries": 2
        });
        fs::write(
            dir.join("settings.json"),
            serde_json::to_string(&legacy_json).unwrap(),
        )
        .unwrap();
        let loaded = load_settings(&dir).unwrap();
        assert_eq!(loaded.language, "en");

        let mut updated = loaded.clone();
        updated.language = "vi".into();
        save_settings(&dir, &updated).unwrap();
        let reloaded = load_settings(&dir).unwrap();
        assert_eq!(reloaded, updated);
        assert!(!dir.join("settings.json.tmp").exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
