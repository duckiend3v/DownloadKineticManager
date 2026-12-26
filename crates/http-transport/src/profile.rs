//! Per-task network profile: proxy, User-Agent and controlled extra headers.
//!
//! Secrets (proxy passwords, `Authorization` and `Cookie` values) are held
//! only in memory here. Their `Debug` output is redacted, header values are
//! marked sensitive, and sensitive headers are sent only to the origin the
//! download started at.
use reqwest::header::{HeaderName, HeaderValue};
use std::fmt;
use url::Url;

pub const MAX_HEADERS: usize = 32;
const MAX_VALUE: usize = 8192;
const MAX_CREDENTIAL: usize = 256;

/// A rejected profile setting, with a stable reason for the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProfileError(pub &'static str);
impl fmt::Display for ProfileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for ProfileError {}

/// How a task reaches the network.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ProxyMode {
    /// The platform and environment proxy settings, as before Phase 14.
    #[default]
    System,
    /// Connect directly, ignoring system and environment proxies.
    Direct,
    Manual(Proxy),
}

/// A manually configured proxy. Credentials are kept out of the URL.
#[derive(Clone, PartialEq, Eq)]
pub struct Proxy {
    url: Url,
    auth: Option<(String, String)>,
}
impl fmt::Debug for Proxy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Proxy")
            .field("url", &self.display())
            .field("auth", &self.auth.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}
impl Proxy {
    /// `http`, `https`, `socks5` (DNS resolved locally) or `socks5h` (DNS
    /// through the proxy). A bare `host:port` means `http`.
    pub fn new(
        url: &str,
        user: Option<&str>,
        password: Option<&str>,
    ) -> Result<Self, ProfileError> {
        let url = url.trim();
        let url = if url.contains("://") {
            url.to_string()
        } else {
            format!("http://{url}")
        };
        let parsed = Url::parse(&url).map_err(|_| ProfileError("invalid proxy URL"))?;
        if !matches!(parsed.scheme(), "http" | "https" | "socks5" | "socks5h") {
            return Err(ProfileError("unsupported proxy scheme"));
        }
        if parsed.host_str().is_none_or(str::is_empty) {
            return Err(ProfileError("proxy host missing"));
        }
        if !parsed.username().is_empty() || parsed.password().is_some() {
            return Err(ProfileError(
                "put proxy credentials in the user and password fields",
            ));
        }
        if !matches!(parsed.path(), "" | "/")
            || parsed.query().is_some()
            || parsed.fragment().is_some()
        {
            return Err(ProfileError("proxy URL must not have a path or query"));
        }
        let credential = |v: &str| {
            !v.is_empty() && v.len() <= MAX_CREDENTIAL && !v.chars().any(char::is_control)
        };
        let auth = match (user.filter(|u| !u.is_empty()), password) {
            (None, _) => None,
            (Some(u), p) => {
                let p = p.unwrap_or("");
                if !credential(u) || (!p.is_empty() && !credential(p)) {
                    return Err(ProfileError("invalid proxy credentials"));
                }
                Some((u.to_string(), p.to_string()))
            }
        };
        Ok(Self { url: parsed, auth })
    }
    pub fn url(&self) -> &Url {
        &self.url
    }
    pub(crate) fn credentials(&self) -> Option<(&str, &str)> {
        self.auth.as_ref().map(|(u, p)| (u.as_str(), p.as_str()))
    }
    pub fn username(&self) -> Option<&str> {
        self.auth.as_ref().map(|(u, _)| u.as_str())
    }
    /// `scheme://host:port`, safe to show and log.
    pub fn display(&self) -> String {
        let port = self
            .url
            .port_or_known_default()
            .map(|p| format!(":{p}"))
            .unwrap_or_default();
        format!(
            "{}://{}{port}",
            self.url.scheme(),
            self.url.host_str().unwrap_or("")
        )
    }
    pub(crate) fn reqwest(&self) -> Result<reqwest::Proxy, ProfileError> {
        let mut url = self.url.clone();
        // reqwest reads SOCKS5 credentials from the URL and HTTP proxy
        // credentials from basic_auth; set both ways.
        if let Some((u, p)) = &self.auth
            && url.scheme().starts_with("socks")
        {
            url.set_username(u)
                .map_err(|_| ProfileError("invalid proxy credentials"))?;
            url.set_password(Some(p))
                .map_err(|_| ProfileError("invalid proxy credentials"))?;
        }
        let mut proxy =
            reqwest::Proxy::all(url.as_str()).map_err(|_| ProfileError("invalid proxy URL"))?;
        if let Some((u, p)) = &self.auth
            && !url.scheme().starts_with("socks")
        {
            proxy = proxy.basic_auth(u, p);
        }
        Ok(proxy)
    }
}

