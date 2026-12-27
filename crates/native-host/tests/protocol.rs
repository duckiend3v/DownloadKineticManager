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
        "data:,x",
        "https://a/\r\n",
        "https://example.org/x#frag",
    ] {
        assert!(!valid_url(url))
    }
    // Signed links keep their query (ADR-027); a referrer may not.
    assert!(valid_url("https://example.org/x?t=1"));
    assert!(!valid_plain_url("https://example.org/x?t=1"));
    for key in ["urls", "reservation", "expectedBytes", "etag"] {
        let mut null = v.clone();
        null[key] = json!(null);
        assert!(decode(null.to_string().as_bytes()).is_err());
    }
    v["v"] = json!(2);
    assert!(matches!(decode(v.to_string().as_bytes()), Err("version")));
    assert!(!authorized("chrome-extension://*/"));
}

#[test]
fn media_operations_allow_query_but_validate_selection_and_title() {
    let id = || uuid::Uuid::new_v4().to_string();
    let ok = |v: serde_json::Value| decode(v.to_string().as_bytes());
    let url = "https://cdn.example/v/master.m3u8?token=abc&exp=1";
    assert!(ok(json!({"v":1,"id":id(),"op":"inspectMedia","url":url})).is_ok());
    assert!(
        ok(json!({"v":1,"id":id(),"op":"captureMedia","url":"https://cdn.example/a.mp4?sig=1"}))
            .is_ok()
    );
    // Ordinary downloads accept signed links too since ADR-027.
    assert!(ok(json!({"v":1,"id":id(),"op":"addDownload","url":url})).is_ok());
    let add = |sel: serde_json::Value| json!({"v":1,"id":id(),"op":"addMedia","url":url,"selection":sel,"title":"Clip 1"});
    assert!(ok(add(json!({"video":"v2","audio":"a0"}))).is_ok());
    assert!(ok(add(json!({"video":"v2","audioOnly":true}))).is_ok());
    assert!(ok(add(json!({"audio":"d3"}))).is_ok());
    for bad in [
        json!({}),
        json!({"video":"V2"}),
        json!({"video":"../x"}),
        json!({"video":"v2","audio":"a0","audioOnly":true}),
        json!({"audioOnly":true}),
        json!({"video":"v2","extra":1}),
        json!({"video":null}),
    ] {
        assert!(ok(add(bad.clone())).is_err(), "{bad}");
    }
    for bad_url in [
        "https://h/m.m3u8#t",
        "file:///c:/m.m3u8",
        "https://u:p@h/m.m3u8",
        "blob:https://h/1",
    ] {
        assert!(
            ok(json!({"v":1,"id":id(),"op":"inspectMedia","url":bad_url})).is_err(),
            "{bad_url}"
        );
    }
    let mut long = add(json!({"video":"v2"}));
    long["title"] = json!("x".repeat(201));
    assert!(matches!(ok(long), Err("title")));
    let mut ctrl = add(json!({"video":"v2"}));
    ctrl["title"] = json!("a\nb");
    assert!(matches!(ok(ctrl), Err("title")));
    // Selection and title belong to addMedia only.
    assert!(ok(json!({"v":1,"id":id(),"op":"inspectMedia","url":url,"title":"x"})).is_err());
    assert!(ok(json!({"v":1,"id":id(),"op":"addMedia","url":url})).is_err());
}

#[test]
fn script_fetched_tracks_replace_the_url_and_are_validated() {
    let id = || uuid::Uuid::new_v4().to_string();
    let ok = |v: serde_json::Value| decode(v.to_string().as_bytes());
    let t = |u: &str| json!({"url":u,"cookie":"sid=1; a=b","referer":"https://site.example/"});
    let tracks = json!([t("https://cdn.example/v.mp4?oh=1"), {"url":"https://cdn.example/a.mp4"}]);
    assert!(ok(json!({"v":1,"id":id(),"op":"inspectMedia","tracks":tracks})).is_ok());
    assert!(
        ok(json!({"v":1,"id":id(),"op":"addMedia","tracks":tracks,"selection":{"video":"t0"}}))
            .is_ok()
    );
    // Exactly one of url and tracks, and only for these operations.
    let url = "https://cdn.example/m.m3u8";
    assert!(ok(json!({"v":1,"id":id(),"op":"inspectMedia","url":url,"tracks":tracks})).is_err());
    assert!(ok(json!({"v":1,"id":id(),"op":"captureMedia","tracks":tracks})).is_err());
    assert!(ok(json!({"v":1,"id":id(),"op":"addDownload","tracks":tracks})).is_err());
    let nine: Vec<_> = (0..9)
        .map(|i| t(&format!("https://cdn.example/{i}.mp4")))
        .collect();
    let dup = [
        t("https://cdn.example/v.mp4"),
        t("https://cdn.example/v.mp4"),
    ];
    let bad_cookie = json!({"url":"https://cdn.example/v.mp4","cookie":"a=1\r\nX: y"});
    let empty_cookie = json!({"url":"https://cdn.example/v.mp4","cookie":""});
    let bad_ref = json!({"url":"https://cdn.example/v.mp4","referer":"javascript:x"});
    let extra = json!({"url":"https://cdn.example/v.mp4","authorization":"x"});
    let blob = json!({"url":"blob:https://site.example/1"});
    for bad in [
        json!([]),
        json!(nine),
        json!(dup),
        json!([bad_cookie]),
        json!([empty_cookie]),
        json!([bad_ref]),
        json!([extra]),
        json!([blob]),
    ] {
        assert!(
            ok(json!({"v":1,"id":id(),"op":"inspectMedia","tracks":bad.clone()})).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn browser_identity_is_accepted_only_for_downloads_and_validated() {
    let id = || uuid::Uuid::new_v4().to_string();
    let ok = |v: serde_json::Value| decode(v.to_string().as_bytes());
    let url = "https://drive.usercontent.google.com/download?id=abc&export=download";
    let full = json!({"v":1,"id":id(),"op":"prepare","url":url,"expectedBytes":7,
        "cookie":"SID=a; HSID=b","referer":"https://drive.google.com/file/d/abc/view",
        "userAgent":"Mozilla/5.0"});
    let r = ok(full.clone()).unwrap();
    assert_eq!(r.auth().cookie.as_deref(), Some("SID=a; HSID=b"));
    assert!(
        !format!("{:?}", r.auth()).contains("SID"),
        "Debug must hide cookies"
    );
    // A size alone (no ETag) is a valid prepare validator now.
    assert!(ok(json!({"v":1,"id":id(),"op":"prepare","url":url,"expectedBytes":7})).is_ok());
    assert!(ok(json!({"v":1,"id":id(),"op":"addDownload","url":url,"cookie":"a=b"})).is_ok());
    for (key, value) in [
        ("cookie", json!("")),
        ("cookie", json!("a=b\r\nX: y")),
        ("cookie", json!("x".repeat(MAX_COOKIE + 1))),
        ("referer", json!("https://drive.google.com/view?token=1")),
        ("referer", json!("javascript:alert(1)")),
        ("userAgent", json!("")),
        ("userAgent", json!("a\nb")),
    ] {
        let mut bad = full.clone();
        bad[key] = value;
        assert!(matches!(ok(bad), Err("auth")), "{key}");
    }
    let mut media = json!({"v":1,"id":id(),"op":"captureMedia","url":url,"cookie":"a=b"});
    assert!(matches!(ok(media.clone()), Err("schema")));
    media["op"] = json!("addBatchDownloads");
    assert!(ok(media).is_err());
}
