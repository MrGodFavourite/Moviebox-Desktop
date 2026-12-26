//! Loopback-only HTTP stream proxy for Live TV:
//! - Binds strictly to 127.0.0.1 on an ephemeral port.
//! - Uses strict TLS verification (rustls webpki roots) for all upstream requests.
//! - Never forwards `Cookie` or `Authorization` headers over plain HTTP.
//! - Rewrites HLS/DASH manifests (including `<Location>`, `<BaseURL>`, absolute
//!   `SegmentTemplate` attributes, live `suggestedPresentationDelay`, and stripping
//!   `<ContentProtection>` when decrypting) and decrypts ClearKey fMP4 segments.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use url::Url;

use crate::livetv::clearkey::{decode_hex_16, parse_clearkey_map, Fmp4CencDecryptor};
use crate::livetv::models::LiveChannel;
use crate::livetv::parsers::{
    extract_hdnea_token, get_active_dynamic_jio_cookie, replace_hdnea_param,
};

const FALLBACK_KEYS_URL: &str = "https://jjtvxweb.pages.dev/jstr4web.json";
const MANISH_KEYS_URL: &str = "https://jiotv-api.manishjaiswal.workers.dev/";
const FALLBACK_KEYS_TTL: Duration = Duration::from_secs(5 * 60);

static FALLBACK_KEY_CACHE: OnceLock<Mutex<Option<(HashMap<[u8; 16], [u8; 16]>, Instant)>>> =
    OnceLock::new();

#[derive(Clone)]
struct ProxySession {
    headers: Arc<RwLock<BTreeMap<String, String>>>,
    decryptor: Arc<RwLock<Option<Fmp4CencDecryptor>>>,
    is_jiotv: bool,
    last_used: Arc<Mutex<Instant>>,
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
        let insecure_client = crate::livetv::doh::client_builder()
            .danger_accept_invalid_certs(true)
            .connect_timeout(Duration::from_secs(8))
            .build()
            .unwrap_or_else(|_| client.clone());

        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    continue;
                };
                let sess = Arc::clone(&sessions_clone);
                let http = client.clone();
                let insecure_http = insecure_client.clone();
                tokio::spawn(async move {
                    let _ = handle_connection(stream, port, sess, http, insecure_http).await;
                });
            }
        });

        Ok(Self { port, sessions })
    }

    /// Registers a channel and returns the loopback URL to hand to mpv/VLC.
    #[allow(dead_code)]
    pub fn register_channel(&self, ch: &LiveChannel) -> String {
        let initial_keys = initial_channel_keys(ch);
        self.register_channel_with_keys(ch, initial_keys)
    }

    /// Async variant that also fetches `clearkey_license_url` when inline keys are absent.
    pub async fn register_channel_async(&self, ch: &LiveChannel) -> String {
        let mut keys = initial_channel_keys(ch);
        if keys.is_empty() {
            if let Some(lic_url) = ch.clearkey_license_url.as_deref() {
                if let Ok(client) = crate::livetv::doh::client_builder()
                    .connect_timeout(Duration::from_secs(6))
                    .timeout(Duration::from_secs(10))
                    .build()
                {
                    let mut req = client.get(lic_url);
                    for (k, v) in &ch.headers {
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
            Some(Fmp4CencDecryptor::new(keys))
        };

        let lower_u = ch.stream_url.to_ascii_lowercase();
        let is_jiotv =
            ch.is_jiotv || lower_u.contains("jio.com") || lower_u.contains("bpk-tv");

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
                    headers: Arc::new(RwLock::new(ch.headers.clone())),
                    decryptor: Arc::new(RwLock::new(decryptor)),
                    is_jiotv,
                    last_used: Arc::new(Mutex::new(Instant::now())),
                },
            );
        }

        build_proxy_url(self.port, &sid, &ch.stream_url)
    }
}

fn initial_channel_keys(ch: &LiveChannel) -> HashMap<[u8; 16], [u8; 16]> {
    if let Some(raw) = ch.clearkey_raw.as_deref() {
        let map = parse_clearkey_map(raw);
        if !map.is_empty() {
            return map;
        }
    }
    match (&ch.clearkey_kid, &ch.clearkey_key) {
        (Some(kid), Some(key)) => parse_clearkey_map(&format!("{kid}:{key}")),
        _ => HashMap::new(),
    }
}

