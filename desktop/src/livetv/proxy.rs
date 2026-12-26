//! Loopback-only HTTP stream proxy for Live TV:
//! - Binds strictly to 127.0.0.1 on an ephemeral port.
//! - Uses strict TLS verification (rustls webpki roots) for all upstream requests.
//! - Never forwards `Cookie` or `Authorization` headers over plain HTTP.
//! - Rewrites HLS/DASH relative segment URLs through the proxy and decrypts ClearKey fMP4 segments.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use url::Url;

use crate::livetv::clearkey::{has_top_level_box, parse_clearkey_map, Fmp4CencDecryptor};
use crate::livetv::models::LiveChannel;

#[derive(Clone)]
struct ProxySession {
    headers: BTreeMap<String, String>,
    decryptor: Option<Arc<RwLock<Fmp4CencDecryptor>>>,
    last_used: Arc<std::sync::Mutex<std::time::Instant>>,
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

        // No total timeout: continuous live streams never "finish".
        let client = crate::livetv::doh::client_builder()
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
    #[allow(dead_code)]
    pub fn register_channel(&self, ch: &LiveChannel) -> String {
        let initial_keys = match (&ch.clearkey_kid, &ch.clearkey_key) {
            (Some(kid), Some(key)) => parse_clearkey_map(&format!("{kid}:{key}")),
            _ => HashMap::new(),
        };
        self.register_channel_with_keys(ch, initial_keys)
    }

    /// Async variant that also fetches `clearkey_license_url` when inline kid:key are absent.
    pub async fn register_channel_async(&self, ch: &LiveChannel) -> String {
        let mut keys = match (&ch.clearkey_kid, &ch.clearkey_key) {
            (Some(kid), Some(key)) => parse_clearkey_map(&format!("{kid}:{key}")),
            _ => HashMap::new(),
        };
        if keys.is_empty() {
            if let Some(lic_url) = ch.clearkey_license_url.as_deref() {
                if let Ok(client) = crate::livetv::doh::client_builder()
                    .connect_timeout(Duration::from_secs(6))
                    .timeout(Duration::from_secs(10))
                    .build()
                {
                    let mut req = client.get(lic_url);
                    let is_https = lic_url.to_ascii_lowercase().starts_with("https://");
                    for (k, v) in &ch.headers {
                        if !is_https && is_sensitive_auth_header(k) {
                            continue;
                        }
                        req = req.header(k.as_str(), v.as_str());
                    }
                    if let Ok(resp) = req.send().await {
                        if resp.status().is_success() {
                            if let Ok(body) = resp.text().await {
                                keys = parse_clearkey_map(&body);
                            }
                        }
                    }
                }
            }
        }
        self.register_channel_with_keys(ch, keys)
    }

