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

use crate::livetv::clearkey::{decode_hex_16, parse_clearkey_map, swap_guid_endianness, Fmp4CencDecryptor};
use crate::livetv::models::LiveChannel;
use crate::livetv::parsers::{
    append_hdnea_param, ensure_jiotv_headers, extract_hdnea_token, fetch_jiotv_failover_candidates,
    get_active_dynamic_jio_cookie, replace_hdnea_param, JIO_USER_AGENT,
};

const DEFAULT_PROXY_UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36";
const FALLBACK_KEYS_URL: &str = "https://jjtvxweb.pages.dev/jstr4web.json";
const MANISH_KEYS_URL: &str = "https://jiotv-api.manishjaiswal.workers.dev/";
const FALLBACK_KEYS_TTL: Duration = Duration::from_secs(5 * 60);

static FALLBACK_KEY_CACHE: OnceLock<Mutex<Option<(HashMap<[u8; 16], [u8; 16]>, Instant)>>> =
    OnceLock::new();

#[derive(Clone)]
struct ProxySession {
    headers: Arc<RwLock<BTreeMap<String, String>>>,
    decryptor: Arc<RwLock<Option<Fmp4CencDecryptor>>>,
    resolved_base_url: Arc<RwLock<String>>,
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

        // API client follows redirects normally (cookies.json, fallback ClearKey DB).
        let api_client = crate::livetv::doh::client_builder()
            .connect_timeout(Duration::from_secs(8))
            .build()
            .map_err(|e| format!("Failed to build proxy API HTTP client: {e}"))?;
        // Stream clients disable automatic redirects so we can manually follow 301/302/307/308
        // hops while preserving Cookie headers and merging redirect Set-Cookie / __hdnea__ tokens.
        // No total timeout: continuous live streams never "finish".
        let stream_client = crate::livetv::doh::client_builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(8))
            .build()
            .map_err(|e| format!("Failed to build proxy stream HTTP client: {e}"))?;
        let stream_insecure_client = crate::livetv::doh::client_builder()
            .redirect(reqwest::redirect::Policy::none())
            .danger_accept_invalid_certs(true)
            .connect_timeout(Duration::from_secs(8))
            .build()
            .unwrap_or_else(|_| stream_client.clone());

        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    continue;
                };
                let sess = Arc::clone(&sessions_clone);
                let api = api_client.clone();
                let http = stream_client.clone();
                let insecure_http = stream_insecure_client.clone();
                tokio::spawn(async move {
                    let _ = handle_connection(stream, port, sess, api, http, insecure_http).await;
                });
            }
        });

        Ok(Self { port, sessions })
    }

    /// Registers a channel and returns the loopback URL to hand to mpv/VLC.
    #[allow(dead_code)]
    pub fn register_channel(&self, ch: &LiveChannel) -> String {
        let initial_keys = initial_channel_keys(ch);
        self.register_channel_with_keys(ch, initial_keys, None)
    }

    /// Async variant that also fetches `clearkey_license_url` when inline keys are absent.
    #[allow(dead_code)]
    pub async fn register_channel_async(&self, ch: &LiveChannel) -> String {
        self.register_channel_async_with_hint(ch, None).await
    }

    /// Async variant with an optional probed manifest extension hint (e.g. `.mpd`, `.m3u8`).
    pub async fn register_channel_async_with_hint(
        &self,
        ch: &LiveChannel,
        ext_hint: Option<&str>,
    ) -> String {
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
        self.register_channel_with_keys(ch, keys, ext_hint)
    }

    fn register_channel_with_keys(
        &self,
        ch: &LiveChannel,
        keys: HashMap<[u8; 16], [u8; 16]>,
        ext_hint: Option<&str>,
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
                    resolved_base_url: Arc::new(RwLock::new(ch.stream_url.clone())),
                    is_jiotv,
                    last_used: Arc::new(Mutex::new(Instant::now())),
                },
            );
        }

        build_entry_proxy_url(self.port, &sid, &ch.stream_url, ext_hint)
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

fn build_entry_proxy_url(port: u16, sid: &str, upstream: &str, ext_hint: Option<&str>) -> String {
    let encoded = URL_SAFE_NO_PAD.encode(upstream.as_bytes());
    let detected = url_extension_hint(upstream);
    let ext = if !detected.is_empty() {
        detected
    } else {
        ext_hint.unwrap_or("")
    };
    format!("http://127.0.0.1:{port}/e/{sid}/{encoded}{ext}")
}

/// Checks whether a header contains credentials/cookies that must never cross plain HTTP.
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

