//! Loopback HTTP media server.
//!
//! macOS WKWebView routes `<video>`/`<audio>` through AVAssetResourceLoader,
//! which does not reliably support Tauri's `asset://` custom scheme for large
//! media files — large H.264 mp4s fail with `MEDIA_ERR_SRC_NOT_SUPPORTED`
//! (code 4). Serving the same files over a same-origin HTTP server on
//! 127.0.0.1 makes WebKit take its native media pipeline, which issues proper
//! Range requests and supports seeking. See tauri issues #3725, #7355, #6375.
//!
//! The server binds to 127.0.0.1 on an ephemeral port, supports HTTP Range
//! (206 Partial Content), and refuses path traversal outside the root.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::thread::JoinHandle;

use tiny_http::{Header, Method, Response, Server};

pub struct MediaServer {
    pub base_url: String,
    /// The served root. Swapping courses re-points it without restarting the
    /// loopback server (the port is stable for the lifetime of the app).
    root: Arc<RwLock<PathBuf>>,
    _handle: Option<JoinHandle<()>>,
}

impl MediaServer {
    /// Starts the server on 127.0.0.1 using an OS-assigned port. The server
    /// thread runs until the process exits (it holds no state to tear down).
    pub fn start(root: PathBuf) -> Result<Self, String> {
        let server =
            Server::http("127.0.0.1:0").map_err(|e| format!("bind media server failed: {e}"))?;
        let addr = server.server_addr().to_ip().ok_or_else(|| {
            "media server bound to a non-IP socket".to_string()
        })?;
        let base_url = format!("http://127.0.0.1:{}", addr.port());

        let canonical_root = root
            .canonicalize()
            .map_err(|e| format!("media root {} not accessible: {e}", root.display()))?;

        let shared_root = Arc::new(RwLock::new(canonical_root));
        let thread_root = Arc::clone(&shared_root);
        let handle = std::thread::spawn(move || {
            serve_loop(server, thread_root);
        });

        Ok(Self {
            base_url,
            root: shared_root,
            _handle: Some(handle),
        })
    }

    /// Re-points the server at another course package's directory.
    pub fn set_root(&self, root: impl Into<PathBuf>) -> Result<(), String> {
        let path: PathBuf = root.into();
        let canonical = path
            .canonicalize()
            .map_err(|e| format!("media root {} not accessible: {e}", path.display()))?;
        *self
            .root
            .write()
            .map_err(|_| "media root lock poisoned".to_string())? = canonical;
        Ok(())
    }

    /// The directory currently served (canonical).
    pub fn root(&self) -> PathBuf {
        self.root
            .read()
            .map(|r| r.clone())
            .unwrap_or_else(|_| PathBuf::new())
    }

    /// Builds the HTTP URL for a file directly under the root. The filename is
    /// percent-encoded so non-ASCII / space names survive.
    pub fn url_for(&self, filename: &str) -> String {
        format!("{}/{}", self.base_url, percent_encode(filename))
    }
}

fn serve_loop(server: Server, root: Arc<RwLock<PathBuf>>) {
    for request in server.incoming_requests() {
        // Read the root per request so a course switch takes effect immediately.
        let current = root
            .read()
            .map(|r| r.clone())
            .unwrap_or_else(|_| PathBuf::new());
        let _ = handle_request(request, &current);
    }
}

