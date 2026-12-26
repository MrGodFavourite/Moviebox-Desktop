//! On-demand LAN HTTP server for installing Stremio addons from a phone or browser.
//!
//! Security:
//! - Generates a fresh 128-bit CSPRNG one-time token per session.
//! - Rejects requests missing or failing constant-time token verification.
//! - Consumes the token on successful POST install and expires automatically after 10 minutes.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use moviebox_tui::providers::addons::models::InstalledAddon;
use moviebox_tui::providers::addons::AddonClient;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::UnboundedSender;

use crate::platform::detect_lan_ipv4;

const SERVER_TTL: Duration = Duration::from_secs(600);

/// Serializes read-modify-write access to `addons.json` across UI toggles and web installs.
pub static ADDONS_FILE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub struct AddonWebServerHandle {
    pub url: String,
    pub token_preview: String,
    stop: Arc<AtomicBool>,
}

impl AddonWebServerHandle {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

pub async fn start_addon_web_server(
    on_installed: UnboundedSender<String>,
) -> Result<AddonWebServerHandle, String> {
    let listener = TcpListener::bind("0.0.0.0:0")
        .await
        .map_err(|e| format!("Failed to start addon web server: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("Failed to read server port: {e}"))?
        .port();

    use rand::RngExt;
    let token = format!("{:032x}", rand::rng().random::<u128>());
    let token_preview: String = token.chars().take(8).collect();
    let lan_ip = detect_lan_ipv4();
    let url = format!("http://{lan_ip}:{port}/?token={token}");

    let stop = Arc::new(AtomicBool::new(false));
    let stop_flag = Arc::clone(&stop);
    let token_arc = Arc::new(token);
    let consumed = Arc::new(AtomicBool::new(false));
    let deadline = Instant::now() + SERVER_TTL;

    tokio::spawn(async move {
        while !stop_flag.load(Ordering::SeqCst)
            && !consumed.load(Ordering::SeqCst)
            && Instant::now() < deadline
        {
            let accept = tokio::time::timeout(Duration::from_secs(1), listener.accept()).await;
            let Ok(Ok((stream, _))) = accept else {
                continue;
            };
            let tok = Arc::clone(&token_arc);
            let used = Arc::clone(&consumed);
            let tx = on_installed.clone();
            tokio::spawn(async move {
                let _ = handle_client(stream, &tok, &used, tx).await;
            });
        }
    });

    Ok(AddonWebServerHandle {
        url,
        token_preview,
        stop,
    })
}

/// Constant-time string comparison to prevent timing side-channels on the one-time token.
pub fn constant_time_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

async fn handle_client(
    mut stream: TcpStream,
    expected_token: &str,
    consumed: &Arc<AtomicBool>,
    on_installed: UnboundedSender<String>,
) -> Result<(), ()> {
    let Some(req) = read_request(&mut stream).await else {
        return Ok(());
    };
    let first_line = req.lines().next().unwrap_or("");
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("/");

    if consumed.load(Ordering::SeqCst) {
        write_html(
            &mut stream,
            410,
            "<h1>Token Already Used</h1><p>Start a new phone session in MovieBox Desktop.</p>",
        )
        .await;
        return Ok(());
    }

    let query_token = target
        .split_once('?')
        .and_then(|(_, q)| {
            q.split('&').find_map(|kv| {
                let (k, v) = kv.split_once('=')?;
                (k == "token").then_some(v)
            })
        })
        .unwrap_or("");

    if method == "GET" {
        if !constant_time_eq(query_token, expected_token) {
            write_html(
                &mut stream,
                403,
                "<h1>403 Forbidden</h1><p>Valid one-time token required.</p>",
            )
            .await;
            return Ok(());
        }
        let page = format!(
            "<!doctype html><html><head><meta charset='utf-8'><meta name='viewport' content='width=device-width,initial-scale=1'>\
            <title>MovieBox Addon Installer</title>\
            <style>body{{background:#000;color:#fff;font-family:sans-serif;max-width:520px;margin:40px auto;padding:20px}}\
            input{{width:100%;padding:14px;border-radius:10px;border:1px solid #2a2a31;background:#141418;color:#fff;font-size:16px}}\
            button{{margin-top:14px;width:100%;padding:14px;border:0;border-radius:10px;background:#22d3ee;color:#000;font-weight:700;font-size:16px}}</style></head>\
            <body><h2>Add Stremio Addon</h2>\
            <form method='POST' action='/install'>\
            <input type='hidden' name='token' value='{expected_token}'>\
            <input name='url' placeholder='https://.../manifest.json' required>\
            <button type='submit'>Install Addon</button></form></body></html>"
        );
        write_html(&mut stream, 200, &page).await;
        return Ok(());
    }

    if method == "POST" && target.starts_with("/install") {
        let body = req.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or("");
        let mut form_token = String::new();
        let mut raw_url = String::new();
        for pair in body.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                let decoded = percent_encoding::percent_decode_str(&v.replace('+', " "))
                    .decode_utf8_lossy()
                    .trim()
                    .to_string();
                if k == "token" {
                    form_token = decoded;
                } else if k == "url" {
                    raw_url = decoded;
                }
            }
        }
        if !constant_time_eq(&form_token, expected_token) {
            write_html(
                &mut stream,
                403,
                "<h1>403 Forbidden</h1><p>Invalid or expired one-time token.</p>",
            )
            .await;
            return Ok(());
        }
        match install_addon_url(&raw_url).await {
            Ok(name) => {
                consumed.store(true, Ordering::SeqCst);
                let _ = on_installed.send(name.clone());
                write_html(
                    &mut stream,
                    200,
                    &format!(
                        "<h1>Installed</h1><p>Added <b>{}</b>. You can close this tab.</p>",
                        html_escape(&name)
                    ),
                )
                .await;
            }
            Err(err) => {
                write_html(
                    &mut stream,
                    400,
                    &format!(
                        "<h1>Install Failed</h1><p>{}</p>",
                        html_escape(&err.to_string())
                    ),
                )
                .await;
            }
        }
        return Ok(());
    }

    write_html(&mut stream, 404, "<h1>Not Found</h1>").await;
    Ok(())
}

/// Reads headers plus the full `Content-Length` body; phones often send them separately.
async fn read_request(stream: &mut TcpStream) -> Option<String> {
    let mut data = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        if let Some(end) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&data[..end]);
            let body_len = head
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().ok())
                        .flatten()
                })
                .unwrap_or(0);
            if data.len() >= end.saturating_add(4).saturating_add(body_len) {
                return Some(String::from_utf8_lossy(&data).into_owned());
            }
        }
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
}

