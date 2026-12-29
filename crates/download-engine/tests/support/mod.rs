use std::{
    io,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::TcpListener,
    task::JoinHandle,
};
use tokio_rustls::{
    TlsAcceptor,
    rustls::{ServerConfig, pki_types::PrivatePkcs8KeyDer},
};

pub const DATA: &[u8] = b"VelocityDM fixture\r\n\0\xff\x80";
type Requests = Arc<Mutex<Vec<String>>>;
pub struct Server {
    pub base: String,
    pub pem: Option<Vec<u8>>,
    pub requests: Requests,
    handle: JoinHandle<()>,
}
impl Drop for Server {
    fn drop(&mut self) {
        self.handle.abort()
    }
}
impl Server {
    pub async fn start(tls: bool) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (acceptor, pem) = if tls {
            let cert = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
            let key = PrivatePkcs8KeyDer::from(cert.key_pair.serialize_der());
            #[expect(
                deprecated,
                reason = "The loopback fixture uses the same ring provider as the Reqwest client"
            )]
            let cfg = ServerConfig::builder_with_provider(Arc::new(
                tokio_rustls::rustls::crypto::ring::default_provider(),
            ))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert.cert.der().clone()], key.into())
            .unwrap();
            (
                Some(TlsAcceptor::from(Arc::new(cfg))),
                Some(cert.cert.pem().into_bytes()),
            )
        } else {
            (None, None)
        };
        let requests = Requests::default();
        let seen = requests.clone();
        let handle = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let exchange = async {
                    if let Some(acceptor) = &acceptor {
                        serve(acceptor.accept(stream).await?, &seen).await
                    } else {
                        serve(stream, &seen).await
                    }
                };
                // Each test owns one loopback server. Deliberate disconnects are expected.
                let _ = tokio::time::timeout(Duration::from_secs(8), exchange).await;
            }
        });
        let base = if tls {
            format!("https://localhost:{}", addr.port())
        } else {
            format!("http://{addr}")
        };
        Self {
            base,
            pem,
            requests,
            handle,
        }
    }
}