/// Backoff between attempts of one request. The jittered delay doubles from
/// `base` up to `max`; a server's Retry-After still takes precedence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetryPolicy {
    base: std::time::Duration,
    max: std::time::Duration,
}
impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            base: std::time::Duration::from_millis(100),
            max: std::time::Duration::from_millis(3200),
        }
    }
}
impl RetryPolicy {
    pub fn new(base_ms: u64, max_ms: u64) -> Result<Self, ProfileError> {
        if !(50..=60_000).contains(&base_ms) || !(base_ms..=300_000).contains(&max_ms) {
            return Err(ProfileError(
                "retry delays must be 50 ms to 60 s, max up to 300 s",
            ));
        }
        Ok(Self {
            base: std::time::Duration::from_millis(base_ms),
            max: std::time::Duration::from_millis(max_ms),
        })
    }
    /// Delay before retry `attempt` (0-based), jittered to half..full.
    pub fn delay(&self, attempt: u32) -> std::time::Duration {
        let full = self
            .base
            .saturating_mul(1u32 << attempt.min(16))
            .min(self.max)
            .as_millis() as u64;
        std::time::Duration::from_millis(rand::random_range(full / 2..=full))
    }
}

/// Network settings for one task. Equality decides client reuse.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Profile {
    pub proxy: ProxyMode,
    pub retry: RetryPolicy,
    user_agent: Option<HeaderValue>,
    headers: Vec<(HeaderName, HeaderValue)>,
}

/// Names sent only to the origin the download started at, and never logged.
pub fn is_sensitive(name: &HeaderName) -> bool {
    matches!(name.as_str(), "authorization" | "cookie")
}

/// Validate one custom header. Headers that would break HTTP framing, range
/// handling, proxy authentication or connection management are refused.
pub fn check_header(name: &str, value: &str) -> Result<(HeaderName, HeaderValue), ProfileError> {
    let name = HeaderName::from_bytes(name.trim().as_bytes())
        .map_err(|_| ProfileError("invalid header name"))?;
    let refused = matches!(
        name.as_str(),
        "host"
            | "content-length"
            | "transfer-encoding"
            | "connection"
            | "keep-alive"
            | "upgrade"
            | "te"
            | "trailer"
            | "expect"
            | "range"
            | "if-range"
            | "accept-encoding"
            | "user-agent"
    ) || name.as_str().starts_with("proxy-")
        || name.as_str().starts_with("sec-");
    if refused {
        return Err(ProfileError("this header is managed by DKM"));
    }
    if value.len() > MAX_VALUE || value.chars().any(|c| c.is_control() && c != '\t') {
        return Err(ProfileError("invalid header value"));
    }
    let mut value =
        HeaderValue::from_str(value.trim()).map_err(|_| ProfileError("invalid header value"))?;
    if is_sensitive(&name) {
        value.set_sensitive(true);
    }
    Ok((name, value))
}

