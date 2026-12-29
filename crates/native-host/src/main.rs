use dkm_native::*;
use std::{
    io,
    process::{Command, Stdio},
    time::{Duration, Instant},
};
fn launch() -> Result<()> {
    let exe = std::env::current_exe()
        .map_err(|_| "desktop")?
        .with_file_name("dkm.exe");
    // A failure here must not block admission; the launch still works and
    // only the browser pipe would stay referenced.
    let _ = disinherit_stdio();
    let mut cmd = Command::new(exe);
    // Started for the browser: stay in the tray; a download that asks
    // shows only its own small window (ADR-030).
    cmd.arg("--minimized")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Leave the browser's short-lived native host job when supported.
        cmd.creation_flags(0x01000000 | 0x08000000);
        if cmd.spawn().is_ok() {
            return Ok(());
        }
        cmd.creation_flags(0x08000000);
    }
    cmd.spawn().map_err(|_| "desktop")?;
    Ok(())
}
fn forward(origin: &str, body: &[u8]) -> Result<serde_json::Value> {
    let r = decode(body)?;
    let ms = if matches!(r.op, Op::Ping | Op::Handshake) {
        4500
    } else {
        6500
    };
    let mail = Mailbox::open()?;
    let key = mail.post(origin, body, ms)?;
    let start = Instant::now();
    let mut launched = false;
    while start.elapsed() < Duration::from_millis(ms as u64) {
        if let Some(value) = mail.take(&key)? {
            return Ok(value);
        }
        if !launched && start.elapsed() > Duration::from_millis(220) {
            let lock = std::fs::File::open(root()?.join("running.lock"));
            if lock.is_err() || lock.is_ok_and(|f| f.try_lock().is_ok()) {
                launch()?
            }
            launched = true;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    Err("timeout")
}
fn main() {
    let origin = std::env::args().nth(1).unwrap_or_default();
    if !authorized(&origin) {
        let _ = write_frame(io::stdout().lock(), &error("", "origin"));
        return;
    }
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    loop {
        let data = match read_frame(&mut input) {
            Ok(Some(data)) => data,
            Ok(None) => break,
            Err(e) => {
                let _ = write_frame(&mut output, &error("", e));
                break;
            }
        };
        if !authorized(&origin) {
            let _ = write_frame(&mut output, &error("", "origin"));
            break;
        }
        let reply = forward(&origin, &data).unwrap_or_else(|e| {
            let v = serde_json::from_slice::<serde_json::Value>(&data).unwrap_or_default();
            error(
                v["id"]
                    .as_str()
                    .filter(|id| valid_id(id))
                    .unwrap_or_default(),
                e,
            )
        });
        if write_frame(&mut output, &reply).is_err() {
            break;
        }
    }
}
