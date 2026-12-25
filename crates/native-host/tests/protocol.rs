use dkm_native::*;
use serde_json::json;
use std::io::{Cursor, Read};
struct Fragment(Cursor<Vec<u8>>);
impl Read for Fragment {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(&mut b[..1])
    }
}
#[test]
fn fragmented_utf8_and_consecutive_frames() {
    let msg = json!({"text":"đồ"});
    let mut data = vec![];
    for _ in 0..2 {
        write_frame(&mut data, &msg).unwrap()
    }
    let mut reader = Fragment(Cursor::new(data));
    for _ in 0..2 {
        assert_eq!(
            read_frame(&mut reader).unwrap().unwrap(),
            serde_json::to_vec(&msg).unwrap()
        )
    }
    assert!(read_frame(reader).unwrap().is_none())
}
#[test]
fn malformed_lengths_and_truncation() {
    for data in [
        vec![1, 0],
        vec![0; 4],
        vec![2, 0, 0, 0, 1],
        vec![255; 4],
        vec![1, 0, 1, 0],
    ] {
        assert!(read_frame(data.as_slice()).is_err())
    }
    let mut out = vec![];
    assert!(write_frame(&mut out, &json!("x".repeat(LIMIT))).is_err());
    assert!(out.is_empty())
}
#[test]
fn rejects_unknown_fields_and_credentials() {
    let mut v = json!({"v":1,"op":"addDownload","url":"https://example.org/test","id":uuid::Uuid::new_v4().to_string()});
    assert!(decode(v.to_string().as_bytes()).is_ok());
    for name in [
        "headers",
        "filename",
        "destination",
        "command",
        "cookies",
        "authorization",
    ] {
        let mut bad = v.clone();
        bad[name] = json!("secret");
        assert!(decode(bad.to_string().as_bytes()).is_err())
    }
    for url in [
        "file:///x",
        "https://u:p@example.org/",
        "https://example.org/x?t=1",
        "data:,x",
        "https://a/\r\n",
    ] {
        assert!(!valid_url(url))
    }
    for key in ["urls", "reservation", "expectedBytes", "etag"] {
        let mut null = v.clone();
        null[key] = json!(null);
        assert!(decode(null.to_string().as_bytes()).is_err());
    }
    v["v"] = json!(2);
    assert!(matches!(decode(v.to_string().as_bytes()), Err("version")));
    assert!(!authorized("chrome-extension://*/"));
}