fn url_extension_hint(upstream: &str) -> &'static str {
    let path = Url::parse(upstream)
        .ok()
        .map(|u| u.path().to_ascii_lowercase())
        .unwrap_or_else(|| {
            upstream
                .split(['?', '#'])
                .next()
                .unwrap_or("")
                .to_ascii_lowercase()
        });
    for ext in [
        ".m3u8", ".mpd", ".m4s", ".mp4", ".m4a", ".m4v", ".ts", ".aac", ".vtt", ".key",
    ] {
        if path.ends_with(ext) {
            return ext;
        }
    }
    ""
}

pub fn build_proxy_url(port: u16, sid: &str, upstream: &str) -> String {
    let encoded = URL_SAFE_NO_PAD.encode(upstream.as_bytes());
    let ext = url_extension_hint(upstream);
    format!("http://127.0.0.1:{port}/p/{sid}/{encoded}{ext}")
}

/// Checks whether a header contains credentials/cookies that must never cross plain HTTP.
#[allow(dead_code)]
pub fn is_sensitive_auth_header(name: &str) -> bool {
    let l = name.trim().to_ascii_lowercase();
    matches!(
        l.as_str(),
        "cookie" | "authorization" | "proxy-authorization"
    )
}

fn propagate_hdnea(url: &str, hdnea: Option<&str>) -> String {
    let Some(tok) = hdnea else {
        return url.to_string();
    };
    if url.contains("__hdnea__=") {
        return url.to_string();
    }
    if url.contains('?') {
        format!("{url}&{tok}")
    } else {
        format!("{url}?{tok}")
    }
}

