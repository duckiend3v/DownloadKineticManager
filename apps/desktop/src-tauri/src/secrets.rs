//! Secrets (proxy passwords, sensitive per-download headers) live in Windows
//! Credential Manager through `keyring`; settings files only record that a
//! secret exists. Calls block, so async callers use [`Secrets::run`].
use keyring::Entry;

/// Windows limits a generic credential blob to 2560 bytes (UTF-16 here).
const MAX_SECRET: usize = 1024;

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
        self.entry(account)?
            .set_password(value)
            .map_err(|_| "Could not save to Windows Credential Manager".into())
    }
    pub fn get(&self, account: &str) -> Result<Option<String>, String> {
        match self.entry(account)?.get_password() {
            Ok(v) => Ok(Some(v)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err("Could not read from Windows Credential Manager".into()),
        }
    }
    pub fn delete(&self, account: &str) -> Result<(), String> {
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
        assert!(s.set("bad\naccount", "v").is_err());
    }
}