fn handle_request(request: tiny_http::Request, root: &Path) -> Result<(), ()> {
    // Answer CORS preflights: a cross-origin <video crossorigin> carrying a
    // Range header may trigger an OPTIONS probe before the actual GET. Let it
    // through so frame capture (canvas drawImage) isn't blocked.
    if *request.method() == Method::Options {
        let resp = Response::empty(204)
            .with_header(header("Access-Control-Allow-Origin", "*"))
            .with_header(header("Access-Control-Allow-Methods", "GET, HEAD, OPTIONS"))
            .with_header(header("Access-Control-Allow-Headers", "Range"))
            .with_header(header("Access-Control-Max-Age", "86400"));
        return request.respond(resp).map_err(|_| ());
    }

    if *request.method() != Method::Get && *request.method() != Method::Head {
        let resp = Response::from_string("method not allowed").with_status_code(405);
        return request.respond(resp).map_err(|_| ());
    }

    // request.url() includes the query string; strip it.
    let url_path = request.url().split('?').next().unwrap_or("/");
    let rel = match percent_decode(url_path.trim_start_matches('/')) {
        Ok(p) => p,
        Err(_) => return respond_not_found(request),
    };

    let full = root.join(&rel);
    // Canonicalize to defeat `..` traversal; verify the result is under root.
    let full = match full.canonicalize() {
        Ok(p) if p.starts_with(root) && p.is_file() => p,
        _ => return respond_not_found(request),
    };

    let mut file = match std::fs::File::open(&full) {
        Ok(f) => f,
        Err(_) => return respond_not_found(request),
    };
    let len = match file.metadata() {
        Ok(m) => m.len(),
        Err(_) => return respond_not_found(request),
    };
    let mime = mime_for(&full);

    let range_header = request
        .headers()
        .iter()
        .find(|h| h.field.equiv("Range"))
        .map(|h| h.value.as_str());

    let (status, start, end) = match range_header.and_then(parse_range) {
        Some((s, e)) => {
            let end = e.min(len.saturating_sub(1));
            if s >= len || s > end {
                let resp = Response::from_string("range not satisfiable")
                    .with_status_code(416)
                    .with_header(header("Content-Range", &format!("bytes */{len}")));
                return request.respond(resp).map_err(|_| ());
            }
            (206, s, end)
        }
        None => (200, 0, len.saturating_sub(1)),
    };

    let nbytes = end + 1 - start;
    let mut buf = Vec::with_capacity(nbytes as usize);
    if file.seek(SeekFrom::Start(start)).is_ok() {
        let _ = file.take(nbytes).read_to_end(&mut buf);
    }

    let mut resp = Response::from_data(buf)
        .with_status_code(status)
        .with_header(header("Accept-Ranges", "bytes"))
        .with_header(header("Content-Type", mime))
        // Allow the tauri WebView to draw served video into a canvas and export
        // a frame as PNG (the media origin differs from the page origin).
        .with_header(header("Access-Control-Allow-Origin", "*"));
    if status == 206 {
        resp = resp.with_header(header(
            "Content-Range",
            &format!("bytes {start}-{end}/{len}"),
        ));
    }
    request.respond(resp).map_err(|_| ())
}

fn respond_not_found(request: tiny_http::Request) -> Result<(), ()> {
    request
        .respond(Response::from_string("not found").with_status_code(404))
        .map_err(|_| ())
}

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name, value).unwrap_or_else(|_| Header::from_bytes("X", "0").unwrap())
}

fn mime_for(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .as_deref()
    {
        Some("mp4") => "video/mp4",
        Some("m4v") => "video/mp4",
        Some("webm") => "video/webm",
        Some("pdf") => "application/pdf",
        Some("json") => "application/json; charset=utf-8",
        Some("m3u8") => "application/vnd.apple.mpegurl",
        Some("ts") => "video/mp2t",
        Some("aac") => "audio/aac",
        Some("mp3") => "audio/mpeg",
        _ => "application/octet-stream",
    }
}

/// Parses a single `bytes=start-end` range. Returns (start, end+1 style) —
/// actually returns (start, end_inclusive). Supports open-ended `bytes=N-`.
fn parse_range(value: &str) -> Option<(u64, u64)> {
    let spec = value.strip_prefix("bytes=")?;
    let (s, e) = spec.split_once('-')?;
    let start: u64 = s.parse().ok()?;
    let end = if e.trim().is_empty() {
        u64::MAX
    } else {
        e.parse().ok()?
    };
    Some((start, end))
}