impl Profile {
    pub fn with_proxy(mut self, proxy: ProxyMode) -> Self {
        self.proxy = proxy;
        self
    }
    pub fn with_user_agent(mut self, ua: &str) -> Result<Self, ProfileError> {
        let ua = ua.trim();
        self.user_agent = if ua.is_empty() {
            None
        } else if ua.len() > 512 || ua.chars().any(char::is_control) {
            return Err(ProfileError("invalid User-Agent"));
        } else {
            Some(HeaderValue::from_str(ua).map_err(|_| ProfileError("invalid User-Agent"))?)
        };
        Ok(self)
    }
    pub fn with_header(mut self, name: &str, value: &str) -> Result<Self, ProfileError> {
        let (name, value) = check_header(name, value)?;
        if self.headers.iter().any(|(n, _)| *n == name) {
            return Err(ProfileError("duplicate header"));
        }
        if self.headers.len() >= MAX_HEADERS {
            return Err(ProfileError("too many headers"));
        }
        self.headers.push((name, value));
        Ok(self)
    }
    pub fn user_agent(&self) -> Option<&HeaderValue> {
        self.user_agent.as_ref()
    }
    pub fn headers(&self) -> &[(HeaderName, HeaderValue)] {
        &self.headers
    }
    /// The same proxy and User-Agent share a client; headers are per request.
    pub(crate) fn client_key(&self) -> (ProxyMode, Option<HeaderValue>) {
        (self.proxy.clone(), self.user_agent.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn proxies_are_validated_and_never_show_secrets() {
        let p = Proxy::new("127.0.0.1:8080", Some("u"), Some("s3cret")).unwrap();
        assert_eq!(p.display(), "http://127.0.0.1:8080");
        assert!(!format!("{p:?}").contains("s3cret"));
        assert_eq!(
            Proxy::new("socks5h://proxy.example:1080", None, None)
                .unwrap()
                .display(),
            "socks5h://proxy.example:1080"
        );
        assert_eq!(
            Proxy::new("https://p.example", None, None)
                .unwrap()
                .display(),
            "https://p.example:443"
        );
        for bad in [
            "ftp://p:21",
            "http://u:p@p:80",
            "http://p:80/path",
            "http://p:80/?q",
            "http://",
            "socks4://p:1080",
        ] {
            assert!(Proxy::new(bad, None, None).is_err(), "{bad}");
        }
        assert!(Proxy::new("p:1", Some("a\nb"), None).is_err());
        assert!(Proxy::new("p:1", Some(&"u".repeat(300)), None).is_err());
    }
    #[test]
    fn retry_delays_grow_and_are_capped() {
        let r = RetryPolicy::new(200, 1000).unwrap();
        for _ in 0..50 {
            let d = r.delay(0).as_millis();
            assert!((100..=200).contains(&d), "{d}");
            let d = r.delay(10).as_millis();
            assert!((500..=1000).contains(&d), "{d}");
        }
        assert!(RetryPolicy::new(10, 100).is_err());
        assert!(RetryPolicy::new(500, 100).is_err());
        assert!(RetryPolicy::new(100, 400_000).is_err());
        let d = RetryPolicy::default().delay(5).as_millis();
        assert!((1600..=3200).contains(&d));
    }
    #[test]
    fn headers_are_controlled() {
        let p = Profile::default()
            .with_user_agent("DKM-Test/1")
            .unwrap()
            .with_header("X-Token", "abc")
            .unwrap()
            .with_header("Authorization", "Bearer s3cret")
            .unwrap();
        assert!(p.headers()[1].1.is_sensitive());
        assert!(!format!("{p:?}").contains("s3cret"));
        for bad in [
            "Host",
            "content-length",
            "Range",
            "Proxy-Authorization",
            "Connection",
            "Accept-Encoding",
            "User-Agent",
            "Sec-Fetch-Mode",
            "bad name",
            "",
        ] {
            assert!(check_header(bad, "x").is_err(), "{bad}");
        }
        assert!(check_header("X-A", "a\r\nInjected: 1").is_err());
        assert!(check_header("X-A", &"v".repeat(9000)).is_err());
        assert!(p.clone().with_header("x-token", "dup").is_err());
        assert!(Profile::default().with_user_agent("a\nb").is_err());
        let mut many = Profile::default();
        for i in 0..MAX_HEADERS {
            many = many.with_header(&format!("X-{i}"), "v").unwrap();
        }
        assert!(many.with_header("X-last", "v").is_err());
    }
}