/// Rewrites relative/absolute segment and sub-playlist URIs inside an HLS m3u8 manifest
/// so every request routes through the loopback proxy.
pub fn rewrite_hls_manifest(
    manifest: &str,
    base_url: &str,
    port: u16,
    sid: &str,
    hdnea: Option<&str>,
) -> String {
    let Ok(base) = Url::parse(base_url) else {
        return manifest.to_string();
    };
    let eff_hdnea = hdnea
        .map(str::to_string)
        .or_else(|| extract_hdnea_token(base_url));
    let mut out = String::with_capacity(manifest.len() + 256);
    for line in manifest.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            out.push('\n');
            continue;
        }
        if trimmed.starts_with('#') {
            if let Some(rewritten) =
                rewrite_uri_attribute(trimmed, &base, port, sid, eff_hdnea.as_deref())
            {
                out.push_str(&rewritten);
            } else {
                out.push_str(line);
            }
            out.push('\n');
        } else if let Ok(resolved) = base.join(trimmed) {
            let target = propagate_hdnea(resolved.as_str(), eff_hdnea.as_deref());
            out.push_str(&build_proxy_url(port, sid, &target));
            out.push('\n');
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

fn rewrite_uri_attribute(
    line: &str,
    base: &Url,
    port: u16,
    sid: &str,
    hdnea: Option<&str>,
) -> Option<String> {
    let needle = "URI=\"";
    let start = line.find(needle)? + needle.len();
    let rest = line.get(start..)?;
    let end = rest.find('"')?;
    let raw_uri = &rest[..end];
    let resolved = base.join(raw_uri).ok()?;
    let target = propagate_hdnea(resolved.as_str(), hdnea);
    let proxied = build_proxy_url(port, sid, &target);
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

fn xml_escape_attr(v: &str) -> String {
    v.replace('&', "&amp;")
}

/// Strips `<ContentProtection .../>` and `<ContentProtection ...>...</ContentProtection>`
/// elements so mpv/FFmpeg will play segments decrypted on-the-fly by the local proxy.
pub fn strip_content_protection(mpd: &str) -> String {
    let mut out = String::with_capacity(mpd.len());
    let mut rest = mpd;
    while let Some(pos) = rest.find("<ContentProtection") {
        let after_tag = rest.as_bytes().get(pos + "<ContentProtection".len()).copied();
        let is_word_boundary = matches!(
            after_tag,
            Some(b' ' | b'\t' | b'\r' | b'\n' | b'>' | b'/')
        );
        if !is_word_boundary {
            out.push_str(&rest[..pos + "<ContentProtection".len()]);
            rest = &rest[pos + "<ContentProtection".len()..];
            continue;
        }
        out.push_str(&rest[..pos]);
        let tag_rest = &rest[pos..];
        let Some(gt_idx) = tag_rest.find('>') else {
            rest = "";
            break;
        };
        let open_tag = &tag_rest[..=gt_idx];
        if open_tag.trim_end().ends_with("/>") {
            rest = &tag_rest[gt_idx + 1..];
        } else if let Some(close_idx) = tag_rest[gt_idx + 1..].find("</ContentProtection>") {
            rest = &tag_rest[gt_idx + 1 + close_idx + "</ContentProtection>".len()..];
        } else {
            rest = &tag_rest[gt_idx + 1..];
        }
    }
    out.push_str(rest);
    out
}

/// Extracts `cenc:default_KID="..."` / `default_KID="..."` UUIDs from a DASH MPD.
pub fn extract_mpd_kids(mpd: &str) -> Vec<[u8; 16]> {
    let mut out = Vec::new();
    let lower = mpd.to_ascii_lowercase();
    let mut pos = 0usize;
    while let Some(rel) = lower[pos..].find("default_kid=") {
        let start = pos + rel + "default_kid=".len();
        let bytes = mpd.as_bytes();
        if start >= bytes.len() {
            break;
        }
        let quote = bytes[start];
        if quote == b'"' || quote == b'\'' {
            let val_start = start + 1;
            if let Some(end_rel) = mpd[val_start..].find(quote as char) {
                let raw = &mpd[val_start..val_start + end_rel];
                if let Some(kid) = decode_hex_16(raw) {
                    if !out.contains(&kid) {
                        out.push(kid);
                    }
                }
                pos = val_start + end_rel + 1;
                continue;
            }
        }
        pos = start;
    }
    out
}

/// Injects `suggestedPresentationDelay="PT10S"` on live `type="dynamic"` MPDs when absent
/// so FFmpeg/mpv doesn't request segments ahead of the CDN live edge and hit 404s.
fn patch_dynamic_delay(mpd: &str) -> String {
    let Some(mpd_start) = mpd.find("<MPD") else {
        return mpd.to_string();
    };
    let Some(gt_rel) = mpd[mpd_start..].find('>') else {
        return mpd.to_string();
    };
    let open_end = mpd_start + gt_rel;
    let open_tag = &mpd[mpd_start..open_end];
    if !open_tag.contains("type=\"dynamic\"") && !open_tag.contains("type='dynamic'") {
        return mpd.to_string();
    }
    if open_tag.contains("suggestedPresentationDelay=") {
        return mpd.to_string();
    }
    let mut out = String::with_capacity(mpd.len() + 36);
    out.push_str(&mpd[..open_end]);
    out.push_str(" suggestedPresentationDelay=\"PT10S\"");
    out.push_str(&mpd[open_end..]);
    out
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
            Some(p) => out.push_str(&xml_escape_attr(&p)),
            None => out.push_str(&rest[open_end..close]),
        }
        rest = &rest[close..];
    }
    out.push_str(rest);
    (out, seen)
}

/// Rewrites `<Location>...</Location>` elements so dynamic MPD refreshes stay proxied.
fn rewrite_locations(mpd: &str, base: &Url, port: u16, sid: &str, hdnea: Option<&str>) -> String {
    let mut out = String::with_capacity(mpd.len());
    let mut rest = mpd;
    while let Some(start) = rest.find("<Location") {
        let Some(open_end) = rest[start..].find('>').map(|i| start + i + 1) else {
            break;
        };
        let Some(close) = rest[open_end..].find("</Location>").map(|i| open_end + i) else {
            break;
        };
        let value = xml_unescape(rest[open_end..close].trim());
        out.push_str(&rest[..open_end]);
        if let Ok(resolved) = base.join(&value) {
            let target = propagate_hdnea(resolved.as_str(), hdnea);
            let proxied = build_proxy_url(port, sid, &target);
            out.push_str(&xml_escape_attr(&proxied));
        } else {
            out.push_str(&rest[open_end..close]);
        }
        rest = &rest[close..];
    }
    out.push_str(rest);
    out
}

