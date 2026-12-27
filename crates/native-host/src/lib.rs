use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    io::{self, Read, Write},
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;
mod inherit;
pub use inherit::disinherit_stdio;
pub const LIMIT: usize = 65536;
pub type Result<T> = std::result::Result<T, &'static str>;
pub fn read_frame(mut input: impl Read) -> Result<Option<Vec<u8>>> {
    let mut head = [0; 4];
    if input.read(&mut head[..1]).map_err(|_| "read")? == 0 {
        return Ok(None);
    }
    input.read_exact(&mut head[1..]).map_err(|_| "truncated")?;
    let n = u32::from_le_bytes(head) as usize;
    if !(1..=LIMIT).contains(&n) {
        return Err("frameSize");
    }
    let mut data = vec![0; n];
    input.read_exact(&mut data).map_err(|_| "truncated")?;
    Ok(Some(data))
}
pub fn write_frame(mut out: impl Write, value: &Value) -> io::Result<()> {
    let data = serde_json::to_vec(value)?;
    if data.len() > LIMIT {
        return Err(io::ErrorKind::InvalidData.into());
    }
    out.write_all(&(data.len() as u32).to_le_bytes())?;
    out.write_all(&data)?;
    out.flush()
}
fn present<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}
#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Request {
    pub v: u16,
    pub id: String,
    pub op: Op,
    #[serde(default, deserialize_with = "present")]
    pub url: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub expected_bytes: Option<u64>,
    #[serde(default, deserialize_with = "present")]
    pub etag: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub reservation: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub urls: Option<Vec<String>>,
    #[serde(default, deserialize_with = "present")]
    pub selection: Option<MediaSelection>,
    #[serde(default, deserialize_with = "present")]
    pub title: Option<String>,
    /// Whole files a page player fetched by script, for `inspectMedia` and
    /// `addMedia` instead of `url`.
    #[serde(default, deserialize_with = "present")]
    pub tracks: Option<Vec<TrackSpec>>,
    /// The browser's cookies for `url` (ADR-027). Never logged or stored
    /// outside Windows Credential Manager.
    #[serde(default, deserialize_with = "present")]
    pub cookie: Option<String>,
    /// The page that started the download, without query or fragment.
    #[serde(default, deserialize_with = "present")]
    pub referer: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub user_agent: Option<String>,
}
impl Request {
    /// Browser credentials sent with `prepare` or `addDownload`.
    pub fn auth(&self) -> Auth {
        Auth {
            cookie: self.cookie.clone(),
            referer: self.referer.clone(),
            user_agent: self.user_agent.clone(),
        }
    }
}
/// Browser identity for one download. Debug output hides every value.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Auth {
    pub cookie: Option<String>,
    pub referer: Option<String>,
    pub user_agent: Option<String>,
}
impl std::fmt::Debug for Auth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Auth")
            .field("cookie", &self.cookie.is_some())
            .field("referer", &self.referer.is_some())
            .field("user_agent", &self.user_agent.is_some())
            .finish()
    }
}
pub const MAX_COOKIE: usize = 8192;
fn valid_cookie(c: &str) -> bool {
    !c.is_empty() && c.len() <= MAX_COOKIE && !c.chars().any(|ch| ch.is_control())
}
/// One script-fetched file with the site cookie and referrer the browser
/// used for it. The cookie must never be logged.
#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TrackSpec {
    pub url: String,
    #[serde(default, deserialize_with = "present")]
    pub cookie: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub referer: Option<String>,
}
pub const MAX_TRACKS: usize = 8;
impl std::fmt::Debug for TrackSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TrackSpec").finish_non_exhaustive()
    }
}
/// Stream choice for `addMedia`, using IDs from `inspectMedia`.
#[derive(Deserialize, Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct MediaSelection {
    #[serde(default, deserialize_with = "present")]
    pub video: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub audio: Option<String>,
    #[serde(default)]
    pub audio_only: bool,
}
#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Op {
    Handshake,
    Ping,
    Prepare,
    Commit,
    Release,
    AddDownload,
    AddBatchDownloads,
    CaptureMedia,
    GetDownloadStatus,
    InspectMedia,
    AddMedia,
}
/// A download URL. Signed links carry their token in the query, which is
/// allowed since ADR-027; fragments, credentials and non-HTTP schemes are
/// refused.
pub fn valid_url(s: &str) -> bool {
    valid_media_url(s)
}
/// A URL without query or fragment, used for the referrer.
pub fn valid_plain_url(s: &str) -> bool {
    if s.len() > 4096
        || s.contains(['\\', '?', '#'])
        || s.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return false;
    }
    url::Url::parse(s).is_ok_and(|u| {
        matches!(u.scheme(), "http" | "https")
            && u.has_host()
            && u.username().is_empty()
            && u.password().is_none()
            && u.as_str() == s
    })
}
/// Media URLs may carry a query, which streaming CDNs use for access
/// tokens. Desktop logs and UI show them redacted. Fragments, credentials
/// and non-HTTP schemes are still refused.
pub fn valid_media_url(s: &str) -> bool {
    if s.len() > 8192
        || s.contains(['\\', '#'])
        || s.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return false;
    }
    url::Url::parse(s).is_ok_and(|u| {
        matches!(u.scheme(), "http" | "https")
            && u.has_host()
            && u.username().is_empty()
            && u.password().is_none()
            && u.as_str() == s
    })
}
fn valid_choice(s: &str) -> bool {
    (1..=8).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}