async fn serve<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    seen: &Requests,
) -> io::Result<()> {
    let mut req = Vec::new();
    while req.len() < 8192 && !req.ends_with(b"\r\n\r\n") {
        req.push(stream.read_u8().await?);
    }
    let header = String::from_utf8_lossy(&req).to_ascii_lowercase();
    let path = header.split_whitespace().nth(1).unwrap_or("/");
    let head = header.starts_with("head ");
    let range = header.contains("\r\nrange: bytes=0-0\r\n");
    seen.lock().unwrap().push(header.clone());
    // `/flaky*`: no validators; the first GET stalls halfway.
    let gets = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|h| h.starts_with(&format!("get {path} ")))
        .count();
    let size = DATA.len();
    let meta = "Content-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"fallback.bin\"; filename*=UTF-8''safe%20file.bin\r\nETag: \"v1\"\r\nLast-Modified: Wed, 21 Oct 2015 07:28:00 GMT\r\n";
    let mut body = DATA;
    let mut chunked = false;
    let headers = match path {
        "/huge" => "200 OK\r\nAccept-Ranges: none\r\nContent-Length: 9223372036854775807".into(),
        "/cross-hint" if head => format!(
            "200 OK\r\nContent-Disposition: attachment; filename=\"unrelated.exe\"\r\nContent-Length: {size}\r\nAccept-Ranges: none"
        ),
        "/cross-hint" => "302 Found\r\nLocation: /plain.bin".into(),
        "/plain.bin" => format!("200 OK\r\nContent-Length: {size}"),
        "/duplicate" if !head => {
            format!("200 OK\r\nETag: \"v1\"\r\nETag: \"v2\"\r\nContent-Length: {size}")
        }
        "/partial-head" if head => {
            format!("200 OK\r\nContent-Range: bytes 0-0/{size}\r\nContent-Length: {size}")
        }
        "/signed" | "/signed416" if head => "405 Method Not Allowed".into(),
        "/signed" if range => {
            body = &DATA[..1];
            format!("206 Partial Content\r\nContent-Range: bytes 0-0/+{size}\r\nContent-Length: 1")
        }
        "/signed416" if range => format!("416 Unsatisfied\r\nContent-Range: bytes */+{size}"),
        "/redirect" => "302 Found\r\nLocation: /normal".into(),
        "/loop" => "307 Temporary Redirect\r\nLocation: /loop".into(),
        "/downgrade" => "301 Moved\r\nLocation: http://localhost/".into(),
        "/missing" => "404 Not Found".into(),
        "/limit" => "429 Too Many Requests\r\nRetry-After: 30".into(),
        "/error" => "503 Unavailable".into(),
        "/bad-length" => "200 OK\r\nContent-Length: bad".into(),
        "/bad-location" => "302 Found\r\nLocation: file:///bad".into(),
        "/stall" => {
            tokio::time::sleep(Duration::from_secs(5)).await;
            return Ok(());
        }
        "/range" | "/invalid-range" | "/empty" | "/ignored" if head => {
            "405 Method Not Allowed".into()
        }
        "/range" if range => {
            body = &DATA[..1];
            format!("206 Partial Content\r\nContent-Range: bytes 0-0/{size}\r\nContent-Length: 1")
        }
        "/invalid-range" if range => {
            "206 Partial Content\r\nContent-Range: bytes 1-1/100\r\nContent-Length: 1".into()
        }
        "/empty" if range => "416 Range Not Satisfiable\r\nContent-Range: bytes */0".into(),
        "/empty" => {
            body = &[];
            "200 OK\r\nContent-Length: 0".into()
        }
        "/chunked" | "/broken-chunk" => {
            chunked = true;
            "200 OK\r\nTransfer-Encoding: chunked".into()
        }
        "/unknown" => "200 OK\r\nContent-Type: application/octet-stream".into(),
        "/interrupted" => format!(
            "200 OK\r\nAccept-Ranges: bytes\r\nContent-Length: {}",
            size + 55
        ),
        "/partial" if !head => "206 Partial Content\r\nContent-Range: bytes 0-1/20".into(),
        "/changed" if !head => format!("200 OK\r\nETag: \"v2\"\r\nContent-Length: {size}"),
        "/encoded" => format!(
            "200 OK\r\nAccept-Ranges: none\r\nContent-Encoding: gzip\r\nContent-Length: {size}"
        ),
        "/flaky" => format!("200 OK\r\nAccept-Ranges: bytes\r\nContent-Length: {size}"),
        "/flaky-changed" => format!(
            "200 OK\r\nAccept-Ranges: bytes\r\nContent-Length: {}",
            if gets > 1 { size - 1 } else { size }
        ),
        "/slow" | "/paced" => format!(
            "200 OK\r\nAccept-Ranges: bytes\r\nContent-Length: {}",
            1024 * 1024
        ),
        "/traversal" => format!(
            "200 OK\r\nContent-Disposition: attachment; filename=\"../evil\"\r\nAccept-Ranges: bytes\r\nContent-Length: {size}"
        ),
        _ => format!("200 OK\r\n{meta}Accept-Ranges: bytes\r\nContent-Length: {size}"),
    };
    stream
        .write_all(format!("HTTP/1.1 {headers}\r\nConnection: close\r\n\r\n").as_bytes())
        .await?;
    if !head && headers.starts_with('2') {
        if path.starts_with("/flaky") && gets == 1 {
            stream.write_all(&body[..body.len() / 2]).await?;
            stream.flush().await?;
            // Longer than the test's idle timeout; the fixture serves one
            // connection at a time, so the restart waits for this.
            tokio::time::sleep(Duration::from_millis(700)).await;
            return Ok(());
        }
        if path == "/flaky-changed" && gets > 1 {
            body = &body[..body.len() - 1];
        }
        if path == "/slow" || path == "/paced" {
            let block = vec![7; 256 * 1024];
            for _ in 0..4 {
                stream.write_all(&block).await?;
                stream.flush().await?;
                // Paced spans longer than the 200 ms partial-block flush, so
                // progress has intermediate samples with 1 MiB blocks too.
                tokio::time::sleep(Duration::from_millis(if path == "/slow" {
                    3000
                } else {
                    100
                }))
                .await;
            }
        } else if chunked {
            for chunk in body.chunks(5) {
                stream
                    .write_all(format!("{:x}\r\n", chunk.len()).as_bytes())
                    .await?;
                stream.write_all(chunk).await?;
                stream.write_all(b"\r\n").await?;
            }
            if path != "/broken-chunk" {
                stream.write_all(b"0\r\n\r\n").await?
            }
        } else {
            stream.write_all(body).await?
        }
    }
    stream.shutdown().await
}