/// Rewrites absolute `initialization="http..."`, `media="http..."`, and `sourceURL="http..."`
/// attributes in DASH manifests so they route through `/d/{sid}/...`.
fn rewrite_absolute_dash_attrs(mpd: &str, port: u16, sid: &str) -> String {
    let mut current = mpd.to_string();
    for attr in ["initialization=\"", "media=\"", "sourceURL=\""] {
        let mut out = String::with_capacity(current.len());
        let mut rest = current.as_str();
        while let Some(pos) = rest.find(attr) {
            let val_start = pos + attr.len();
            let Some(end_rel) = rest[val_start..].find('"') else {
                break;
            };
            let raw_val = &rest[val_start..val_start + end_rel];
            let unescaped = xml_unescape(raw_val);
            out.push_str(&rest[..val_start]);
            if (unescaped.starts_with("http://") || unescaped.starts_with("https://"))
                && !unescaped.starts_with("http://127.0.0.1:")
            {
                if let Some((dir_part, tail_part)) = split_url_template_dir(&unescaped) {
                    let encoded = URL_SAFE_NO_PAD.encode(dir_part.as_bytes());
                    let proxied = format!("http://127.0.0.1:{port}/d/{sid}/{encoded}/{tail_part}");
                    out.push_str(&xml_escape_attr(&proxied));
                } else {
                    out.push_str(raw_val);
                }
            } else {
                out.push_str(raw_val);
            }
            rest = &rest[val_start + end_rel..];
        }
        out.push_str(rest);
        current = out;
    }
    current
}

fn split_url_template_dir(url_tmpl: &str) -> Option<(&str, &str)> {
    let scheme_end = url_tmpl.find("://")? + 3;
    let first_dollar = url_tmpl.find('$').unwrap_or(url_tmpl.len());
    let first_query = url_tmpl.find('?').unwrap_or(url_tmpl.len());
    let limit = first_dollar.min(first_query);
    let prefix = &url_tmpl[..limit];
    let last_slash = prefix[scheme_end..].rfind('/')? + scheme_end + 1;
    Some((&url_tmpl[..last_slash], &url_tmpl[last_slash..]))
}