pub fn valid_id(s: &str) -> bool {
    Uuid::parse_str(s).is_ok_and(|u| !u.is_nil() && u.to_string() == s)
}
pub fn decode(data: &[u8]) -> Result<Request> {
    use Op::*;
    if data.len() > LIMIT {
        return Err("frameSize");
    }
    let r: Request = serde_json::from_slice(data).map_err(|_| "schema")?;
    if r.v != 1 {
        return Err("version");
    }
    if !valid_id(&r.id) {
        return Err("id");
    }
    let single = matches!(
        r.op,
        Prepare | AddDownload | CaptureMedia | InspectMedia | AddMedia
    );
    let tracked = r.tracks.is_some();
    if tracked && !matches!(r.op, InspectMedia | AddMedia) {
        return Err("schema");
    }
    if single != (r.url.is_some() || tracked)
        || (r.url.is_some() && tracked)
        || (r.op == AddMedia) != r.selection.is_some()
        || (r.title.is_some() && r.op != AddMedia)
        || matches!(r.op, Commit | Release) != r.reservation.is_some()
        || (r.op == AddBatchDownloads) != r.urls.is_some()
    {
        return Err("schema");
    }
    let media = matches!(r.op, CaptureMedia | InspectMedia | AddMedia);
    if r.url.as_deref().is_some_and(|s| {
        if media {
            !valid_media_url(s)
        } else {
            !valid_url(s)
        }
    }) {
        return Err("url");
    }
    if let Some(sel) = &r.selection
        && (sel.video.iter().chain(&sel.audio).any(|c| !valid_choice(c))
            || (sel.video.is_none() && sel.audio.is_none())
            || (sel.audio_only && (sel.video.is_none() || sel.audio.is_some())))
    {
        return Err("selection");
    }
    if let Some(tracks) = &r.tracks
        && (!(1..=MAX_TRACKS).contains(&tracks.len())
            || tracks.iter().enumerate().any(|(i, t)| {
                !valid_media_url(&t.url)
                    || tracks[..i].iter().any(|o| o.url == t.url)
                    || t.cookie.as_deref().is_some_and(|c| {
                        c.is_empty() || c.len() > 8192 || c.chars().any(|ch| ch.is_control())
                    })
                    || t.referer.as_deref().is_some_and(|v| !valid_plain_url(v))
            }))
    {
        return Err("tracks");
    }
    if r.title
        .as_deref()
        .is_some_and(|t| t.chars().count() > 200 || t.chars().any(char::is_control))
    {
        return Err("title");
    }
    if let Some(urls) = &r.urls
        && (!(1..=24).contains(&urls.len())
            || urls
                .iter()
                .enumerate()
                .any(|(i, u)| !valid_url(u) || urls[..i].contains(u)))
    {
        return Err("batch");
    }
    if r.reservation.as_deref().is_some_and(|s| !valid_id(s)) {
        return Err("token");
    }
    let identified = r.cookie.is_some() || r.referer.is_some() || r.user_agent.is_some();
    if identified && !matches!(r.op, Prepare | AddDownload) {
        return Err("schema");
    }
    if r.cookie.as_deref().is_some_and(|c| !valid_cookie(c))
        || r.referer.as_deref().is_some_and(|v| !valid_plain_url(v))
        || r.user_agent
            .as_deref()
            .is_some_and(|u| u.is_empty() || u.len() > 512 || u.chars().any(char::is_control))
    {
        return Err("auth");
    }
    match (&r.etag, r.expected_bytes) {
        (None, None) => {}
        (None, Some(1..=9007199254740991)) if r.op == Prepare => {}
        (Some(t), Some(1..=9007199254740991))
            if r.op == Prepare
                && (3..=162).contains(&t.len())
                && t.starts_with('"')
                && t.ends_with('"')
                && t.as_bytes()[1..t.len() - 1]
                    .iter()
                    .all(|c| c.is_ascii_graphic() && *c != 34) => {}
        _ => return Err("validator"),
    }
    Ok(r)
}
pub fn error(id: &str, code: &str) -> Value {
    json!({"v":1,"id":id,"status":"error","code":code})
}
pub fn root() -> Result<PathBuf> {
    let base = match std::env::var_os("DKM_DATA_DIR").filter(|v| !v.is_empty()) {
        Some(p) => PathBuf::from(p),
        None => dirs::data_local_dir().ok_or("profile")?.join("DKM"),
    };
    if !base.is_absolute() {
        return Err("profile");
    }
    let p = base.join("Native");
    if !p.join("host.json").is_file() || p.is_symlink() {
        return Err("unregistered");
    }
    Ok(p)
}
/// `chrome-extension://<32 letters a-p>/`, the only origin shape a host
/// manifest may allow.
pub fn authorized_shape(origin: &str) -> bool {
    origin
        .strip_prefix("chrome-extension://")
        .and_then(|v| v.strip_suffix('/'))
        .is_some_and(|id| id.len() == 32 && id.bytes().all(|b| (b'a'..=b'p').contains(&b)))
}
pub fn authorized(origin: &str) -> bool {
    if !authorized_shape(origin) {
        return false;
    }
    let Ok(root) = root() else { return false };
    let Ok(data) = std::fs::read(root.join("host.json")) else {
        return false;
    };
    serde_json::from_slice::<Value>(&data).is_ok_and(|v| {
        v["allowed_origins"]
            .as_array()
            .is_some_and(|a| a.iter().any(|s| s == origin))
    })
}
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}
pub struct Mailbox(Connection);
pub struct Delivery {
    pub key: String,
    pub origin: String,
    pub body: Vec<u8>,
    pub deadline: i64,
}
impl Delivery {
    pub fn remaining(&self) -> Duration {
        Duration::from_millis(self.deadline.saturating_sub(now()).max(0) as u64)
    }
    pub fn expired(&self) -> bool {
        now() >= self.deadline
    }
}
impl Mailbox {
    pub fn open() -> Result<Self> {
        let db = Connection::open(root()?.join("ipc.sqlite")).map_err(|_| "ipc")?;
        Self::initialize(db)
    }
    fn initialize(db: Connection) -> Result<Self> {
        db.busy_timeout(Duration::from_millis(250))
            .map_err(|_| "busy")?;
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA secure_delete=ON;
 CREATE TABLE IF NOT EXISTS mail(k TEXT PRIMARY KEY, origin TEXT,body BLOB,deadline INTEGER,response TEXT) STRICT;").map_err(|_|"ipc")?;
        Ok(Self(db))
    }
    pub fn post(&self, origin: &str, body: &[u8], ms: i64) -> Result<String> {
        if body.is_empty() || body.len() > LIMIT || !(1..=6500).contains(&ms) {
            return Err("limits");
        }
        let k = Uuid::new_v4().to_string();
        self.0
            .execute("DELETE FROM mail WHERE deadline<=?", [now()])
            .map_err(|_| "busy")?;
        self.scrub();
        if self
            .0
            .execute(
                "INSERT INTO mail SELECT ?,?,?,?,NULL WHERE (SELECT count(*) FROM mail)<32",
                params![k, origin, body, now() + ms],
            )
            .map_err(|_| "busy")?
            != 1
        {
            return Err("busy");
        }
        Ok(k)
    }
    pub fn next_request(&self) -> Result<Option<Delivery>> {
        self.0.query_row("SELECT k,origin,body,deadline FROM mail WHERE response IS NULL AND deadline>? ORDER BY rowid LIMIT 1",[now()],|r|Ok(Delivery{key:r.get(0)?,origin:r.get(1)?,body:r.get(2)?,deadline:r.get(3)?})).optional().map_err(|_|"busy")
    }
    pub fn respond(&self, key: &str, v: Value) -> Result<()> {
        self.0
            .execute(
                "UPDATE mail SET body=NULL,response=? WHERE k=?",
                params![v.to_string(), key],
            )
            .map_err(|_| "busy")?;
        self.scrub();
        Ok(())
    }
    /// Request bodies can hold browser cookies (ADR-027). `secure_delete`
    /// zeroes them in the database, but the WAL keeps the old pages until
    /// a checkpoint, so copy back and truncate it now. Best effort: when a
    /// reader blocks it, the next response or post tries again.
    fn scrub(&self) {
        let _ = self
            .0
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
    }
    pub fn take(&self, k: &str) -> Result<Option<Value>> {
        let data: Option<String> = self
            .0
            .query_row(
                "DELETE FROM mail WHERE k=? AND response IS NOT NULL RETURNING response",
                [k],
                |r| r.get(0),
            )
            .optional()
            .map_err(|_| "busy")?;
        data.map(|s| serde_json::from_str(&s).map_err(|_| "response"))
            .transpose()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn answered_bodies_leave_no_copy_in_the_database_or_wal() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ipc.sqlite");
        let host = Mailbox::initialize(Connection::open(&path).unwrap()).unwrap();
        let desktop = Mailbox::initialize(Connection::open(&path).unwrap()).unwrap();
        let secret = b"{\"cookie\":\"SID=very-secret-cookie\"}";
        let key = host.post("origin", secret, 6500).unwrap();
        let item = desktop.next_request().unwrap().unwrap();
        desktop.respond(&item.key, json!("ok")).unwrap();
        assert_eq!(host.take(&key).unwrap(), Some(json!("ok")));
        for name in ["ipc.sqlite", "ipc.sqlite-wal"] {
            let data = std::fs::read(dir.path().join(name)).unwrap_or_default();
            let found = data.windows(18).any(|w| w == b"very-secret-cookie");
            assert!(!found, "{name} still holds the request body");
        }
    }
    #[test]
    fn mailbox_backpressure_isolation_expiration_and_single_consumption() {
        let mail = Mailbox::initialize(Connection::open_in_memory().unwrap()).unwrap();
        let keys: Vec<_> = (0..32)
            .map(|_| mail.post("origin", b"{}", 6500).unwrap())
            .collect();
        assert_eq!(mail.post("overflow", b"{}", 6500), Err("busy"));
        let item = mail.next_request().unwrap().unwrap();
        assert_eq!(item.key, keys[0]);
        mail.respond(&item.key, json!("ok")).unwrap();
        assert!(mail.take(&keys[1]).unwrap().is_none());
        assert_eq!(mail.take(&keys[0]).unwrap(), Some(json!("ok")));
        assert!(mail.take(&keys[0]).unwrap().is_none());
        mail.0.execute("UPDATE mail SET deadline=0", []).unwrap();
        assert!(mail.next_request().unwrap().is_none());
        mail.post("new", b"{}", 1000).unwrap();
        assert_eq!(mail.next_request().unwrap().unwrap().origin, "new");
    }
}

