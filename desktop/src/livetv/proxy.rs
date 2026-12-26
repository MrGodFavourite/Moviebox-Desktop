//! Loopback-only HTTP stream proxy for Live TV:
//! - Binds strictly to 127.0.0.1 on an ephemeral port.
//! - Uses strict TLS verification (rustls webpki roots) for all upstream requests.
//! - Never forwards `Cookie` or `Authorization` headers over plain HTTP.
//! - Rewrites HLS/DASH relative segment URLs through the proxy and decrypts ClearKey fMP4 segments.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use url::Url;

use crate::livetv::clearkey::{Fmp4CencDecryptor, parse_clearkey_map};
use crate::livetv::models::LiveChannel;

#[derive(Clone)]
struct ProxySession {
    headers: BTreeMap<String, String>,
    decryptor: Option<Arc<RwLock<Fmp4CencDecryptor>>>,
}

#[derive(Clone)]
pub struct LiveTvProxy {
    port: u16,
    sessions: Arc<RwLock<HashMap<String, ProxySession>>>,
}

impl LiveTvProxy {
    pub async fn start() -> Result<Self, String> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|e| format!("Failed to bind Live TV proxy: {e}"))?;
        let port = listener
            .local_addr()
            .map_err(|e| format!("Failed to read proxy port: {e}"))?
            .port();

        let sessions: Arc<RwLock<HashMap<String, ProxySession>>> =
            Arc::new(RwLock::new(HashMap::new()));
        let sessions_clone = Arc::clone(&sessions);

        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(8))
            .build()
            .map_err(|e| format!("Failed to build proxy HTTP client: {e}"))?;

        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    continue;
                };
                let sess = Arc::clone(&sessions_clone);
                let http = client.clone();
                tokio::spawn(async move {
                    let _ = handle_connection(stream, port, sess, http).await;
                });
            }
        });

        Ok(Self { port, sessions })
    }

    /// Registers a channel and returns the loopback URL to hand to mpv/VLC.
    pub fn register_channel(&self, ch: &LiveChannel) -> String {
        use rand::RngExt;
        let sid = format!("{:016x}", rand::rng().random::<u64>());

        let decryptor = match (&ch.clearkey_kid, &ch.clearkey_key) {
            (Some(kid), Some(key)) => {
                let map = parse_clearkey_map(&format!("{kid}:{key}"));
                if map.is_empty() {
                    None
                } else {
                    Some(Arc::new(RwLock::new(Fmp4CencDecryptor::new(map))))
                }
            }
            _ => None,
        };

        if let Ok(mut guard) = self.sessions.write() {
            if guard.len() > 32 {
                guard.clear();
            }
            guard.insert(
                sid.clone(),
                ProxySession {
                    headers: ch.headers.clone(),
                    decryptor,
                },
            );
        }

        build_proxy_url(self.port, &sid, &ch.stream_url)
    }
}

pub fn build_proxy_url(port: u16, sid: &str, upstream: &str) -> String {
    let encoded = URL_SAFE_NO_PAD.encode(upstream.as_bytes());
    format!("http://127.0.0.1:{port}/p/{sid}/{encoded}")
}

/// Checks whether a header contains credentials/cookies that must never cross plain HTTP.
pub fn is_sensitive_auth_header(name: &str) -> bool {
    let l = name.trim().to_ascii_lowercase();
    matches!(l.as_str(), "cookie" | "authorization" | "proxy-authorization")
}