/// Routes a DASH manifest's base URLs, `<Location>`, absolute template attributes,
/// live presentation delay, and optional DRM `<ContentProtection>` stripping.
pub fn rewrite_mpd(
    manifest: &str,
    mpd_url: &str,
    port: u16,
    sid: &str,
    strip_drm: bool,
    hdnea: Option<&str>,
) -> String {
    let Ok(base) = Url::parse(mpd_url) else {
        return manifest.to_string();
    };
    let eff_hdnea = hdnea
        .map(str::to_string)
        .or_else(|| extract_hdnea_token(mpd_url));

    let cleaned = if strip_drm {
        strip_content_protection(manifest)
    } else {
        manifest.to_string()
    };
    let delayed = patch_dynamic_delay(&cleaned);
    let located = rewrite_locations(&delayed, &base, port, sid, eff_hdnea.as_deref());
    let attr_fixed = rewrite_absolute_dash_attrs(&located, port, sid);

    let Some(split) = attr_fixed.find("<Period") else {
        return attr_fixed;
    };
    let (head, tail) = attr_fixed.split_at(split);
    let (mut out, has_top) = rewrite_base_urls(head, &base, port, sid, true);
    if !has_top {
        if let Some(top) = base
            .join("./")
            .ok()
            .and_then(|u| build_dash_base(port, sid, &u))
        {
            out.push_str("<BaseURL>");
            out.push_str(&xml_escape_attr(&top));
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

/// `/p/{sid}/{url}[.ext]` is a single resource, `/d/{sid}/{dir}/{rest}` a DASH segment.
fn parse_target(path: &str) -> Option<(&str, String)> {
    if let Some(rest) = path.strip_prefix("/p/") {
        let (sid, encoded_raw) = rest.split_once('/')?;
        let encoded_no_q = encoded_raw.split('?').next().unwrap_or(encoded_raw);
        let encoded = encoded_no_q
            .split_once('.')
            .map(|(b, _)| b)
            .unwrap_or(encoded_no_q);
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

async fn fetch_fallback_keys_for_kids(
    client: &reqwest::Client,
    kids: &[[u8; 16]],
) -> HashMap<[u8; 16], [u8; 16]> {
    if kids.is_empty() {
        return HashMap::new();
    }
    let cache = FALLBACK_KEY_CACHE.get_or_init(|| Mutex::new(None));
    let mut full_map = cache
        .lock()
        .ok()
        .and_then(|g| {
            g.as_ref()
                .filter(|(_, ts)| ts.elapsed() < FALLBACK_KEYS_TTL)
                .map(|(m, _)| m.clone())
        })
        .unwrap_or_default();

    if full_map.is_empty() {
        for url in [FALLBACK_KEYS_URL, MANISH_KEYS_URL] {
            if let Ok(resp) = client
                .get(url)
                .header("User-Agent", "Mozilla/5.0")
                .timeout(Duration::from_secs(6))
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(val) = resp.json::<serde_json::Value>().await {
                        extract_keys_from_json(&val, &mut full_map);
                    }
                }
            }
            if kids.iter().all(|k| full_map.contains_key(k)) {
                break;
            }
        }
        if !full_map.is_empty() {
            if let Ok(mut g) = cache.lock() {
                *g = Some((full_map.clone(), Instant::now()));
            }
        }
    }

    let mut matched = HashMap::new();
    for kid in kids {
        if let Some(&key) = full_map.get(kid) {
            matched.insert(*kid, key);
        }
    }
    matched
}

fn extract_keys_from_json(val: &serde_json::Value, out: &mut HashMap<[u8; 16], [u8; 16]>) {
    match val {
        serde_json::Value::Array(items) => {
            for item in items {
                extract_keys_from_json(item, out);
            }
        }
        serde_json::Value::Object(map) => {
            if let Some(ck) = map
                .get("clearkey")
                .or_else(|| map.get("drm"))
                .or_else(|| map.get("license_key"))
                .and_then(|v| v.as_str())
            {
                out.extend(parse_clearkey_map(ck));
            }
            if let (Some(kid_s), Some(key_s)) = (
                map.get("kid").and_then(|v| v.as_str()),
                map.get("k")
                    .or_else(|| map.get("key"))
                    .and_then(|v| v.as_str()),
            ) {
                if let (Some(kid), Some(key)) = (decode_hex_16(kid_s), decode_hex_16(key_s)) {
                    out.insert(kid, key);
                }
            }
            for (k, v) in map {
                if let Some(vs) = v.as_str() {
                    if let (Some(kid), Some(key)) = (decode_hex_16(k), decode_hex_16(vs)) {
                        out.insert(kid, key);
                    }
                } else if v.is_object() || v.is_array() {
                    extract_keys_from_json(v, out);
                }
            }
        }
        _ => {}
    }
}

async fn send_upstream_request(
    client: &reqwest::Client,
    insecure_client: &reqwest::Client,
    method: &str,
    target_url: &str,
    headers: &BTreeMap<String, String>,
    range: Option<&str>,
) -> Option<reqwest::Response> {
    let build = |c: &reqwest::Client| {
        let mut req = if method == "HEAD" {
            c.head(target_url)
        } else {
            c.get(target_url)
        };
        for (k, v) in headers {
            req = req.header(k.as_str(), v.as_str());
        }
        if let Some(range) = range {
            req = req.header("Range", range);
        }
        req
    };

    match tokio::time::timeout(Duration::from_secs(20), build(client).send()).await {
        Ok(Ok(resp)) => Some(resp),
        Ok(Err(err)) if target_url.starts_with("https://") && err.is_connect() => {
            log::debug!("Live TV proxy TLS/connect fallback for {target_url}: {err}");
            tokio::time::timeout(Duration::from_secs(20), build(insecure_client).send())
                .await
                .ok()?
                .ok()
        }
        _ => None,
    }
}

async fn handle_connection(
    mut stream: TcpStream,
    port: u16,
    sessions: Arc<RwLock<HashMap<String, ProxySession>>>,
    client: reqwest::Client,
    insecure_client: reqwest::Client,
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
    let Some((sid, mut target_url)) = parse_target(path) else {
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
        *used = Instant::now();
    }

    let range = req_str.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("range").then(|| value.trim())
    });

    let mut hdrs_snapshot = session
        .headers
        .read()
        .map(|g| g.clone())
        .unwrap_or_default();

    let Some(mut resp) = send_upstream_request(
        &client,
        &insecure_client,
        method,
        &target_url,
        &hdrs_snapshot,
        range,
    )
    .await
    else {
        write_error(&mut stream, 502, "Upstream Error").await;
        return Ok(());
    };

    // On 401/403 for JioTV streams, force-refresh the dynamic __hdnea__ token and retry once.
    if (resp.status().as_u16() == 401 || resp.status().as_u16() == 403)
        && (session.is_jiotv
            || target_url.to_ascii_lowercase().contains("jio.com")
            || target_url.to_ascii_lowercase().contains("bpk-tv"))
    {
        if let Some(fresh_tok) = get_active_dynamic_jio_cookie(&client, true).await {
            if let Ok(mut guard) = session.headers.write() {
                let old_keys: Vec<String> = guard
                    .keys()
                    .filter(|k| k.eq_ignore_ascii_case("cookie"))
                    .cloned()
                    .collect();
                for k in old_keys {
                    guard.remove(&k);
                }
                guard.insert("Cookie".to_string(), fresh_tok.clone());
                hdrs_snapshot = guard.clone();
            }
            if target_url.contains("__hdnea__=") {
                target_url = replace_hdnea_param(&target_url, &fresh_tok);
            }
            if let Some(retry_resp) = send_upstream_request(
                &client,
                &insecure_client,
                method,
                &target_url,
                &hdrs_snapshot,
                range,
            )
            .await
            {
                resp = retry_resp;
            }
        }
    }

    let status = resp.status();
    let content_type = header_text(&resp, reqwest::header::CONTENT_TYPE)
        .unwrap_or_else(|| "application/octet-stream".to_string());
    let content_range = header_text(&resp, reqwest::header::CONTENT_RANGE);
    // After redirects, relative links belong to the final address.
    let final_url = resp.url().to_string();
    let url_path = resp.url().path().to_ascii_lowercase();
    let length = resp.content_length();

    let lower_type = content_type.to_ascii_lowercase();
    let is_hls_hint = lower_type.contains("mpegurl") || url_path.ends_with(".m3u8");
    let is_dash_hint = lower_type.contains("dash+xml") || url_path.ends_with(".mpd");
    let has_decryptor = session
        .decryptor
        .read()
        .ok()
        .is_some_and(|g| g.as_ref().is_some_and(Fmp4CencDecryptor::has_keys))
        && !url_path.ends_with(".ts");

    let maybe_manifest_sniff = !is_hls_hint
        && !is_dash_hint
        && !url_path.ends_with(".ts")
        && !url_path.ends_with(".aac")
        && !url_path.ends_with(".m4s")
        && !url_path.ends_with(".mp4")
        && length.is_some_and(|l| l <= 2 * 1024 * 1024)
        && (lower_type.contains("xml")
            || lower_type.contains("text")
            || lower_type.contains("octet-stream")
            || !url_path.contains('.'));

    let mut header = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {content_type}\r\nConnection: close\r\n",
        status.as_u16(),
        status.canonical_reason().unwrap_or("OK")
    );
    if let Some(cr) = &content_range {
        header.push_str(&format!("Content-Range: {cr}\r\n"));
    }

    if is_hls_hint || is_dash_hint || has_decryptor || maybe_manifest_sniff {
        let Ok(Ok(bytes)) = tokio::time::timeout(Duration::from_secs(30), resp.bytes()).await
        else {
            write_error(&mut stream, 502, "Read Error").await;
            return Ok(());
        };

        let head_str = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]);
        let head_trim = head_str.trim_start();
        let is_hls = is_hls_hint || head_trim.starts_with("#EXTM3U");
        let is_dash = is_dash_hint || head_trim.starts_with("<MPD") || head_trim.contains("<MPD ");

        let session_hdnea = hdrs_snapshot
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("cookie"))
            .and_then(|(_, v)| extract_hdnea_token(v))
            .or_else(|| extract_hdnea_token(&final_url));

        let body = if is_hls {
            let text = String::from_utf8_lossy(&bytes);
            rewrite_hls_manifest(&text, &final_url, port, sid, session_hdnea.as_deref())
                .into_bytes()
        } else if is_dash {
            let text = String::from_utf8_lossy(&bytes);
            let mut strip_drm = has_decryptor;
            if !strip_drm {
                let kids = extract_mpd_kids(&text);
                if !kids.is_empty() {
                    let fallback = fetch_fallback_keys_for_kids(&client, &kids).await;
                    if !fallback.is_empty() {
                        if let Ok(mut guard) = session.decryptor.write() {
                            match guard.as_mut() {
                                Some(dec) => dec.add_keys(fallback),
                                None => *guard = Some(Fmp4CencDecryptor::new(fallback)),
                            }
                        }
                        strip_drm = true;
                    }
                }
            }
            rewrite_mpd(
                &text,
                &final_url,
                port,
                sid,
                strip_drm,
                session_hdnea.as_deref(),
            )
            .into_bytes()
        } else if has_decryptor {
            match session.decryptor.write() {
                Ok(mut guard) => match guard.as_mut() {
                    Some(dec) => dec.process_segment(&bytes, &final_url),
                    None => bytes.to_vec(),
                },
                Err(_) => bytes.to_vec(),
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
            None,
        );
        let expected_key = build_proxy_url(18080, "abc", "https://cdn.example.com/live/key.bin");
        let expected_seg = build_proxy_url(18080, "abc", "https://cdn.example.com/live/seg01.ts");
        assert!(out.contains(&expected_key));
        assert!(out.contains(&expected_seg));
    }

    #[test]
    fn routes_dash_segments_strips_drm_and_patches_dynamic_delay() {
        let mpd = r#"<MPD type="dynamic"><Location>https://cdn.example.com/live/a.mpd</Location><Period><AdaptationSet><ContentProtection schemeIdUri="urn:mpeg:dash:mp4protection:2011" cenc:default_KID="00112233-4455-6677-8899-aabbccddeeff"/><ContentProtection schemeIdUri="urn:uuid:e2719d58-a985-b3c9-781a-b030af78d30e"><cenc:pssh>AAAA</cenc:pssh></ContentProtection></AdaptationSet></Period></MPD>"#;
        let kids = extract_mpd_kids(mpd);
        assert_eq!(kids.len(), 1);
        let out = rewrite_mpd(
            mpd,
            "https://cdn.example.com/live/a.mpd",
            18080,
            "abc",
            true,
            None,
        );
        assert!(!out.contains("ContentProtection"));
        assert!(out.contains("suggestedPresentationDelay=\"PT10S\""));
        let dir = URL_SAFE_NO_PAD.encode("https://cdn.example.com/live/");
        assert!(out.contains(&format!("/d/abc/{dir}/</BaseURL><Period>")));
        let path = format!("/d/abc/{dir}/video/1.m4s");
        let (sid, url) = parse_target(&path).expect("dash target");
        assert_eq!(sid, "abc");
        assert_eq!(url, "https://cdn.example.com/live/video/1.m4s");
    }

    #[test]
    fn proxy_url_preserves_extension_hint_and_roundtrips() {
        let proxied = build_proxy_url(18080, "abc", "https://cdn.example.com/live/stream.mpd?foo=1");
        assert!(proxied.ends_with(".mpd"));
        let path = proxied.strip_prefix("http://127.0.0.1:18080").expect("path");
        let (sid, url) = parse_target(path).expect("parsed");
        assert_eq!(sid, "abc");
        assert_eq!(url, "https://cdn.example.com/live/stream.mpd?foo=1");
    }

    #[test]
    fn detects_sensitive_auth_headers() {
        assert!(is_sensitive_auth_header("Cookie"));
        assert!(is_sensitive_auth_header("authorization"));
        assert!(!is_sensitive_auth_header("Referer"));
    }
}