fn html_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

pub async fn install_addon_url(raw_url: &str) -> Result<String, String> {
    let normalized = AddonClient::normalize_manifest_url(raw_url);
    if !normalized.starts_with("https://") && !normalized.starts_with("http://") {
        return Err("Manifest URL must start with https:// or http://".to_string());
    }
    let client = AddonClient::new();
    let manifest = client.fetch_manifest(&normalized).await?;
    let name = manifest.name.clone();
    let installed = InstalledAddon::from_manifest(normalized.clone(), &manifest);

    tokio::task::spawn_blocking(move || {
        let _guard = ADDONS_FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut list = moviebox_tui::config::load_addons();
        let key = normalized.trim().trim_end_matches('/').to_ascii_lowercase();
        list.retain(|a| {
            a.manifest_url
                .trim()
                .trim_end_matches('/')
                .to_ascii_lowercase()
                != key
        });
        list.push(installed);
        moviebox_tui::config::save_addons(&list);
    })
    .await
    .map_err(|e| format!("Failed to save addon: {e}"))?;

    Ok(name)
}

async fn write_html(stream: &mut TcpStream, code: u16, body: &str) {
    let status = match code {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        410 => "Gone",
        _ => "Not Found",
    };
    let resp = format!(
        "HTTP/1.1 {code} {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(resp.as_bytes()).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_time_eq_works() {
        assert!(constant_time_eq("abcdef1234", "abcdef1234"));
        assert!(!constant_time_eq("abcdef1234", "abcdef1235"));
        assert!(!constant_time_eq("short", "longer"));
    }
}