#[cfg(test)]
mod properties {
    use super::*;
    use proptest::prelude::*;
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(3000))]
        /// Arbitrary bytes on the browser pipe never panic the host and
        /// never yield a frame longer than the protocol limit.
        #[test]
        fn arbitrary_input_is_framed_or_refused(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
            let mut input = &bytes[..];
            for _ in 0..8 {
                match read_frame(&mut input) {
                    Ok(Some(frame)) => {
                        prop_assert!(!frame.is_empty() && frame.len() <= LIMIT);
                        let _ = decode(&frame);
                    }
                    Ok(None) | Err(_) => break,
                }
            }
        }
        /// Any JSON object is decoded or refused without panicking, and an
        /// accepted request always carries a valid id.
        #[test]
        fn arbitrary_requests_are_validated(
            op in prop::sample::select(vec!["handshake", "ping", "prepare", "commit", "addDownload",
                "addBatchDownloads", "captureMedia", "getDownloadStatus", "inspectMedia", "addMedia", "x"]),
            id in "[0-9a-f-]{0,40}",
            url in "(https?|file|javascript)://[a-z.]{0,12}(:[0-9]{0,6})?/[ -~]{0,30}",
            extra in prop::option::of("[a-z]{1,8}"),
        ) {
            let mut v = serde_json::json!({"v": 1, "id": id, "op": op, "url": url});
            if let Some(k) = extra {
                v[k] = serde_json::json!(true);
            }
            let data = serde_json::to_vec(&v).unwrap();
            if decode(&data).is_ok() {
                prop_assert!(valid_id(&id));
            }
        }
    }
}