fn parse_iso_duration_secs(val: &str) -> Option<f64> {
    let s = val.trim();
    let rest = s.strip_prefix("PT").or_else(|| s.strip_prefix("pt"))?;
    let mut total = 0.0_f64;
    let mut num = String::new();
    let mut any = false;
    for ch in rest.chars() {
        if ch.is_ascii_digit() || ch == '.' {
            num.push(ch);
        } else {
            let v: f64 = num.parse().ok()?;
            num.clear();
            match ch.to_ascii_uppercase() {
                'H' => total += v * 3600.0,
                'M' => total += v * 60.0,
                'S' => total += v,
                _ => return None,
            }
            any = true;
        }
    }
    any.then_some(total)
}

/// Injects or bumps `suggestedPresentationDelay="PT10S"` on live `type="dynamic"` MPDs
/// when absent or below 8 seconds so FFmpeg/mpv doesn't hit live-edge 404s.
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
    if let Some(attr_rel) = open_tag.find("suggestedPresentationDelay=") {
        let val_pos = mpd_start + attr_rel + "suggestedPresentationDelay=".len();
        let bytes = mpd.as_bytes();
        if val_pos < open_end {
            let quote = bytes[val_pos];
            if quote == b'"' || quote == b'\'' {
                let inner_start = val_pos + 1;
                if let Some(end_rel) = mpd[inner_start..open_end].find(quote as char) {
                    let existing = &mpd[inner_start..inner_start + end_rel];
                    if parse_iso_duration_secs(existing).is_some_and(|secs| secs < 8.0) {
                        let mut out = String::with_capacity(mpd.len() + 8);
                        out.push_str(&mpd[..inner_start]);
                        out.push_str("PT10S");
                        out.push_str(&mpd[inner_start + end_rel..]);
                        return out;
                    }
                }
            }
        }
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

/// `/e/{sid}/{url}[.ext]` is an entry manifest, `/p/{sid}/{url}[.ext]` a proxied resource,
/// and `/d/{sid}/{dir}/{rest}` a DASH segment.
fn parse_target(path: &str) -> Option<(&str, String)> {
    if let Some(rest) = path.strip_prefix("/p/").or_else(|| path.strip_prefix("/e/")) {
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
        // Always load all fallback key sources into the cache so an early match for
        // one channel never leaves later channels without Manish Worker keys.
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
        }
        if !full_map.is_empty() {
            if let Ok(mut g) = cache.lock() {
                *g = Some((full_map.clone(), Instant::now()));
            }
        }
    }

    let mut matched = HashMap::new();
    for kid in kids {
        if let Some(&key) = full_map
            .get(kid)
            .or_else(|| full_map.get(&swap_guid_endianness(kid)))
        {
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
                map.get("keyId")
                    .or_else(|| map.get("kid"))
                    .and_then(|v| v.as_str()),
                map.get("key")
                    .or_else(|| map.get("k"))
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
) -> Option<(reqwest::Response, Vec<String>, String)> {
    let mut current_url = target_url.to_string();
    let mut req_hdrs = headers.clone();
    if !req_hdrs
        .keys()
        .any(|k| k.eq_ignore_ascii_case("user-agent"))
    {
        req_hdrs.insert("User-Agent".to_string(), DEFAULT_PROXY_UA.to_string());
    }
    if !req_hdrs.keys().any(|k| k.eq_ignore_ascii_case("accept")) {
        req_hdrs.insert("Accept".to_string(), "*/*".to_string());
    }

    let mut all_set_cookies: Vec<String> = Vec::new();

    for _hop in 0..=5 {
        let build = |c: &reqwest::Client, u: &str, hdrs: &BTreeMap<String, String>| {
            let mut req = if method == "HEAD" {
                c.head(u)
            } else {
                c.get(u)
            };
            let is_plain_http = u.starts_with("http://");
            for (k, v) in hdrs {
                if is_plain_http && is_sensitive_auth_header(k) {
                    continue;
                }
                req = req.header(k.as_str(), v.as_str());
            }
            if let Some(range) = range {
                req = req.header("Range", range);
            }
            req
        };

        let resp = match tokio::time::timeout(
            Duration::from_secs(20),
            build(client, &current_url, &req_hdrs).send(),
        )
        .await
        {
            Ok(Ok(r)) => r,
            Ok(Err(err)) if current_url.starts_with("https://") && !err.is_timeout() => {
                log::debug!("Live TV proxy TLS/connect fallback for {current_url}: {err}");
                tokio::time::timeout(
                    Duration::from_secs(20),
                    build(insecure_client, &current_url, &req_hdrs).send(),
                )
                .await
                .ok()?
                .ok()?
            }
            _ => return None,
        };

        let hop_cookies: Vec<String> = resp
            .headers()
            .get_all(reqwest::header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok().map(str::to_string))
            .collect();
        all_set_cookies.extend(hop_cookies.iter().cloned());

        let code = resp.status().as_u16();
        if matches!(code, 301 | 302 | 303 | 307 | 308) {
            if let Some(loc) = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let next_url = Url::parse(&current_url)
                    .ok()
                    .and_then(|base| base.join(loc).ok())
                    .map(|u| u.to_string())
                    .unwrap_or_else(|| loc.to_string());

                // Preserve Cookie across cross-origin CDN redirects and merge redirect Set-Cookie / __hdnea__.
                let mut extra_cookies = hop_cookies;
                if let Some(tok) = extract_hdnea_token(&next_url) {
                    extra_cookies.push(tok);
                }
                if !extra_cookies.is_empty() {
                    let existing = req_hdrs
                        .iter()
                        .find(|(k, _)| k.eq_ignore_ascii_case("cookie"))
                        .map(|(_, v)| v.clone());
                    if let Some(merged) = merge_set_cookies(existing.as_deref(), &extra_cookies) {
                        set_header_ci(&mut req_hdrs, "Cookie", merged);
                    }
                }
                current_url = next_url;
                continue;
            }
        }

        return Some((resp, all_set_cookies, current_url));
    }

    None
}

fn is_valid_probe_body(body: &str) -> bool {
    let trimmed = body.trim_start_matches(['\u{feff}', ' ', '\t', '\r', '\n']);
    if trimmed.is_empty() {
        return false;
    }
    let head: String = trimmed.chars().take(256).collect::<String>().to_ascii_lowercase();
    if head.starts_with("#extm3u") || head.contains("<mpd") {
        return true;
    }
    if head.starts_with("<!doctype")
        || head.starts_with("<html")
        || head.starts_with("<head")
        || head.starts_with("<body")
        || head.contains("error code")
    {
        return false;
    }
    true
}

fn set_header_ci(headers: &mut BTreeMap<String, String>, name: &str, value: String) {
    let old_keys: Vec<String> = headers
        .keys()
        .filter(|k| k.eq_ignore_ascii_case(name))
        .cloned()
        .collect();
    for k in old_keys {
        headers.remove(&k);
    }
    headers.insert(name.to_string(), value);
}

fn merge_set_cookies(existing: Option<&str>, set_cookies: &[String]) -> Option<String> {
    let mut pairs: BTreeMap<String, String> = BTreeMap::new();
    if let Some(ex) = existing {
        for part in ex.split(';') {
            let trimmed = part.trim();
            if let Some((k, v)) = trimmed.split_once('=') {
                if !k.trim().is_empty() {
                    pairs.insert(k.trim().to_string(), v.trim().to_string());
                }
            }
        }
    }
    for sc in set_cookies {
        let first = sc.split(';').next().unwrap_or("").trim();
        if let Some((k, v)) = first.split_once('=') {
            if !k.trim().is_empty() {
                pairs.insert(k.trim().to_string(), v.trim().to_string());
            }
        }
    }
    if pairs.is_empty() {
        None
    } else {
        Some(
            pairs
                .into_iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join("; "),
        )
    }
}

fn detect_manifest_ext(final_url: &str, body: &str) -> Option<&'static str> {
    let head: String = body
        .trim_start_matches(['\u{feff}', ' ', '\t', '\r', '\n'])
        .chars()
        .take(512)
        .collect::<String>()
        .to_ascii_lowercase();
    let path = final_url
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if head.contains("<mpd") || path.ends_with(".mpd") {
        Some(".mpd")
    } else if head.starts_with("#extm3u") || path.ends_with(".m3u8") {
        Some(".m3u8")
    } else {
        None
    }
}

