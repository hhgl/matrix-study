//! Downloads a textbook PDF from links that appeared in a course video's
//! description. Only real PDFs are accepted (magic bytes), because most links
//! people put in descriptions are cloud-drive pages that need a login anyway.

use std::path::{Path, PathBuf};

/// Guard against a link that streams something huge by accident.
pub const MAX_PDF_BYTES: u64 = 200 * 1024 * 1024;

const USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 \
     (KHTML, like Gecko) Chrome/122.0 Safari/537.36";

pub fn looks_like_pdf(bytes: &[u8]) -> bool {
    bytes.starts_with(b"%PDF-")
}

fn sanitize_file_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        let mapped = match ch {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        };
        out.push(mapped);
    }
    let trimmed = out.trim().trim_start_matches('.').trim().to_string();
    if trimmed.to_ascii_lowercase().ends_with(".pdf") && trimmed.len() > 4 {
        trimmed
    } else {
        "textbook.pdf".to_string()
    }
}

/// Best-effort file name from a URL, falling back to `textbook.pdf`.
pub fn file_name_for(url: &str) -> String {
    let without_fragment = url.split('#').next().unwrap_or(url);
    let without_query = without_fragment.split('?').next().unwrap_or(url);
    let last = without_query.rsplit('/').next().unwrap_or("").trim();
    let decoded = last.replace("%20", " ").replace("%28", "(").replace("%29", ")");
    sanitize_file_name(&decoded)
}

/// Downloads `url` into `dest_dir` when it really is a PDF. Returns `Ok(None)`
/// for anything else (HTML page, login wall, non-200).
pub async fn fetch_pdf(url: &str, dest_dir: &Path) -> Result<Option<PathBuf>, String> {
    let client = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .redirect(reqwest::redirect::Policy::limited(10))
        .timeout(std::time::Duration::from_secs(90))
        .build()
        .map_err(|e| format!("无法创建下载器：{e}"))?;

    let mut response = match client.get(url).send().await {
        Ok(response) => response,
        Err(_) => return Ok(None),
    };
    if !response.status().is_success() {
        return Ok(None);
    }
    if let Some(length) = response.content_length() {
        if length > MAX_PDF_BYTES {
            return Ok(None);
        }
    }

    let mut body: Vec<u8> = Vec::new();
    let mut accepted = false;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| format!("下载中断：{e}"))?
    {
        body.extend_from_slice(&chunk);
        if !accepted {
            // The first bytes decide whether this is a PDF at all; bail out as
            // soon as we know it isn't, instead of pulling the whole page.
            if body.len() >= 5 {
                if !looks_like_pdf(&body) {
                    return Ok(None);
                }
                accepted = true;
            }
        }
        if body.len() as u64 > MAX_PDF_BYTES {
            return Ok(None);
        }
    }
    if !looks_like_pdf(&body) {
        return Ok(None);
    }

    std::fs::create_dir_all(dest_dir).map_err(|e| format!("无法创建课程目录：{e}"))?;
    let target = dest_dir.join(file_name_for(url));
    std::fs::write(&target, &body).map_err(|e| format!("无法保存教材：{e}"))?;
    Ok(Some(target))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};

    async fn serve_once(status: &str, content_type: &str, body: Vec<u8>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let status = status.to_string();
        let content_type = content_type.to_string();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            {
                let mut reader = tokio::io::BufReader::new(&mut socket);
                let mut lines = reader.lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if line.is_empty() {
                        break;
                    }
                }
            }
            let response = format!(
                "HTTP/1.1 {status}\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
            socket.write_all(&body).await.unwrap();
            socket.flush().await.unwrap();
            let _ = socket.shutdown().await;
        });
        format!("http://{addr}")
    }

    #[test]
    fn recognises_pdf_magic_and_names() {
        assert!(looks_like_pdf(b"%PDF-1.7\n"));
        assert!(!looks_like_pdf(b"<html>"));
        assert_eq!(file_name_for("https://x.com/a/工程矩阵理论.pdf"), "工程矩阵理论.pdf");
        assert_eq!(file_name_for("https://x.com/download?id=1"), "textbook.pdf");
        assert_eq!(file_name_for("https://x.com/a/b%20c.pdf"), "b c.pdf");
        assert_eq!(file_name_for("https://x.com/a/../../evil.pdf"), "evil.pdf");
    }

    #[tokio::test]
    async fn saves_a_real_pdf() {
        let dir = tempfile::tempdir().unwrap();
        let url = serve_once("200 OK", "application/pdf", b"%PDF-1.4\nhello".to_vec()).await;
        let saved = fetch_pdf(&url, dir.path()).await.unwrap();
        let saved = saved.expect("pdf should be saved");
        assert_eq!(saved.file_name().unwrap().to_str().unwrap(), "textbook.pdf");
        assert_eq!(std::fs::read(&saved).unwrap(), b"%PDF-1.4\nhello");
    }

    #[tokio::test]
    async fn rejects_html_pages() {
        let dir = tempfile::tempdir().unwrap();
        let url = serve_once("200 OK", "text/html", b"<html>login</html>".to_vec()).await;
        assert!(fetch_pdf(&url, dir.path()).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn rejects_error_statuses() {
        let dir = tempfile::tempdir().unwrap();
        let url = serve_once("404 Not Found", "text/html", b"nope".to_vec()).await;
        assert!(fetch_pdf(&url, dir.path()).await.unwrap().is_none());
    }
}