    fn register_channel_with_keys(
        &self,
        ch: &LiveChannel,
        keys: HashMap<[u8; 16], [u8; 16]>,
    ) -> String {
        use rand::RngExt;
        let sid = format!("{:016x}", rand::rng().random::<u64>());

        let decryptor = if keys.is_empty() {
            None
        } else {
            Some(Arc::new(RwLock::new(Fmp4CencDecryptor::new(keys))))
        };

        if let Ok(mut guard) = self.sessions.write() {
            // Drop only the longest-idle session, never the ones being played.
            if guard.len() >= 32 {
                let oldest = guard
                    .iter()
                    .min_by_key(|(_, s)| s.last_used.lock().map(|t| *t).ok())
                    .map(|(k, _)| k.clone());
                if let Some(key) = oldest {
                    guard.remove(&key);
                }
            }
            guard.insert(
                sid.clone(),
                ProxySession {
                    headers: ch.headers.clone(),
                    decryptor,
                    last_used: Arc::new(std::sync::Mutex::new(std::time::Instant::now())),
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
    matches!(
        l.as_str(),
        "cookie" | "authorization" | "proxy-authorization"
    )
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

fn xml_unescape(v: &str) -> String {
    v.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// Proxy address for a DASH base URL; relative segment paths append to it.
fn build_dash_base(port: u16, sid: &str, url: &Url) -> Option<String> {
    let dir = url.join("./").ok()?;
    let tail = url.as_str().strip_prefix(dir.as_str()).unwrap_or("");
    let encoded = URL_SAFE_NO_PAD.encode(dir.as_str().as_bytes());
    Some(format!("http://127.0.0.1:{port}/d/{sid}/{encoded}/{tail}"))
}

/// Rewrites `<BaseURL>` values; returns the text and whether any element was seen.
fn rewrite_base_urls(
    part: &str,
    base: &Url,
    port: u16,
    sid: &str,
    include_relative: bool,
) -> (String, bool) {
    let mut out = String::with_capacity(part.len());
    let mut rest = part;
    let mut seen = false;
    while let Some(start) = rest.find("<BaseURL") {
        let Some(open_end) = rest[start..].find('>').map(|i| start + i + 1) else {
            break;
        };
        let Some(close) = rest[open_end..].find("</BaseURL>").map(|i| open_end + i) else {
            break;
        };
        seen = true;
        let value = xml_unescape(rest[open_end..close].trim());
        let needs = include_relative || value.contains("://") || value.starts_with('/');
        let proxied = needs
            .then(|| base.join(&value).ok())
            .flatten()
            .and_then(|u| build_dash_base(port, sid, &u));
        out.push_str(&rest[..open_end]);
        match proxied {
            Some(p) => out.push_str(&p.replace('&', "&amp;")),
            None => out.push_str(&rest[open_end..close]),
        }
        rest = &rest[close..];
    }
    out.push_str(rest);
    (out, seen)
}

/// Routes a DASH manifest's relative and absolute base URLs through the proxy.
pub fn rewrite_mpd(manifest: &str, mpd_url: &str, port: u16, sid: &str) -> String {
    let (Ok(base), Some(split)) = (Url::parse(mpd_url), manifest.find("<Period")) else {
        return manifest.to_string();
    };
    let (head, tail) = manifest.split_at(split);
    let (mut out, has_top) = rewrite_base_urls(head, &base, port, sid, true);
    if !has_top {
        if let Some(top) = base
            .join("./")
            .ok()
            .and_then(|u| build_dash_base(port, sid, &u))
        {
            out.push_str("<BaseURL>");
            out.push_str(&top);
            out.push_str("</BaseURL>");
        }
    }
    out.push_str(&rewrite_base_urls(tail, &base, port, sid, false).0);
    out
}

/// Reads until the end of the request headers, however many packets that takes.
async fn read_request_head(stream: &mut TcpStream) -> Option<String> {
    let mut data = Vec::new();
    let mut chunk = [0u8; 4096];
    while !data.windows(4).any(|w| w == b"\r\n\r\n") {
        if data.len() > 64 * 1024 {
            return None;
        }
        let n = tokio::time::timeout(Duration::from_secs(10), stream.read(&mut chunk))
            .await
            .ok()?
            .ok()?;
        if n == 0 {
            return None;
        }
        data.extend_from_slice(&chunk[..n]);
    }
    Some(String::from_utf8_lossy(&data).into_owned())
}

/// `/p/{sid}/{url}` is a single resource, `/d/{sid}/{dir}/{rest}` a DASH segment.
fn parse_target(path: &str) -> Option<(&str, String)> {
    if let Some(rest) = path.strip_prefix("/p/") {
        let (sid, encoded) = rest.split_once('/')?;
        let url = String::from_utf8(URL_SAFE_NO_PAD.decode(encoded).ok()?).ok()?;
        return Some((sid, url));
    }
    let rest = path.strip_prefix("/d/")?;
    let (sid, rest) = rest.split_once('/')?;
    let (encoded, tail) = rest.split_once('/')?;
    let dir = String::from_utf8(URL_SAFE_NO_PAD.decode(encoded).ok()?).ok()?;
    let url = if tail.is_empty() {
        dir
    } else {
        Url::parse(&dir).ok()?.join(tail).ok()?.to_string()
    };
    Some((sid, url))
}

fn header_text(resp: &reqwest::Response, name: reqwest::header::HeaderName) -> Option<String> {
    resp.headers()
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
}

async fn handle_connection(
    mut stream: TcpStream,
    port: u16,
    sessions: Arc<RwLock<HashMap<String, ProxySession>>>,
    client: reqwest::Client,
) -> Result<(), ()> {
    let Some(req_str) = read_request_head(&mut stream).await else {
        return Ok(());
    };
    let mut parts = req_str.lines().next().unwrap_or("").split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");

    if method != "GET" && method != "HEAD" {
        write_error(&mut stream, 405, "Method Not Allowed").await;
        return Ok(());
    }
    let Some((sid, target_url)) = parse_target(path) else {
        write_error(&mut stream, 400, "Bad Request").await;
        return Ok(());
    };
    if !target_url.starts_with("http://") && !target_url.starts_with("https://") {
        write_error(&mut stream, 400, "Unsupported Scheme").await;
        return Ok(());
    }

    let Some(session) = sessions.read().ok().and_then(|map| map.get(sid).cloned()) else {
        write_error(&mut stream, 403, "Unknown Session").await;
        return Ok(());
    };
    if let Ok(mut used) = session.last_used.lock() {
        *used = std::time::Instant::now();
    }

    let is_https = target_url.starts_with("https://");
    let mut req = if method == "HEAD" {
        client.head(&target_url)
    } else {
        client.get(&target_url)
    };
    for (k, v) in &session.headers {
        if !is_https && is_sensitive_auth_header(k) {
            log::warn!("Blocked sending {k} header over non-HTTPS stream URL");
            continue;
        }
        req = req.header(k.as_str(), v.as_str());
    }
    let range = req_str.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("range").then(|| value.trim())
    });
    if let Some(range) = range {
        req = req.header("Range", range);
    }

    let Ok(Ok(mut resp)) = tokio::time::timeout(Duration::from_secs(20), req.send()).await else {
        write_error(&mut stream, 502, "Upstream Error").await;
        return Ok(());
    };
    let status = resp.status();
    let content_type = header_text(&resp, reqwest::header::CONTENT_TYPE)
        .unwrap_or_else(|| "application/octet-stream".to_string());
    let content_range = header_text(&resp, reqwest::header::CONTENT_RANGE);
    // After redirects, relative links belong to the final address.
    let final_url = resp.url().to_string();
    let url_path = resp.url().path().to_ascii_lowercase();
    let length = resp.content_length();

    let lower_type = content_type.to_ascii_lowercase();
    let is_hls = lower_type.contains("mpegurl") || url_path.ends_with(".m3u8");
    let is_dash = lower_type.contains("dash+xml") || url_path.ends_with(".mpd");
    let decryptor = session
        .decryptor
        .as_ref()
        .filter(|_| !url_path.ends_with(".ts"));

    let mut header = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {content_type}\r\nConnection: close\r\n",
        status.as_u16(),
        status.canonical_reason().unwrap_or("OK")
    );
    if let Some(cr) = &content_range {
        header.push_str(&format!("Content-Range: {cr}\r\n"));
    }

    if is_hls || is_dash || decryptor.is_some() {
        let Ok(Ok(bytes)) = tokio::time::timeout(Duration::from_secs(30), resp.bytes()).await
        else {
            write_error(&mut stream, 502, "Read Error").await;
            return Ok(());
        };
        let body = if is_hls {
            let text = String::from_utf8_lossy(&bytes);
            rewrite_hls_manifest(&text, &final_url, port, sid).into_bytes()
        } else if is_dash {
            let text = String::from_utf8_lossy(&bytes);
            rewrite_mpd(&text, &final_url, port, sid).into_bytes()
        } else if let Some(dec_lock) = decryptor {
            if has_top_level_box(&bytes, b"moov") {
                match dec_lock.write() {
                    Ok(mut dec) => dec.process_init_segment(&bytes),
                    Err(_) => bytes.to_vec(),
                }
            } else if has_top_level_box(&bytes, b"moof") {
                match dec_lock.read() {
                    Ok(dec) => dec.decrypt_media_segment(&bytes),
                    Err(_) => bytes.to_vec(),
                }
            } else {
                bytes.to_vec()
            }
        } else {
            bytes.to_vec()
        };
        header.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
        let _ = stream.write_all(header.as_bytes()).await;
        if method != "HEAD" {
            let _ = stream.write_all(&body).await;
        }
        return Ok(());
    }

    if let Some(len) = length {
        header.push_str(&format!("Content-Length: {len}\r\n"));
    }
    header.push_str("\r\n");
    if stream.write_all(header.as_bytes()).await.is_err() || method == "HEAD" {
        return Ok(());
    }
    // Pass the body through as it arrives, so endless .ts streams work.
    while let Ok(Ok(Some(chunk))) =
        tokio::time::timeout(Duration::from_secs(30), resp.chunk()).await
    {
        if stream.write_all(&chunk).await.is_err() {
            break;
        }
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
        let out = rewrite_hls_manifest(
            m3u8,
            "https://cdn.example.com/live/index.m3u8",
            18080,
            "abc",
        );
        let expected_key = build_proxy_url(18080, "abc", "https://cdn.example.com/live/key.bin");
        let expected_seg = build_proxy_url(18080, "abc", "https://cdn.example.com/live/seg01.ts");
        assert!(out.contains(&expected_key));
        assert!(out.contains(&expected_seg));
    }

    #[test]
    fn routes_dash_segments_through_proxy() {
        let mpd = "<MPD><Period></Period></MPD>";
        let out = rewrite_mpd(mpd, "https://cdn.example.com/live/a.mpd", 18080, "abc");
        let dir = URL_SAFE_NO_PAD.encode("https://cdn.example.com/live/");
        assert!(out.contains(&format!("/d/abc/{dir}/</BaseURL><Period>")));
        let path = format!("/d/abc/{dir}/video/1.m4s");
        let (sid, url) = parse_target(&path).expect("dash target");
        assert_eq!(sid, "abc");
        assert_eq!(url, "https://cdn.example.com/live/video/1.m4s");
    }

    #[test]
    fn detects_sensitive_auth_headers() {
        assert!(is_sensitive_auth_header("Cookie"));
        assert!(is_sensitive_auth_header("authorization"));
        assert!(!is_sensitive_auth_header("Referer"));
    }
}