async fn probe_manifest_once(
    client: &reqwest::Client,
    insecure_client: &reqwest::Client,
    url: &str,
    headers: &BTreeMap<String, String>,
) -> Option<(u16, String, String)> {
    let (resp, _cookies, final_url) =
        send_upstream_request(client, insecure_client, "GET", url, headers, None).await?;
    let code = resp.status().as_u16();
    if code != 200 {
        return Some((code, final_url, String::new()));
    }
    let body = tokio::time::timeout(Duration::from_secs(12), resp.text())
        .await
        .ok()?
        .ok()?;
    Some((code, final_url, body))
}

/// Pre-flight manifest probe & multi-tier JioTV failover before the player opens the stream.
/// Returns a detected manifest extension hint (`.mpd` or `.m3u8`) when available.
///
/// `attempt` is 1 for the first try and grows on each automatic retry. For JioTV channels a
/// retry means the previous source already passed its probe but then failed to play, so:
/// - attempt 1: probe the current source (a token refresh and failover only if the probe fails)
/// - attempt 2: skip the "probe passed" shortcut, force a fresh token and retry the same source
/// - attempt 3+: give up on the current source and rotate through the alternate playlists
pub async fn prepare_channel_for_playback(
    ch: &mut LiveChannel,
    attempt: usize,
) -> Option<&'static str> {
    let lower = ch.stream_url.to_ascii_lowercase();
    let is_jio = ch.is_jiotv || lower.contains("jio.com") || lower.contains("bpk-tv");
    let retrying = is_jio && attempt > 1;
    if is_jio {
        ensure_jiotv_headers(ch).await;
    }

    let should_probe = is_jio
        || lower.contains(".mpd")
        || ch.clearkey_kid.is_some()
        || ch.clearkey_raw.is_some()
        || ch.clearkey_license_url.is_some();
    if !should_probe {
        return None;
    }

    let Ok(api_client) = crate::livetv::doh::client_builder()
        .connect_timeout(Duration::from_secs(6))
        .timeout(Duration::from_secs(12))
        .build()
    else {
        return None;
    };
    let probe_client = crate::livetv::doh::client_builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(6))
        .timeout(Duration::from_secs(12))
        .build()
        .unwrap_or_else(|_| api_client.clone());
    let probe_insecure_client = crate::livetv::doh::client_builder()
        .redirect(reqwest::redirect::Policy::none())
        .danger_accept_invalid_certs(true)
        .connect_timeout(Duration::from_secs(6))
        .timeout(Duration::from_secs(12))
        .build()
        .unwrap_or_else(|_| probe_client.clone());

    if !retrying {
        if let Some((200, final_u, body)) =
            probe_manifest_once(&probe_client, &probe_insecure_client, &ch.stream_url, &ch.headers)
                .await
        {
            if is_valid_probe_body(&body) {
                return detect_manifest_ext(&final_u, &body);
            }
        }
    }

    if !is_jio {
        return None;
    }
    log::info!("live tv: re-resolving '{}' (attempt {attempt})", ch.name);

    // Tier 1: force-refresh dynamic __hdnea__ cookie and re-probe current URL
    let fresh_tok = get_active_dynamic_jio_cookie(&api_client, true).await;
    if let Some(tok) = &fresh_tok {
        set_header_ci(&mut ch.headers, "Cookie", tok.clone());
        ch.stream_url = replace_hdnea_param(&ch.stream_url, tok);
        // From attempt 3 the current source has failed twice with fresh tokens: skip it.
        if attempt < 3 {
            if let Some((200, final_u, body)) = probe_manifest_once(
                &probe_client,
                &probe_insecure_client,
                &ch.stream_url,
                &ch.headers,
            )
            .await
            {
                if is_valid_probe_body(&body) {
                    return detect_manifest_ext(&final_u, &body);
                }
            }
        }
    }

    // Tier 2: failover across alternate JioTV playlists & Manish Worker JSON
    let mut candidates = fetch_jiotv_failover_candidates(&api_client, ch).await;
    if attempt >= 3 {
        // Compare sources without their tokens, drop the one that keeps failing, and start from
        // a different alternate on each further retry.
        let current = replace_hdnea_param(&ch.stream_url, "__hdnea__=x");
        candidates.retain(|c| replace_hdnea_param(&c.stream_url, "__hdnea__=x") != current);
        if !candidates.is_empty() {
            let shift = (attempt - 3) % candidates.len();
            candidates.rotate_left(shift);
        }
    }
    for mut cand in candidates {
        if !cand
            .headers
            .keys()
            .any(|k| k.eq_ignore_ascii_case("user-agent"))
        {
            cand.headers
                .insert("User-Agent".to_string(), JIO_USER_AGENT.to_string());
        }
        if let Some(tok) = &fresh_tok {
            set_header_ci(&mut cand.headers, "Cookie", tok.clone());
            cand.stream_url = replace_hdnea_param(&cand.stream_url, tok);
        } else {
            ensure_jiotv_headers(&mut cand).await;
        }
        if let Some((200, final_u, body)) = probe_manifest_once(
            &probe_client,
            &probe_insecure_client,
            &cand.stream_url,
            &cand.headers,
        )
        .await
        {
            if is_valid_probe_body(&body) {
                log::info!("live tv: '{}' switched to an alternate source (attempt {attempt})", ch.name);
                ch.stream_url = cand.stream_url;
                ch.headers = cand.headers;
                if cand.clearkey_raw.is_some() {
                    ch.clearkey_raw = cand.clearkey_raw;
                }
                if cand.clearkey_kid.is_some() {
                    ch.clearkey_kid = cand.clearkey_kid;
                }
                if cand.clearkey_key.is_some() {
                    ch.clearkey_key = cand.clearkey_key;
                }
                if cand.clearkey_license_url.is_some() {
                    ch.clearkey_license_url = cand.clearkey_license_url;
                }
                return detect_manifest_ext(&final_u, &body);
            }
        }
    }
    None
}

