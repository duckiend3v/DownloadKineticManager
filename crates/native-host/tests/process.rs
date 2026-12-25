//! Runs the real host binary with an isolated data directory.
use serde_json::{Value, json};
use std::{
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};

const ALLOWED: &str = "chrome-extension://abcdefghijklmnopabcdefghijklmnop/";
const OTHER: &str = "chrome-extension://ponmlkjihgfedcbaponmlkjihgfedcba/";

struct Data(PathBuf);
impl Drop for Data {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn data(register: bool) -> Data {
    let dir = std::env::temp_dir().join(format!("dkm-native-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(dir.join("Native")).unwrap();
    if register {
        let manifest = json!({"name":"app.dkm.desktop","allowed_origins":[ALLOWED]});
        std::fs::write(dir.join("Native/host.json"), manifest.to_string()).unwrap();
    }
    Data(dir)
}
fn run(data: &Data, origin: &str, input: &[u8]) -> Vec<Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_dkm-native"))
        .arg(origin)
        .env("DKM_DATA_DIR", &data.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let out = child.wait_with_output().unwrap();
    let mut reader = out.stdout.as_slice();
    let mut replies = vec![];
    while let Some(frame) = dkm_native::read_frame(&mut reader).unwrap() {
        replies.push(serde_json::from_slice(&frame).unwrap());
    }
    replies
}
fn frame(v: &Value) -> Vec<u8> {
    let mut out = vec![];
    dkm_native::write_frame(&mut out, v).unwrap();
    out
}

#[test]
fn unlisted_or_unregistered_origins_are_rejected_without_ipc() {
    let id = uuid::Uuid::new_v4().to_string();
    let ping = frame(&json!({"v":1,"id":id,"op":"ping"}));
    let registered = data(true);
    for origin in [
        OTHER,
        "",
        "chrome-extension://abcdefghijklmnopabcdefghijklmnop",
    ] {
        assert_eq!(
            run(&registered, origin, &ping),
            [json!({"v":1,"id":"","status":"error","code":"origin"})]
        );
    }
    assert_eq!(
        run(&data(false), ALLOWED, &ping)[0]["code"],
        json!("origin")
    );
    // No request reached the mailbox.
    assert!(!registered.0.join("Native/ipc.sqlite").exists());
}

#[test]
fn allowed_origin_reports_schema_errors_and_closes_on_bad_framing() {
    let d = data(true);
    let id = uuid::Uuid::new_v4().to_string();
    let mut input =
        frame(&json!({"v":1,"id":id,"op":"addDownload","url":"https://e.org/a","cookies":"x"}));
    input.extend(frame(&json!({"v":2,"id":id,"op":"ping"})));
    input.extend([0, 0, 2, 0]);
    let replies = run(&d, ALLOWED, &input);
    assert_eq!(replies.len(), 3);
    assert_eq!(
        replies[0],
        json!({"v":1,"id":id,"status":"error","code":"schema"})
    );
    assert_eq!(replies[1]["code"], json!("version"));
    assert_eq!(
        replies[2],
        json!({"v":1,"id":"","status":"error","code":"frameSize"})
    );
}