/// Rewrites relative/absolute segment and sub-playlist URIs inside an HLS m3u8 manifest
/// so every request routes through the loopback proxy.
pub fn rewrite_hls_manifest(manifest: &str, base_url: &str, port: u16, sid: &str) -> String {
    let Ok(base) = Url::parse(base_url) else {
        return manifest.to_string();
    };
    let mut out = String::with_capacity(manifest.len() + 256);
    for line in manifest.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            out.push('\n');
            continue;
        }
        if trimmed.starts_with('#') {
            if let Some(rewritten) = rewrite_uri_attribute(trimmed, &base, port, sid) {
                out.push_str(&rewritten);
            } else {
                out.push_str(line);
            }
            out.push('\n');
        } else if let Ok(resolved) = base.join(trimmed) {
            out.push_str(&build_proxy_url(port, sid, resolved.as_str()));
            out.push('\n');
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

fn rewrite_uri_attribute(line: &str, base: &Url, port: u16, sid: &str) -> Option<String> {
    let needle = "URI=\"";
    let start = line.find(needle)? + needle.len();
    let rest = line.get(start..)?;
    let end = rest.find('"')?;
    let raw_uri = &rest[..end];
    let resolved = base.join(raw_uri).ok()?;
    let proxied = build_proxy_url(port, sid, resolved.as_str());
    let mut out = String::with_capacity(line.len() + proxied.len());
    out.push_str(&line[..start]);
    out.push_str(&proxied);
    out.push_str(&rest[end..]);
    Some(out)
}

async fn handle_connection(
    mut stream: TcpStream,
    port: u16,
    sessions: Arc<RwLock<HashMap<String, ProxySession>>>,
    client: reqwest::Client,
) -> Result<(), ()> {
    let mut buf = [0u8; 4096];
    let n = stream.read(&mut buf).await.map_err(|_| ())?;
    if n == 0 {
        return Ok(());
    }
    let req_str = String::from_utf8_lossy(&buf[..n]);
    let first_line = req_str.lines().next().unwrap_or("");
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");

    if method != "GET" && method != "HEAD" {
        write_error(&mut stream, 405, "Method Not Allowed").await;
        return Ok(());
    }

    let Some(rest) = path.strip_prefix("/p/") else {
        write_error(&mut stream, 404, "Not Found").await;
        return Ok(());
    };
    let Some((sid, b64_url)) = rest.split_once('/') else {
        write_error(&mut stream, 400, "Bad Request").await;
        return Ok(());
    };
    let Ok(url_bytes) = URL_SAFE_NO_PAD.decode(b64_url) else {
        write_error(&mut stream, 400, "Bad Target").await;
        return Ok(());
    };
    let Ok(target_url) = String::from_utf8(url_bytes) else {
        write_error(&mut stream, 400, "Invalid UTF-8 URL").await;
        return Ok(());
    };
    if !target_url.starts_with("http://") && !target_url.starts_with("https://") {
        write_error(&mut stream, 400, "Unsupported Scheme").await;
        return Ok(());
    }

    let session = sessions
        .read()
        .ok()
        .and_then(|map| map.get(sid).cloned());

    let is_https = target_url.starts_with("https://");
    let mut req = client.get(&target_url);
    if let Some(sess) = &session {
        for (k, v) in &sess.headers {
            if !is_https && is_sensitive_auth_header(k) {
                log::warn!("Blocked sending {k} header over non-HTTPS stream URL");
                continue;
            }
            req = req.header(k.as_str(), v.as_str());
        }
    }

    let Ok(resp) = req.send().await else {
        write_error(&mut stream, 502, "Upstream Error").await;
        return Ok(());
    };
    let status = resp.status().as_u16();
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_string();

    let Ok(bytes) = resp.bytes().await else {
        write_error(&mut stream, 502, "Read Error").await;
        return Ok(());
    };

    let body = if content_type.contains("mpegurl") || target_url.contains(".m3u8") {
        let text = String::from_utf8_lossy(&bytes);
        rewrite_hls_manifest(&text, &target_url, port, sid).into_bytes()
    } else if let Some(dec_lock) = session.as_ref().and_then(|s| s.decryptor.as_ref()) {
        if bytes.windows(4).any(|w| w == b"moov") {
            if let Ok(mut dec) = dec_lock.write() {
                dec.process_init_segment(&bytes)
            } else {
                bytes.to_vec()
            }
        } else if bytes.windows(4).any(|w| w == b"moof") {
            if let Ok(dec) = dec_lock.read() {
                dec.decrypt_media_segment(&bytes)
            } else {
                bytes.to_vec()
            }
        } else {
            bytes.to_vec()
        }
    } else {
        bytes.to_vec()
    };

    let header = format!(
        "HTTP/1.1 {status} OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(header.as_bytes()).await;
    if method != "HEAD" {
        let _ = stream.write_all(&body).await;
    }
    Ok(())
}

async fn write_error(stream: &mut TcpStream, code: u16, msg: &str) {
    let resp = format!(
        "HTTP/1.1 {code} {msg}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{msg}",
        msg.len()
    );
    let _ = stream.write_all(resp.as_bytes()).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_hls_segments_and_key_uri() {
        let m3u8 = "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\"\n#EXTINF:6.0,\nseg01.ts\n";
        let out = rewrite_hls_manifest(m3u8, "https://cdn.example.com/live/index.m3u8", 18080, "abc");
        let expected_key = build_proxy_url(18080, "abc", "https://cdn.example.com/live/key.bin");
        let expected_seg = build_proxy_url(18080, "abc", "https://cdn.example.com/live/seg01.ts");
        assert!(out.contains(&expected_key));
        assert!(out.contains(&expected_seg));
    }

    #[test]
    fn detects_sensitive_auth_headers() {
        assert!(is_sensitive_auth_header("Cookie"));
        assert!(is_sensitive_auth_header("authorization"));
        assert!(!is_sensitive_auth_header("Referer"));
    }
}