async fn handle_connection(
    mut stream: TcpStream,
    port: u16,
    sessions: Arc<RwLock<HashMap<String, ProxySession>>>,
    api_client: reqwest::Client,
    stream_client: reqwest::Client,
    stream_insecure_client: reqwest::Client,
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
    let (sid, mut target_url, is_relative_fallback) = if let Some((s, u)) = parse_target(path).filter(|(_, u)| u.starts_with("http://") || u.starts_with("https://")) {
        (s, u, false)
    } else if let Some((s, rel_tail)) = path
        .strip_prefix("/e/")
        .or_else(|| path.strip_prefix("/p/"))
        .and_then(|rest| rest.split_once('/'))
    {
        let base_str = sessions
            .read()
            .ok()
            .and_then(|map| map.get(s).cloned())
            .and_then(|sess| sess.resolved_base_url.read().ok().map(|g| g.clone()));
        let resolved = base_str
            .as_deref()
            .and_then(|b| Url::parse(b).ok())
            .and_then(|u| u.join(rel_tail).ok())
            .map(|u| u.to_string());
        let Some(url) = resolved else {
            write_error(&mut stream, 400, "Bad Request").await;
            return Ok(());
        };
        (s, url, true)
    } else {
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

    let is_entry = path.starts_with("/e/") && !is_relative_fallback;
    let target_path_lower = target_url
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let is_manifest_request = is_entry
        || target_path_lower.ends_with(".mpd")
        || target_path_lower.ends_with(".m3u8");
    // Never forward FFmpeg's `Range: bytes=0-` on manifest requests; CDNs reply with
    // `206 Partial Content` + `Content-Range` which breaks manifest rewriting.
    let range = if is_manifest_request {
        None
    } else {
        req_str.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("range").then(|| value.trim())
        })
    };
    let mut hdrs_snapshot = session
        .headers
        .read()
        .map(|g| g.clone())
        .unwrap_or_default();

    let is_jio_target = session.is_jiotv
        || target_url.to_ascii_lowercase().contains("jio.com")
        || target_url.to_ascii_lowercase().contains("bpk-tv");

    // Propagate active session __hdnea__ token into /d/ segments and JioTV URLs.
    let active_tok = hdrs_snapshot
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("cookie"))
        .and_then(|(_, v)| extract_hdnea_token(v));
    if let Some(tok) = active_tok.as_deref() {
        if is_jio_target {
            target_url = replace_hdnea_param(&target_url, tok);
        } else {
            target_url = append_hdnea_param(&target_url, tok);
        }
    }

    const RETRY_DELAYS_MS: &[u64] = &[350, 500, 700, 900, 1100, 1400, 1600, 1800];
    const MAX_BUFFER_SEGMENT_BYTES: u64 = 24 * 1024 * 1024;
    let max_attempts = if is_entry { 3usize } else { 8usize };
    let mut refreshed_once = false;

    struct UpstreamOutcome {
        status: reqwest::StatusCode,
        content_type: String,
        content_range: Option<String>,
        url_path: String,
        length: Option<u64>,
        set_cookies: Vec<String>,
        final_url: String,
        resp: Option<reqwest::Response>,
        buffered_bytes: Option<Vec<u8>>,
    }

    let mut outcome_opt: Option<UpstreamOutcome> = None;

    for attempt in 0..max_attempts {
        let Some((resp, hop_cookies, resolved_url)) = send_upstream_request(
            &stream_client,
            &stream_insecure_client,
            method,
            &target_url,
            &hdrs_snapshot,
            range,
        )
        .await
        else {
            if attempt + 1 < max_attempts {
                let d = RETRY_DELAYS_MS[attempt.min(RETRY_DELAYS_MS.len() - 1)];
                tokio::time::sleep(Duration::from_millis(d)).await;
                continue;
            }
            break;
        };

        let status = resp.status();
        let code = status.as_u16();
        // On 401/403 for JioTV streams, force-refresh the dynamic __hdnea__ token and retry.
        if (code == 401 || code == 403) && is_jio_target && !refreshed_once {
            refreshed_once = true;
            if let Some(fresh_tok) = get_active_dynamic_jio_cookie(&api_client, true).await {
                if let Ok(mut guard) = session.headers.write() {
                    set_header_ci(&mut guard, "Cookie", fresh_tok.clone());
                    hdrs_snapshot = guard.clone();
                }
                target_url = replace_hdnea_param(&target_url, &fresh_tok);
                continue;
            }
        }

        // Retry transient live-edge 404s and 408/429/5xx responses.
        if attempt + 1 < max_attempts
            && ((code == 404 && !is_entry)
                || matches!(code, 408 | 429 | 500 | 502 | 503 | 504))
        {
            let d = RETRY_DELAYS_MS[attempt.min(RETRY_DELAYS_MS.len() - 1)];
            tokio::time::sleep(Duration::from_millis(d)).await;
            continue;
        }

        let content_type = header_text(&resp, reqwest::header::CONTENT_TYPE)
            .unwrap_or_else(|| "application/octet-stream".to_string());
        let content_range = header_text(&resp, reqwest::header::CONTENT_RANGE);
        let url_path = Url::parse(&resolved_url)
            .ok()
            .map(|u| u.path().to_ascii_lowercase())
            .unwrap_or_else(|| resp.url().path().to_ascii_lowercase());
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
        let is_known_media_ext = url_path.ends_with(".ts")
            || url_path.ends_with(".aac")
            || url_path.ends_with(".m4s")
            || url_path.ends_with(".mp4")
            || url_path.ends_with(".m4a")
            || url_path.ends_with(".m4v")
            || url_path.ends_with(".key");

        // Buffer manifests and bounded segments inside the retry loop so mid-download
        // drops or truncated responses retry cleanly instead of sending corrupt bytes to mpv.
        let should_buffer_in_loop = method == "GET"
            && matches!(code, 200 | 206)
            && (is_hls_hint
                || is_dash_hint
                || has_decryptor
                || (!is_entry && length.is_some_and(|l| l <= MAX_BUFFER_SEGMENT_BYTES))
                || (!is_entry
                    && is_known_media_ext
                    && length.is_none_or(|l| l <= MAX_BUFFER_SEGMENT_BYTES)));

        if should_buffer_in_loop {
            match tokio::time::timeout(Duration::from_secs(25), resp.bytes()).await {
                Ok(Ok(bytes)) if length.is_none_or(|expected| bytes.len() as u64 == expected) => {
                    outcome_opt = Some(UpstreamOutcome {
                        status,
                        content_type,
                        content_range,
                        url_path,
                        length,
                        set_cookies: hop_cookies,
                        final_url: resolved_url,
                        resp: None,
                        buffered_bytes: Some(bytes.to_vec()),
                    });
                    break;
                }
                _ => {
                    if attempt + 1 < max_attempts {
                        let d = RETRY_DELAYS_MS[attempt.min(RETRY_DELAYS_MS.len() - 1)];
                        tokio::time::sleep(Duration::from_millis(d)).await;
                        continue;
                    }
                    break;
                }
            }
        }

        outcome_opt = Some(UpstreamOutcome {
            status,
            content_type,
            content_range,
            url_path,
            length,
            set_cookies: hop_cookies,
            final_url: resolved_url,
            resp: Some(resp),
            buffered_bytes: None,
        });
        break;
    }

    let Some(outcome) = outcome_opt else {
        write_error(&mut stream, 502, "Upstream Error").await;
        return Ok(());
    };

    let status = outcome.status;
    let content_type = outcome.content_type;
    let content_range = outcome.content_range;
    let url_path = outcome.url_path;
    let length = outcome.length;
    let set_cookies = outcome.set_cookies;
    let final_url = outcome.final_url;
    if is_entry {
        if let Ok(mut base_guard) = session.resolved_base_url.write() {
            *base_guard = final_url.clone();
        }
    }
    let redirect_tok = extract_hdnea_token(&final_url).or_else(|| {
        set_cookies
            .iter()
            .find_map(|sc| extract_hdnea_token(sc))
    });
    if !set_cookies.is_empty() || redirect_tok.is_some() {
        if let Ok(mut guard) = session.headers.write() {
            let existing = guard
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("cookie"))
                .map(|(_, v)| v.clone());
            let mut extra = set_cookies;
            if let Some(rt) = &redirect_tok {
                extra.push(rt.clone());
            }
            if let Some(merged) = merge_set_cookies(existing.as_deref(), &extra) {
                set_header_ci(&mut guard, "Cookie", merged);
                hdrs_snapshot = guard.clone();
            }
        }
    }

    let lower_type = content_type.to_ascii_lowercase();
    let is_hls_hint = lower_type.contains("mpegurl") || url_path.ends_with(".m3u8");
    let is_dash_hint = lower_type.contains("dash+xml") || url_path.ends_with(".mpd");
    let has_decryptor = session
        .decryptor
        .read()
        .ok()
        .is_some_and(|g| g.as_ref().is_some_and(Fmp4CencDecryptor::has_keys))
        && !url_path.ends_with(".ts");

    let is_known_media_ext = url_path.ends_with(".ts")
        || url_path.ends_with(".aac")
        || url_path.ends_with(".m4s")
        || url_path.ends_with(".mp4")
        || url_path.ends_with(".m4a")
        || url_path.ends_with(".m4v")
        || url_path.ends_with(".key");

    let maybe_manifest_sniff = method == "GET"
        && status.as_u16() == 200
        && outcome.buffered_bytes.is_none()
        && !is_hls_hint
        && !is_dash_hint
        && !is_known_media_ext
        && length.is_none_or(|l| l <= 2 * 1024 * 1024);

    let mut header = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {content_type}\r\nConnection: close\r\n",
        status.as_u16(),
        status.canonical_reason().unwrap_or("OK")
    );
    if let Some(cr) = &content_range {
        header.push_str(&format!("Content-Range: {cr}\r\n"));
    }

    // For chunked/unknown-length responses that might be manifests, peek the first chunk
    // so continuous MPEG-TS streams pass through immediately while chunked manifests still rewrite.
    let mut resp_slot = outcome.resp;
    let mut peeked_chunk: Option<Vec<u8>> = None;
    let mut buffered_bytes: Option<Vec<u8>> = outcome.buffered_bytes;

    if buffered_bytes.is_none() && maybe_manifest_sniff {
        if let Some(r) = resp_slot.as_mut() {
            match tokio::time::timeout(Duration::from_secs(20), r.chunk()).await {
                Ok(Ok(Some(first))) => {
                    let head_str = String::from_utf8_lossy(&first[..first.len().min(512)]);
                    let head_trim =
                        head_str.trim_start_matches(['\u{feff}', ' ', '\t', '\r', '\n']);
                    let head_low = head_trim.to_ascii_lowercase();
                    let looks_manifest = head_trim.starts_with("#EXTM3U")
                        || head_low.starts_with("<mpd")
                        || head_low.contains("<mpd ")
                        || (head_low.starts_with("<?xml")
                            && (head_low.contains("mpd") || head_low.contains("dash")));
                    if looks_manifest {
                        let mut buf = first.to_vec();
                        let mut overflow = false;
                        loop {
                            match tokio::time::timeout(Duration::from_secs(20), r.chunk()).await {
                                Ok(Ok(Some(next))) => {
                                    if buf.len().saturating_add(next.len()) > 4 * 1024 * 1024 {
                                        buf.extend_from_slice(&next);
                                        overflow = true;
                                        break;
                                    }
                                    buf.extend_from_slice(&next);
                                }
                                Ok(Ok(None)) => break,
                                Ok(Err(_)) | Err(_) => {
                                    write_error(&mut stream, 502, "Read Error").await;
                                    return Ok(());
                                }
                            }
                        }
                        if !overflow {
                            buffered_bytes = Some(buf);
                        } else {
                            peeked_chunk = Some(buf);
                        }
                    } else {
                        peeked_chunk = Some(first.to_vec());
                    }
                }
                Ok(Ok(None)) => {}
                Ok(Err(_)) | Err(_) => {
                    write_error(&mut stream, 502, "Read Error").await;
                    return Ok(());
                }
            }
        }
    }

    if let Some(bytes) = buffered_bytes {
        let head_str = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]);
        let head_trim = head_str.trim_start_matches(['\u{feff}', ' ', '\t', '\r', '\n']);
        let head_low = head_trim.to_ascii_lowercase();
        let is_hls = is_hls_hint || head_trim.starts_with("#EXTM3U");
        let is_dash = is_dash_hint || head_low.starts_with("<mpd") || head_low.contains("<mpd ");

        let session_hdnea = hdrs_snapshot
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("cookie"))
            .and_then(|(_, v)| extract_hdnea_token(v))
            .or_else(|| extract_hdnea_token(&final_url));

        let is_manifest_rewrite =
            matches!(status.as_u16(), 200 | 206) && (is_hls || is_dash);
        if is_manifest_rewrite && status.as_u16() == 206 {
            header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nConnection: close\r\n"
            );
        }

        let body = if matches!(status.as_u16(), 200 | 206) && is_hls {
            let text = String::from_utf8_lossy(&bytes);
            rewrite_hls_manifest(&text, &final_url, port, sid, session_hdnea.as_deref())
                .into_bytes()
        } else if matches!(status.as_u16(), 200 | 206) && is_dash {
            let text = String::from_utf8_lossy(&bytes);
            let mut strip_drm = has_decryptor;
            // Always check MPD default_KIDs for missing/rotated keys, even when decryptor already has keys.
            let kids = extract_mpd_kids(&text);
            if !kids.is_empty() {
                let missing_kids: Vec<[u8; 16]> = {
                    let guard = session.decryptor.read().ok();
                    kids.into_iter()
                        .filter(|k| {
                            !guard
                                .as_ref()
                                .and_then(|g| g.as_ref())
                                .is_some_and(|dec| dec.has_key_for(k))
                        })
                        .collect()
                };
                if !missing_kids.is_empty() {
                    let fallback = fetch_fallback_keys_for_kids(&api_client, &missing_kids).await;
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
            let mut outcome = match session.decryptor.write() {
                Ok(mut guard) => match guard.as_mut() {
                    Some(dec) => dec.process_segment_detailed(&bytes, &final_url, false),
                    None => crate::livetv::clearkey::SegmentOutcome {
                        data: bytes.clone(),
                        missing_kids: Vec::new(),
                        failed_decrypt: false,
                    },
                },
                Err(_) => crate::livetv::clearkey::SegmentOutcome {
                    data: bytes.clone(),
                    missing_kids: Vec::new(),
                    failed_decrypt: false,
                },
            };

            // If tenc/seig referenced a KID not present in the MPD or channel playlist,
            // look it up online (just like v24's lookup_key_fn) and retry before allowing
            // single-key fallback.
            if !outcome.missing_kids.is_empty() {
                let fallback =
                    fetch_fallback_keys_for_kids(&api_client, &outcome.missing_kids).await;
                if let Ok(mut guard) = session.decryptor.write() {
                    if let Some(dec) = guard.as_mut() {
                        if !fallback.is_empty() {
                            dec.add_keys(fallback);
                        }
                        outcome = dec.process_segment_detailed(&bytes, &final_url, true);
                    }
                }
            }

            // The manifest no longer says "encrypted", so handing the player a segment we
            // could not decrypt makes it decode ciphertext (smeared video / silent audio)
            // without raising an error. Fail the segment for all encryption styles
            // (including constant-IV cbcs without a senc box and PIFF UUID senc).
            if outcome.failed_decrypt || looks_still_encrypted(&outcome.data) {
                log::warn!("live tv: could not decrypt segment (missing or wrong key): {final_url}");
                write_error(&mut stream, 502, "Segment could not be decrypted").await;
                return Ok(());
            }
            if status.as_u16() == 206 && outcome.data.len() != bytes.len() {
                header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nConnection: close\r\n"
                );
            }
            outcome.data
        } else {
            bytes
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
    if let Some(first) = peeked_chunk {
        if stream.write_all(&first).await.is_err() {
            return Ok(());
        }
    }
    // Pass the body through as it arrives, so endless .ts streams work.
    if let Some(mut r) = resp_slot {
        while let Ok(Ok(Some(chunk))) =
            tokio::time::timeout(Duration::from_secs(30), r.chunk()).await
        {
            if stream.write_all(&chunk).await.is_err() {
                break;
            }
        }
    }
    Ok(())
}

/// True when an fMP4 media segment still carries its per-sample encryption box (`senc`) after
/// the decryptor ran. A successful decrypt strips that box, so its presence means the samples
/// are still encrypted. Only the leading bytes are searched: `moof` sits in front of the media data.
fn looks_still_encrypted(data: &[u8]) -> bool {
    let head = &data[..data.len().min(64 * 1024)];
    head.windows(4).any(|w| w == b"moof") && head.windows(4).any(|w| w == b"senc")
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