/// Percent-decodes a path segment. Returns Err on malformed escapes.
fn percent_decode(s: &str) -> Result<String, String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err("incomplete percent escape".into());
            }
            let hi = hex_val(bytes[i + 1])?;
            let lo = hex_val(bytes[i + 2])?;
            out.push((hi << 4) | lo);
            i += 3;
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|e| e.to_string())
}

fn hex_val(b: u8) -> Result<u8, String> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err(format!("bad hex byte: {b}")),
    }
}

/// Percent-encodes a filename for use in a URL path. Keeps unreserved chars;
/// encodes everything else (spaces, CJK, brackets, the U+29F8 slash, etc.).
fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b'/' => out.push_str("%2F"),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::tempdir;

    #[test]
    fn parses_byte_ranges() {
        assert_eq!(parse_range("bytes=0-1023"), Some((0, 1023)));
        assert_eq!(parse_range("bytes=100-"), Some((100, u64::MAX)));
        assert_eq!(parse_range("bytes=5-5"), Some((5, 5)));
        assert_eq!(parse_range("items=0-10"), None);
        assert_eq!(parse_range("bytes=abc-10"), None);
    }

    #[test]
    fn roundtrips_percent_encoding_for_cjk_and_spaces() {
        for name in [
            "video 01.mp4",
            "工程矩阵理论.mp4",
            "p02 - 【工程矩阵理论 ⧸ 矩阵论】.mp4",
        ] {
            let encoded = percent_encode(name);
            assert_eq!(percent_decode(&encoded).unwrap(), name);
            assert!(!encoded.contains(' '), "spaces must be encoded: {encoded}");
        }
    }

    #[test]
    fn rejects_malformed_percent_escapes() {
        assert!(percent_decode("%ZZ").is_err());
        assert!(percent_decode("%2").is_err());
    }

    #[test]
    fn mime_types() {
        assert_eq!(mime_for(Path::new("a/b.mp4")), "video/mp4");
        assert_eq!(mime_for(Path::new("b.PDF")), "application/pdf");
        assert_eq!(mime_for(Path::new("x.json")), "application/json; charset=utf-8");
        assert_eq!(mime_for(Path::new("x.bin")), "application/octet-stream");
    }

    // Integration: actually start the server and fetch with Range.
    #[test]
    fn serves_files_with_partial_content() {
        let dir = tempdir().unwrap();
        let file_path = dir.path().join("clip.mp4");
        let payload: Vec<u8> = (0..5000u32).map(|i| (i % 251) as u8).collect();
        std::fs::File::create(&file_path)
            .unwrap()
            .write_all(&payload)
            .unwrap();

        let server = MediaServer::start(dir.path().to_path_buf()).unwrap();
        let url = server.url_for("clip.mp4");

        let resp = reqwest::blocking::get(&url).unwrap();
        assert_eq!(resp.status().as_u16(), 200);
        assert_eq!(resp.headers()["content-length"], "5000");
        assert_eq!(resp.bytes().unwrap().as_ref(), payload.as_slice());

        // Range request -> 206 with correct slice.
        let client = reqwest::blocking::Client::new();
        let resp = client
            .get(&url)
            .header("Range", "bytes=100-199")
            .send()
            .unwrap();
        assert_eq!(resp.status().as_u16(), 206);
        assert_eq!(resp.headers()["content-range"], "bytes 100-199/5000");
        assert_eq!(resp.headers()["accept-ranges"], "bytes");
        let body = resp.bytes().unwrap();
        assert_eq!(body.len(), 100);
        assert_eq!(body.as_ref(), &payload[100..200]);
    }

    #[test]
    fn sends_cors_header_so_video_frames_can_be_captured_to_canvas() {
        // The video is served from 127.0.0.1 while the page is a tauri origin.
        // Drawing it into a <canvas> and exporting PNG requires a CORS-allowed
        // response, otherwise the canvas is tainted and toDataURL() throws.
        let dir = tempdir().unwrap();
        std::fs::write(dir.path().join("clip.mp4"), b"fake").unwrap();
        let server = MediaServer::start(dir.path().to_path_buf()).unwrap();
        let url = server.url_for("clip.mp4");

        let resp = reqwest::blocking::get(&url).unwrap();
        assert_eq!(resp.status().as_u16(), 200);
        assert_eq!(resp.headers()["access-control-allow-origin"], "*");
    }

    #[test]
    fn answers_cors_preflight_for_video_range_requests() {
        let dir = tempdir().unwrap();
        std::fs::write(dir.path().join("clip.mp4"), b"fake").unwrap();
        let server = MediaServer::start(dir.path().to_path_buf()).unwrap();
        let url = server.url_for("clip.mp4");

        let client = reqwest::blocking::Client::new();
        let resp = client
            .request(reqwest::Method::OPTIONS, &url)
            .header("Access-Control-Request-Method", "GET")
            .header("Access-Control-Request-Headers", "range")
            .send()
            .unwrap();
        assert_eq!(resp.status().as_u16(), 204);
        assert_eq!(resp.headers()["access-control-allow-origin"], "*");
        assert!(resp
            .headers()["access-control-allow-headers"]
            .to_str()
            .unwrap()
            .to_lowercase()
            .contains("range"));
    }

    #[test]
    fn blocks_path_traversal() {
        let dir = tempdir().unwrap();
        std::fs::write(dir.path().join("ok.mp4"), b"data").unwrap();
        std::fs::write(dir.path().parent().unwrap().join("secret.mp4"), b"topsecret").unwrap();

        let server = MediaServer::start(dir.path().to_path_buf()).unwrap();
        // %2e%2e = ..
        let url = format!("{}/%2e%2e/secret.mp4", server.base_url);
        let resp = reqwest::blocking::get(&url).unwrap();
        assert_eq!(resp.status().as_u16(), 404);
    }

    fn http_get(url: &str) -> (u16, String) {
        use std::io::Write;
        let rest = url.strip_prefix("http://").expect("http url");
        let (addr, path) = rest.split_once('/').expect("path");
        let mut stream = std::net::TcpStream::connect(addr).unwrap();
        write!(
            stream,
            "GET /{} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
            path, addr
        )
        .unwrap();
        let mut buf = Vec::new();
        stream.read_to_end(&mut buf).unwrap();
        let text = String::from_utf8_lossy(&buf).to_string();
        let status = text
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|c| c.parse().ok())
            .unwrap_or(0);
        (status, text)
    }

    #[test]
    fn switching_the_root_takes_effect_without_restarting() {
        let a = tempdir().unwrap();
        let b = tempdir().unwrap();
        std::fs::write(a.path().join("a.mp4"), b"aaaa").unwrap();
        std::fs::write(b.path().join("b.mp4"), b"bbbb").unwrap();

        let server = MediaServer::start(a.path().to_path_buf()).unwrap();
        let (status, body) = http_get(&server.url_for("a.mp4"));
        assert_eq!(status, 200, "{body}");
        assert!(body.contains("aaaa"));

        server.set_root(b.path().to_path_buf()).unwrap();
        let (status, body) = http_get(&server.url_for("b.mp4"));
        assert_eq!(status, 200, "{body}");
        assert!(body.contains("bbbb"));

        // The old root is no longer served.
        let (status, _) = http_get(&server.url_for("a.mp4"));
        assert_eq!(status, 404);
    }

    #[test]
    fn set_root_rejects_a_missing_directory() {
        let holder = tempdir().unwrap();
        let server = MediaServer::start(holder.path().to_path_buf()).unwrap();
        assert!(server.set_root(holder.path().join("nope")).is_err());
        assert_eq!(server.root(), holder.path().canonicalize().unwrap());
    }
}
