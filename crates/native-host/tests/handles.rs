//! A desktop launched by the host must not keep the browser's pipes open.
use serde_json::json;
use std::{
    io::{Read, Write},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const ALLOWED: &str = "chrome-extension://abcdefghijklmnopabcdefghijklmnop/";
const FAKE: &str = "DKM_TEST_FAKE_DESKTOP";
const DESKTOP_LIFETIME: Duration = Duration::from_secs(15);

#[test]
fn launched_desktop_does_not_hold_browser_pipes() {
    if std::env::var_os(FAKE).is_some() {
        // Running as the fake dkm.exe: outlive the host.
        std::thread::sleep(DESKTOP_LIFETIME);
        return;
    }
    let dir = std::env::temp_dir().join(format!("dkm-handles-{}", uuid::Uuid::new_v4()));
    let (bin, native) = (dir.join("bin"), dir.join("data/Native"));
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(&native).unwrap();
    std::fs::write(
        native.join("host.json"),
        json!({"allowed_origins":[ALLOWED]}).to_string(),
    )
    .unwrap();
    let host = bin.join("dkm-native.exe");
    std::fs::copy(env!("CARGO_BIN_EXE_dkm-native"), &host).unwrap();
    std::fs::copy(std::env::current_exe().unwrap(), bin.join("dkm.exe")).unwrap();

    let mut child = Command::new(&host)
        .arg(ALLOWED)
        .env("DKM_DATA_DIR", dir.join("data"))
        .env(FAKE, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut frame = vec![];
    dkm_native::write_frame(
        &mut frame,
        &json!({"v":1,"id":uuid::Uuid::new_v4().to_string(),"op":"ping"}),
    )
    .unwrap();
    child.stdin.take().unwrap().write_all(&frame).unwrap();
    let start = Instant::now();
    let mut out = vec![];
    // EOF arrives only once every holder of the write end has closed it.
    child.stdout.take().unwrap().read_to_end(&mut out).unwrap();
    let elapsed = start.elapsed();
    assert!(child.wait().unwrap().success());
    let reply = dkm_native::read_frame(out.as_slice()).unwrap().unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&reply).unwrap()["code"],
        json!("timeout")
    );
    assert!(
        elapsed < DESKTOP_LIFETIME - Duration::from_secs(5),
        "browser pipe stayed open for {elapsed:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
