//! Secrets (proxy passwords, sensitive per-download headers) live in Windows
//! Credential Manager through `keyring`; settings files only record that a
//! secret exists. Calls block, so async callers use [`Secrets::run`].
use keyring::Entry;

/// Windows limits a generic credential blob to 2560 bytes (UTF-16 here), so
/// longer values (large Cookie headers) are split over numbered entries.
const PART: usize = 1024;
const MAX_PARTS: usize = 8;
/// The longest secret: a full 8 KiB header value.
const MAX_SECRET: usize = PART * MAX_PARTS;

/// Concurrent Credential Manager calls from one process were measured to
/// lose writes (a value read back as missing right after it was saved, 5 of
/// 30 runs with two threads, 0 of 30 serialized). Every operation holds this.
static STORE: std::sync::Mutex<()> = std::sync::Mutex::new(());
fn serialized() -> std::sync::MutexGuard<'static, ()> {
    STORE.lock().unwrap_or_else(|e| e.into_inner())
}

fn part_name(account: &str, i: usize) -> String {
    if i == 0 {
        account.to_owned()
    } else {
        format!("{account}#{i}")
    }
}

#[derive(Clone, Debug)]
pub struct Secrets {
    service: String,
}

impl Secrets {
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }
    /// The production store, one service name for every DKM secret.
    pub fn app() -> Self {
        Self::new("DKM - Download Kinetic Manager")
    }
    fn entry(&self, account: &str) -> Result<Entry, String> {
        if account.is_empty() || account.len() > 200 || account.chars().any(char::is_control) {
            return Err("Invalid credential name".into());
        }
        Entry::new(&self.service, account).map_err(|_| "Secure storage is unavailable".into())
    }
    pub fn set(&self, account: &str, value: &str) -> Result<(), String> {
        if value.is_empty() || value.chars().count() > MAX_SECRET {
            return Err(format!("Secrets must be 1 to {MAX_SECRET} characters"));
        }
        let _guard = serialized();
        let chars: Vec<char> = value.chars().collect();
        let parts: Vec<String> = chars.chunks(PART).map(|c| c.iter().collect()).collect();
        for (i, part) in parts.iter().enumerate() {
            self.entry(&part_name(account, i))?
                .set_password(part)
                .map_err(|_| "Could not save to Windows Credential Manager".to_owned())?;
        }
        // Drop the tail of a longer value saved earlier.
        (parts.len()..MAX_PARTS).try_for_each(|i| self.delete_one(&part_name(account, i)))
    }
    /// Delete every credential saved under this service, found through
    /// `cmdkey /list` (keyring names them `<account>.<service>`).
    pub fn delete_all(&self) -> Result<usize, String> {
        let _guard = serialized();
        let out = std::process::Command::new("cmdkey")
            .arg("/list")
            .output()
            .map_err(|_| "Could not list Windows Credential Manager".to_owned())?;
        let suffix = format!(".{}", self.service);
        let mut removed = 0;
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            let Some((_, target)) = line.split_once("target=") else {
                continue;
            };
            if let Some(account) = target.trim().strip_suffix(&suffix) {
                self.delete_one(account)?;
                removed += 1;
            }
        }
        Ok(removed)
    }
    fn get_one(&self, account: &str) -> Result<Option<String>, String> {
        match self.entry(account)?.get_password() {
            Ok(v) => Ok(Some(v)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err("Could not read from Windows Credential Manager".into()),
        }
    }
    pub fn get(&self, account: &str) -> Result<Option<String>, String> {
        let _guard = serialized();
        let Some(mut value) = self.get_one(account)? else {
            return Ok(None);
        };
        for i in 1..MAX_PARTS {
            match self.get_one(&part_name(account, i))? {
                Some(part) => value.push_str(&part),
                None => break,
            }
        }
        Ok(Some(value))
    }
    pub fn delete(&self, account: &str) -> Result<(), String> {
        let _guard = serialized();
        (0..MAX_PARTS).try_for_each(|i| self.delete_one(&part_name(account, i)))
    }
    fn delete_one(&self, account: &str) -> Result<(), String> {
        match self.entry(account)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err("Could not delete from Windows Credential Manager".into()),
        }
    }
    /// Run a blocking secret operation off the async runtime.
    pub async fn run<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Secrets) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        let me = self.clone();
        tokio::task::spawn_blocking(move || f(&me))
            .await
            .map_err(|_| "Secure storage task failed".to_owned())?
    }
}

pub const GLOBAL_PROXY: &str = "proxy:global";
pub fn task_proxy(id: u64) -> String {
    format!("task:{id}:proxy")
}
pub fn task_header(id: u64, name: &str) -> String {
    format!("task:{id}:header:{}", name.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn delete_all_removes_every_part_and_only_this_service() {
        let s = Secrets::new(format!("DKM test {}", uuid::Uuid::new_v4()));
        let other = Secrets::new(format!("DKM test {}", uuid::Uuid::new_v4()));
        let long: String = "x".repeat(PART * 2 + 5);
        s.set(&task_header(3, "Cookie"), &long).unwrap();
        s.set(GLOBAL_PROXY, "p").unwrap();
        other.set(GLOBAL_PROXY, "keep").unwrap();
        assert_eq!(s.delete_all().unwrap(), 4);
        assert_eq!(s.get(&task_header(3, "Cookie")).unwrap(), None);
        assert_eq!(s.get(GLOBAL_PROXY).unwrap(), None);
        assert_eq!(other.get(GLOBAL_PROXY).unwrap().as_deref(), Some("keep"));
        assert_eq!(other.delete_all().unwrap(), 1);
    }
    /// Uses the real Windows Credential Manager under a test-only service.
    #[test]
    fn round_trips_through_the_os_store_and_cleans_up() {
        let s = Secrets::new(format!("DKM test {}", uuid::Uuid::new_v4()));
        let account = task_header(7, "Authorization");
        assert_eq!(s.get(&account).unwrap(), None);
        s.set(&account, "Bearer s3cret").unwrap();
        assert_eq!(s.get(&account).unwrap().as_deref(), Some("Bearer s3cret"));
        s.set(&account, "Bearer other").unwrap();
        assert_eq!(s.get(&account).unwrap().as_deref(), Some("Bearer other"));
        s.delete(&account).unwrap();
        s.delete(&account).unwrap();
        assert_eq!(s.get(&account).unwrap(), None);
        assert!(s.set(&account, "").is_err());
        assert!(s.set(&account, &"x".repeat(MAX_SECRET + 1)).is_err());
        // A long Cookie header spans several entries; a shorter value saved
        // over it must not keep the old tail.
        let long: String = (0..3000)
            .map(|i| char::from(b'a' + (i % 26) as u8))
            .collect();
        s.set(&account, &long).unwrap();
        assert_eq!(s.get(&account).unwrap().as_deref(), Some(long.as_str()));
        s.set(&account, "short").unwrap();
        assert_eq!(s.get(&account).unwrap().as_deref(), Some("short"));
        s.set(&account, &long).unwrap();
        s.delete(&account).unwrap();
        assert_eq!(s.get(&account).unwrap(), None);
        assert_eq!(s.get_one(&part_name(&account, 2)).unwrap(), None);
        assert!(s.set("bad\naccount", "v").is_err());
    }
}
