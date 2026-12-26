//! Global network settings, per-download overrides and their resolution into
//! an engine [`Profile`]. Secrets are fetched from [`Secrets`] at run time and
//! never stored in these structures' serialized form.
use crate::secrets::{self, Secrets};
use http_transport::{Profile, Proxy, ProxyMode, RetryPolicy, check_header, is_sensitive};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HeaderSetting {
    pub name: String,
    /// Empty for a sensitive header whose value lives in secure storage.
    #[serde(default)]
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct NetworkSettings {
    /// "system", "direct" or "manual".
    pub proxy_mode: String,
    pub proxy_url: String,
    pub proxy_user: String,
    /// True when a password is stored in Windows Credential Manager.
    pub proxy_password_saved: bool,
    pub user_agent: String,
    /// Sent with every download, so credentials are refused here.
    pub headers: Vec<HeaderSetting>,
    pub retry_base_ms: u64,
    pub retry_max_ms: u64,
    /// Global limit in KiB/s, 0 for none.
    pub speed_limit_kib: u64,
}
impl Default for NetworkSettings {
    fn default() -> Self {
        Self {
            proxy_mode: "system".into(),
            proxy_url: String::new(),
            proxy_user: String::new(),
            proxy_password_saved: false,
            user_agent: String::new(),
            headers: Vec::new(),
            retry_base_ms: 100,
            retry_max_ms: 3200,
            speed_limit_kib: 0,
        }
    }
}

pub const MAX_SPEED_KIB: u64 = 10 * 1024 * 1024;

pub fn check_speed(kib: u64) -> Result<(), String> {
    if kib > MAX_SPEED_KIB {
        return Err("Speed limit must be at most 10 GiB/s".into());
    }
    Ok(())
}

fn proxy_mode(
    mode: &str,
    url: &str,
    user: &str,
    password: Option<&str>,
) -> Result<ProxyMode, String> {
    Ok(match mode {
        "system" => ProxyMode::System,
        "direct" => ProxyMode::Direct,
        "manual" => ProxyMode::Manual(
            Proxy::new(url, Some(user).filter(|u| !u.is_empty()), password)
                .map_err(|e| format!("Proxy: {e}"))?,
        ),
        _ => return Err("Proxy mode must be system, direct or manual".into()),
    })
}

impl NetworkSettings {
    pub fn validate(&self) -> Result<(), String> {
        proxy_mode(&self.proxy_mode, &self.proxy_url, &self.proxy_user, None)?;
        RetryPolicy::new(self.retry_base_ms, self.retry_max_ms).map_err(|e| e.to_string())?;
        check_speed(self.speed_limit_kib)?;
        let mut p = Profile::default()
            .with_user_agent(&self.user_agent)
            .map_err(|e| e.to_string())?;
        for h in &self.headers {
            let (name, _) =
                check_header(&h.name, &h.value).map_err(|e| format!("{}: {e}", h.name))?;
            if is_sensitive(&name) {
                return Err(format!(
                    "{} would be sent to every site; set it on a single download instead",
                    h.name
                ));
            }
            p = p
                .with_header(&h.name, &h.value)
                .map_err(|e| format!("{}: {e}", h.name))?;
        }
        Ok(())
    }
}

/// Per-download settings, persisted without secrets.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct TaskOptions {
    /// None follows the global setting; otherwise "system", "direct" or "manual".
    pub proxy_mode: Option<String>,
    pub proxy_url: String,
    pub proxy_user: String,
    pub proxy_password_saved: bool,
    pub user_agent: Option<String>,
    /// Added to (and overriding by name) the global headers. Sensitive values
    /// are blank here and kept in secure storage.
    pub headers: Vec<HeaderSetting>,
    /// KiB/s, 0 for none.
    pub speed_limit_kib: u64,
    /// `algorithm:hex` verified after completion.
    pub checksum: Option<String>,
    /// The result of that verification, once run.
    pub verified: Option<bool>,
}
impl TaskOptions {
    pub fn validate(&self) -> Result<(), String> {
        if let Some(m) = &self.proxy_mode {
            proxy_mode(m, &self.proxy_url, &self.proxy_user, None)?;
        }
        check_speed(self.speed_limit_kib)?;
        if let Some(ua) = &self.user_agent {
            Profile::default()
                .with_user_agent(ua)
                .map_err(|e| e.to_string())?;
        }
        if self.headers.len() > http_transport::MAX_HEADERS {
            return Err("Too many headers".into());
        }
        for h in &self.headers {
            check_header(&h.name, if h.value.is_empty() { "x" } else { &h.value })
                .map_err(|e| format!("{}: {e}", h.name))?;
        }
        if let Some(c) = &self.checksum {
            download_engine::checksum::Checksum::parse(c).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

/// Build the engine profile for one run, reading secrets from secure storage.
/// Blocking: call through [`Secrets::run`].
pub fn resolve(
    global: &NetworkSettings,
    task: Option<&TaskOptions>,
    id: u64,
    secrets: &Secrets,
) -> Result<Profile, String> {
    let proxy = match task.and_then(|t| t.proxy_mode.as_deref().map(|m| (m, t))) {
        Some((mode, t)) => {
            let pw = if mode == "manual" && t.proxy_password_saved {
                secrets.get(&secrets::task_proxy(id))?
            } else {
                None
            };
            proxy_mode(mode, &t.proxy_url, &t.proxy_user, pw.as_deref())?
        }
        None => {
            let pw = if global.proxy_mode == "manual" && global.proxy_password_saved {
                secrets.get(secrets::GLOBAL_PROXY)?
            } else {
                None
            };
            proxy_mode(
                &global.proxy_mode,
                &global.proxy_url,
                &global.proxy_user,
                pw.as_deref(),
            )?
        }
    };
    let ua = task
        .and_then(|t| t.user_agent.as_deref())
        .unwrap_or(&global.user_agent);
    let mut profile = Profile::default()
        .with_proxy(proxy)
        .with_user_agent(ua)
        .map_err(|e| e.to_string())?;
    profile.retry =
        RetryPolicy::new(global.retry_base_ms, global.retry_max_ms).map_err(|e| e.to_string())?;
    let own: Vec<&HeaderSetting> = task.map(|t| t.headers.iter().collect()).unwrap_or_default();
    for h in &global.headers {
        if !own.iter().any(|o| o.name.eq_ignore_ascii_case(&h.name)) {
            profile = profile
                .with_header(&h.name, &h.value)
                .map_err(|e| e.to_string())?;
        }
    }
    for h in own {
        let value = if h.value.is_empty() {
            secrets
                .get(&secrets::task_header(id, &h.name))?
                .ok_or_else(|| format!("The saved value of {} is missing", h.name))?
        } else {
            h.value.clone()
        };
        profile = profile
            .with_header(&h.name, &value)
            .map_err(|e| e.to_string())?;
    }
    Ok(profile)
}

/// Persists [`TaskOptions`] per download in the desktop's own SQLite file.
#[derive(Clone)]
pub struct OptionsStore {
    path: std::path::PathBuf,
}
impl OptionsStore {
    pub fn open(path: std::path::PathBuf) -> Result<Self, String> {
        let db = rusqlite::Connection::open(&path).map_err(|e| format!("Options store: {e}"))?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS task_options(id INTEGER PRIMARY KEY, json TEXT NOT NULL) STRICT;",
        )
        .map_err(|e| format!("Options store: {e}"))?;
        Ok(Self { path })
    }
    fn db(&self) -> Result<rusqlite::Connection, String> {
        let db =
            rusqlite::Connection::open(&self.path).map_err(|e| format!("Options store: {e}"))?;
        db.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(|e| format!("Options store: {e}"))?;
        Ok(db)
    }
    pub fn put(&self, id: u64, o: &TaskOptions) -> Result<(), String> {
        let json = serde_json::to_string(o).map_err(|e| e.to_string())?;
        self.db()?
            .execute(
                "INSERT INTO task_options(id,json) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET json=?2",
                rusqlite::params![id as i64, json],
            )
            .map_err(|e| format!("Options store: {e}"))?;
        Ok(())
    }
    pub fn get(&self, id: u64) -> Result<Option<TaskOptions>, String> {
        use rusqlite::OptionalExtension;
        let raw: Option<String> = self
            .db()?
            .query_row(
                "SELECT json FROM task_options WHERE id=?1",
                [id as i64],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| format!("Options store: {e}"))?;
        raw.map(|j| serde_json::from_str(&j).map_err(|_| "Options store: corrupt entry".into()))
            .transpose()
    }
    /// Remove the options and their secrets.
    pub fn remove(&self, id: u64, secrets: &Secrets) -> Result<(), String> {
        if let Some(o) = self.get(id)? {
            for h in o.headers.iter().filter(|h| h.value.is_empty()) {
                secrets.delete(&secrets::task_header(id, &h.name))?;
            }
            if o.proxy_password_saved {
                secrets.delete(&secrets::task_proxy(id))?;
            }
        }
        self.db()?
            .execute("DELETE FROM task_options WHERE id=?1", [id as i64])
            .map_err(|e| format!("Options store: {e}"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn global_settings_refuse_credentials_and_bad_values() {
        let mut n = NetworkSettings::default();
        n.validate().unwrap();
        n.headers.push(HeaderSetting {
            name: "X-Team".into(),
            value: "a".into(),
        });
        n.validate().unwrap();
        n.headers.push(HeaderSetting {
            name: "Authorization".into(),
            value: "Bearer x".into(),
        });
        assert!(n.validate().unwrap_err().contains("single download"));
        n.headers.pop();
        n.proxy_mode = "manual".into();
        assert!(n.validate().is_err());
        n.proxy_url = "socks5h://127.0.0.1:1080".into();
        n.validate().unwrap();
        n.proxy_mode = "pac".into();
        assert!(n.validate().is_err());
        n.proxy_mode = "system".into();
        n.retry_base_ms = 1;
        assert!(n.validate().is_err());
        n.retry_base_ms = 100;
        n.speed_limit_kib = MAX_SPEED_KIB + 1;
        assert!(n.validate().is_err());
    }

    #[test]
    fn resolves_overrides_and_reads_secrets_from_secure_storage() {
        let secrets = Secrets::new(format!("DKM test {}", uuid::Uuid::new_v4()));
        let global = NetworkSettings {
            proxy_mode: "manual".into(),
            proxy_url: "127.0.0.1:3128".into(),
            proxy_user: "u".into(),
            proxy_password_saved: true,
            user_agent: "Global/1".into(),
            headers: vec![
                HeaderSetting {
                    name: "X-A".into(),
                    value: "global".into(),
                },
                HeaderSetting {
                    name: "X-B".into(),
                    value: "global".into(),
                },
            ],
            ..Default::default()
        };
        secrets.set(secrets::GLOBAL_PROXY, "pw").unwrap();
        let p = resolve(&global, None, 1, &secrets).unwrap();
        let ProxyMode::Manual(proxy) = &p.proxy else {
            panic!()
        };
        assert_eq!(proxy.username(), Some("u"));
        assert_eq!(p.user_agent().unwrap(), "Global/1");
        // A task overrides the proxy, the UA and one header, and adds a secret one.
        let task = TaskOptions {
            proxy_mode: Some("direct".into()),
            user_agent: Some("Task/2".into()),
            headers: vec![
                HeaderSetting {
                    name: "x-b".into(),
                    value: "task".into(),
                },
                HeaderSetting {
                    name: "Authorization".into(),
                    value: String::new(),
                },
            ],
            ..Default::default()
        };
        task.validate().unwrap();
        assert!(
            resolve(&global, Some(&task), 9, &secrets)
                .unwrap_err()
                .contains("missing")
        );
        secrets
            .set(&secrets::task_header(9, "Authorization"), "Bearer t")
            .unwrap();
        let p = resolve(&global, Some(&task), 9, &secrets).unwrap();
        assert_eq!(p.proxy, ProxyMode::Direct);
        assert_eq!(p.user_agent().unwrap(), "Task/2");
        let h: Vec<(String, String)> = p
            .headers()
            .iter()
            .map(|(n, v)| (n.to_string(), v.to_str().unwrap().to_string()))
            .collect();
        assert_eq!(
            h,
            [
                ("x-a", "global"),
                ("x-b", "task"),
                ("authorization", "Bearer t")
            ]
            .map(|(a, b)| (a.to_string(), b.to_string()))
        );
        // The options store keeps no secret and removing it clears them.
        let dir = tempfile::tempdir().unwrap();
        let store = OptionsStore::open(dir.path().join("o.sqlite")).unwrap();
        store.put(9, &task).unwrap();
        assert_eq!(store.get(9).unwrap(), Some(task));
        let raw = std::fs::read(dir.path().join("o.sqlite")).unwrap();
        assert!(!raw.windows(8).any(|w| w == b"Bearer t"));
        store.remove(9, &secrets).unwrap();
        assert_eq!(store.get(9).unwrap(), None);
        assert_eq!(
            secrets
                .get(&secrets::task_header(9, "Authorization"))
                .unwrap(),
            None
        );
        secrets.delete(secrets::GLOBAL_PROXY).unwrap();
    }

    #[test]
    fn task_options_validate() {
        let mut t = TaskOptions {
            checksum: Some("md5:00".into()),
            ..Default::default()
        };
        assert!(t.validate().is_err());
        t.checksum = Some("md5:900150983cd24fb0d6963f7d28e17f72".into());
        t.validate().unwrap();
        t.headers.push(HeaderSetting {
            name: "Host".into(),
            value: "x".into(),
        });
        assert!(t.validate().is_err());
    }
}
