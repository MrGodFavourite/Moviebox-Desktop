//! Live TV playlist parsers (M3U with #EXTVLCOPT/#KODIPROP/#EXTHTTP/pipe headers,
//! JioTV multi-worker + Manish Worker + dynamic __hdnea__ cookie refresh,
//! India IN_GEO, AnyFilm TV, iptv-org) and Kids channel detection.

use std::collections::{BTreeMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::livetv::clearkey::{normalize_hex_key, parse_clearkey_map};
use crate::livetv::models::{default_countries, CountryItem, LiveChannel};

pub const JIO_USER_AGENT: &str = "PlayTV/7.1.5 (Linux;Android 8.1.0) ExoPlayerLib/2.11.7";
const JIO_COOKIE_TTL: Duration = Duration::from_secs(15 * 60);
const MANISH_CACHE_TTL: Duration = Duration::from_secs(10 * 60);
pub const JIO_PLAYLIST_URLS: &[&str] = &[
    "https://master.ranasufyan5205007.workers.dev/jiotvplus.m3u?token=jiotvplus",
    "https://master.ranasufyan5205007.workers.dev/jiotv.m3u?token=jiotv",
];

const DEAD_EVENT_WORDS: &[&str] = &[
    "no live",
    "match ended",
    "event ended",
    "coming soon",
    "offline",
    "not started",
];

static JIO_COOKIE_CACHE: OnceLock<Mutex<Option<(String, Instant)>>> = OnceLock::new();
static MANISH_CHANNEL_CACHE: OnceLock<Mutex<Option<(Vec<LiveChannel>, Instant)>>> = OnceLock::new();

pub fn is_kids_channel(name: &str, category: &str) -> bool {
    let cat_l = category.to_ascii_lowercase();
    if cat_l.contains("kid") || cat_l.contains("cartoon") || cat_l.contains("animation") {
        return true;
    }
    let name_l = name.to_ascii_lowercase();
    const KEYWORDS: &[&str] = &[
        "cartoon network",
        "pogo",
        "nick ",
        "nick jr",
        "nick hd",
        "nickelodeon",
        "sonic",
        "disney",
        "hungama",
        "discovery kids",
        "sony yay",
        "kochu tv",
        "chutti tv",
        "kushi tv",
        "chintu tv",
        "gubbare",
        "etv bal",
        "maha cartoon",
        "baby tv",
        "boomerang",
        "cbeebies",
        "cartoon-tv",
    ];
    KEYWORDS.iter().any(|kw| name_l.contains(kw))
}

/// Extracts an `__hdnea__=...` Akamai/JioTV token from a cookie string or URL.
pub fn extract_hdnea_token(raw: &str) -> Option<String> {
    let idx = raw.find("__hdnea__=")?;
    let rest = raw.get(idx..)?;
    let end = rest
        .find([';', '&', ' ', '\r', '\n', '"', '\''])
        .unwrap_or(rest.len());
    let token = rest.get(..end)?.trim();
    if token.len() > "__hdnea__=".len() {
        Some(token.to_string())
    } else {
        None
    }
}

/// Checks whether an `__hdnea__=...~exp=<unix_secs>...` token is expired (or within 60s of expiry).
pub fn is_hdnea_expired(token: &str) -> bool {
    let Some(pos) = token.find("exp=") else {
        return false;
    };
    let rest = &token[pos + 4..];
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    let Ok(exp_secs) = digits.parse::<u64>() else {
        return false;
    };
    let now_secs = unix_secs();
    now_secs.saturating_add(60) >= exp_secs
}

/// Replaces an existing `__hdnea__=...` query parameter in `url` with `token`,
/// or appends it when absent.
pub fn replace_hdnea_param(url: &str, token: &str) -> String {
    let stripped = strip_hdnea_param(url);
    if stripped.contains('?') {
        format!("{stripped}&{token}")
    } else {
        format!("{stripped}?{token}")
    }
}

/// Appends `__hdnea__=...` to `url` only when not already present.
pub fn append_hdnea_param(url: &str, token: &str) -> String {
    if url.contains("__hdnea__=") {
        return url.to_string();
    }
    if url.contains('?') {
        format!("{url}&{token}")
    } else {
        format!("{url}?{token}")
    }
}

/// Strips `__hdnea__=...` query parameters so duplicate channels with different tokens dedupe cleanly.
fn strip_hdnea_param(url: &str) -> String {
    let Some(idx) = url.find("__hdnea__=") else {
        return url.to_string();
    };
    let prefix = url.get(..idx).unwrap_or(url);
    let rest = url.get(idx..).unwrap_or("");
    let suffix = rest
        .find('&')
        .and_then(|amp| rest.get(amp + 1..))
        .unwrap_or("");
    let cleaned_prefix = prefix.trim_end_matches(['?', '&']);
    if suffix.is_empty() {
        cleaned_prefix.to_string()
    } else if cleaned_prefix.contains('?') {
        format!("{cleaned_prefix}&{suffix}")
    } else {
        format!("{cleaned_prefix}?{suffix}")
    }
}

/// Fetches (and caches for 15 min) the dynamic JioTV `__hdnea__` cookie token over verified HTTPS.
pub async fn get_active_dynamic_jio_cookie(
    client: &reqwest::Client,
    force_refresh: bool,
) -> Option<String> {
    let cache = JIO_COOKIE_CACHE.get_or_init(|| Mutex::new(None));
    if !force_refresh {
        if let Ok(guard) = cache.lock() {
            if let Some((tok, ts)) = guard.as_ref() {
                if ts.elapsed() < JIO_COOKIE_TTL && !is_hdnea_expired(tok) {
                    return Some(tok.clone());
                }
            }
        }
    }

    let ms = unix_millis();
    let url = format!("https://allinonereborn2.online/jstrweb2/cookies.json?t={ms}");
    let resp = client
        .get(&url)
        .header("User-Agent", "Mozilla/5.0")
        .timeout(Duration::from_secs(6))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let items: serde_json::Value = resp.json().await.ok()?;
    let mut found = None;
    let mut fallback = None;
    if let Some(arr) = items.as_array() {
        for item in arr {
            if let Some(cookie_str) = item.get("cookie").and_then(|v| v.as_str()) {
                if let Some(tok) = extract_hdnea_token(cookie_str) {
                    if !is_hdnea_expired(&tok) {
                        found = Some(tok);
                        break;
                    }
                    if fallback.is_none() {
                        fallback = Some(tok);
                    }
                }
            }
        }
    }
    let chosen = found.or(fallback);
    if let Some(tok) = &chosen {
        if let Ok(mut guard) = cache.lock() {
            *guard = Some((tok.clone(), Instant::now()));
        }
    }
    chosen
}

/// Ensures a JioTV channel has the required `PlayTV/7.1.5` User-Agent and a fresh, non-expired
/// dynamic `__hdnea__` cookie before handing it to `LiveTvProxy`.
pub async fn ensure_jiotv_headers(channel: &mut LiveChannel) {
    let has_ua = channel
        .headers
        .keys()
        .any(|k| k.eq_ignore_ascii_case("user-agent"));
    if !has_ua {
        channel
            .headers
            .insert("User-Agent".to_string(), JIO_USER_AGENT.to_string());
    }

    let existing_cookie = channel
        .headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("cookie"))
        .map(|(_, v)| v.clone());
    let existing_url_tok = extract_hdnea_token(&channel.stream_url);
    let existing_cookie_tok = existing_cookie
        .as_deref()
        .and_then(extract_hdnea_token);

    let needs_refresh = match (&existing_cookie_tok, &existing_url_tok) {
        (Some(ct), _) => is_hdnea_expired(ct),
        (None, Some(ut)) => is_hdnea_expired(ut),
        (None, None) => existing_cookie.is_none(),
    };

    let active_tok = if needs_refresh {
        let fetched = if let Ok(client) = crate::livetv::doh::client_builder()
            .timeout(Duration::from_secs(8))
            .build()
        {
            get_active_dynamic_jio_cookie(&client, true).await
        } else {
            None
        };
        fetched.or(existing_cookie_tok).or(existing_url_tok)
    } else {
        existing_cookie_tok.or(existing_url_tok)
    };

    if let Some(tok) = active_tok {
        let old_keys: Vec<String> = channel
            .headers
            .keys()
            .filter(|k| k.eq_ignore_ascii_case("cookie"))
            .cloned()
            .collect();
        for k in old_keys {
            channel.headers.remove(&k);
        }
        channel.headers.insert("Cookie".to_string(), tok.clone());
        channel.stream_url = replace_hdnea_param(&channel.stream_url, &tok);
    }
}

fn parse_kv_headers(raw_hdr: &str) -> BTreeMap<String, String> {
    let mut headers = BTreeMap::new();
    for chunk in raw_hdr.split('|') {
        for pair in chunk.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                let key = percent_encoding::percent_decode_str(k.trim())
                    .decode_utf8_lossy()
                    .trim()
                    .to_string();
                let val = percent_encoding::percent_decode_str(v.trim())
                    .decode_utf8_lossy()
                    .trim()
                    .to_string();
                if !key.is_empty() && !val.is_empty() {
                    headers.insert(key, val);
                }
            }
        }
    }
    headers
}

/// Splits pipe-delimited stream headers: `https://host/a.m3u8|User-Agent=Foo&Referer=Bar`.
pub fn split_pipe_headers(raw_url: &str) -> (String, BTreeMap<String, String>) {
    let Some((url_part, hdr_part)) = raw_url.split_once('|') else {
        return (raw_url.trim().to_string(), BTreeMap::new());
    };
    (url_part.trim().to_string(), parse_kv_headers(hdr_part))
}

fn parse_license_key_spec(
    val: &str,
) -> (Option<String>, Option<String>, Option<String>, Option<String>) {
    let trimmed = val.trim();
    if trimmed.is_empty() {
        return (None, None, None, None);
    }
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        let clean = trimmed
            .split_once('|')
            .map(|(u, _)| u)
            .unwrap_or(trimmed)
            .trim();
        return (None, None, None, Some(clean.to_string()));
    }
    if trimmed.starts_with('{') || trimmed.contains(',') || trimmed.contains(';') {
        let map = parse_clearkey_map(trimmed);
        if let Some((kid, key)) = map.iter().next() {
            return (
                Some(bytes_to_hex(kid)),
                Some(bytes_to_hex(key)),
                Some(trimmed.to_string()),
                None,
            );
        }
        return (None, None, None, None);
    }
    if let Some((kid_s, key_s)) = trimmed.split_once(':') {
        let kid = normalize_hex_key(kid_s);
        let key = normalize_hex_key(key_s);
        if kid.is_some() && key.is_some() {
            return (kid, key, Some(trimmed.to_string()), None);
        }
    }
    (None, None, None, None)
}

fn bytes_to_hex(bytes: &[u8; 16]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(32);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Parses an M3U / M3U8 playlist supporting `#EXTINF`, `#EXTVLCOPT`, `#KODIPROP`,
/// `#EXTHTTP` JSON headers, ClearKey `kid:key`/W3C JSON/license URLs, and pipe-delimited headers.
pub fn parse_m3u(content: &str, default_category: &str, source_tag: &str) -> Vec<LiveChannel> {
    let is_jio_source = source_tag.eq_ignore_ascii_case("jiotv");
    let mut channels = Vec::new();
    let mut cur_name = String::new();
    let mut cur_id = String::new();
    let mut cur_logo: Option<String> = None;
    let mut cur_cat = default_category.to_string();
    let mut cur_headers: BTreeMap<String, String> = BTreeMap::new();
    let mut cur_kid: Option<String> = None;
    let mut cur_key: Option<String> = None;
    let mut cur_ck_raw: Option<String> = None;
    let mut cur_lic_url: Option<String> = None;

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("#EXTINF:") {
            if !cur_name.is_empty() {
                cur_headers.clear();
                cur_kid = None;
                cur_key = None;
                cur_ck_raw = None;
                cur_lic_url = None;
            }
            cur_id = extract_attr(line, "tvg-id").unwrap_or_default();
            cur_logo = extract_attr(line, "tvg-logo").filter(|s| !s.is_empty());
            cur_cat = extract_attr(line, "group-title")
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| default_category.to_string());
            cur_name = extinf_name(line);
        } else if let Some(opt) = line.strip_prefix("#EXTVLCOPT:") {
            if let Some((k, v)) = opt.split_once('=') {
                let kl = k.trim().to_ascii_lowercase();
                let val = v.trim().to_string();
                if kl == "http-user-agent" {
                    cur_headers.insert("User-Agent".to_string(), val);
                } else if kl == "http-referrer" || kl == "http-referer" {
                    cur_headers.insert("Referer".to_string(), val);
                } else if kl == "http-origin" {
                    cur_headers.insert("Origin".to_string(), val);
                } else if kl == "http-cookie" {
                    cur_headers.insert("Cookie".to_string(), val);
                }
            }
        } else if let Some(json_str) = line.strip_prefix("#EXTHTTP:") {
            if let Ok(serde_json::Value::Object(map)) =
                serde_json::from_str::<serde_json::Value>(json_str.trim())
            {
                for (k, v) in map {
                    if let Some(vs) = v.as_str() {
                        if !k.trim().is_empty() && !vs.trim().is_empty() {
                            cur_headers.insert(k.trim().to_string(), vs.trim().to_string());
                        }
                    }
                }
            }
        } else if let Some(prop) = line.strip_prefix("#KODIPROP:") {
            if let Some((k, v)) = prop.split_once('=') {
                let kl = k.trim().to_ascii_lowercase();
                let val = v.trim();
                if kl == "inputstream.adaptive.license_key" {
                    let (kid, key, raw_ck, lic_url) = parse_license_key_spec(val);
                    if kid.is_some() {
                        cur_kid = kid;
                    }
                    if key.is_some() {
                        cur_key = key;
                    }
                    if raw_ck.is_some() {
                        cur_ck_raw = raw_ck;
                    }
                    if lic_url.is_some() {
                        cur_lic_url = lic_url;
                    }
                } else if kl == "inputstream.adaptive.stream_headers"
                    || kl == "inputstream.adaptive.manifest_headers"
                {
                    for (hkey, hval) in parse_kv_headers(val) {
                        cur_headers.insert(hkey, hval);
                    }
                }
            }
        } else if line.contains("__hdnea__=")
            && !line.starts_with("http://")
            && !line.starts_with("https://")
            && !line.starts_with('#')
        {
            if let Some(tok) = extract_hdnea_token(line) {
                cur_headers.insert("Cookie".to_string(), tok);
            }
        } else if !line.starts_with('#') {
            let (url, pipe_hdrs) = split_pipe_headers(line);
            if url.starts_with("http://") || url.starts_with("https://") {
                for (k, v) in pipe_hdrs {
                    cur_headers.insert(k, v);
                }
                let lower_u = url.to_ascii_lowercase();
                let is_jio =
                    is_jio_source || lower_u.contains("jio.com") || lower_u.contains("bpk-tv");
                if is_jio
                    && !cur_headers
                        .keys()
                        .any(|k| k.eq_ignore_ascii_case("user-agent"))
                {
                    cur_headers.insert("User-Agent".to_string(), JIO_USER_AGENT.to_string());
                }
                if lower_u.contains("sonyliv.com") {
                    if !cur_headers
                        .keys()
                        .any(|k| k.eq_ignore_ascii_case("referer"))
                    {
                        cur_headers
                            .insert("Referer".to_string(), "https://www.sonyliv.com/".to_string());
                    }
                    if !cur_headers
                        .keys()
                        .any(|k| k.eq_ignore_ascii_case("origin"))
                    {
                        cur_headers
                            .insert("Origin".to_string(), "https://www.sonyliv.com".to_string());
                    }
                }
                let name = if cur_name.trim().is_empty() {
                    format!("Channel {}", channels.len() + 1)
                } else {
                    cur_name.clone()
                };
                let kids = is_kids_channel(&name, &cur_cat);
                let id = if cur_id.is_empty() {
                    format!("{}_{}", source_tag, channels.len())
                } else {
                    cur_id.clone()
                };
                channels.push(LiveChannel {
                    id,
                    name,
                    stream_url: url,
                    logo_url: cur_logo.take(),
                    category: cur_cat.clone(),
                    headers: std::mem::take(&mut cur_headers),
                    clearkey_kid: cur_kid.take(),
                    clearkey_key: cur_key.take(),
                    clearkey_raw: cur_ck_raw.take(),
                    clearkey_license_url: cur_lic_url.take(),
                    is_kids: kids,
                    is_jiotv: is_jio,
                    source_tag: source_tag.to_string(),
                });
            }
            cur_name.clear();
            cur_id.clear();
            cur_logo = None;
            cur_headers.clear();
            cur_kid = None;
            cur_key = None;
            cur_ck_raw = None;
            cur_lic_url = None;
            cur_cat = default_category.to_string();
        }
    }

    channels
}

/// Title after the first comma that is not inside a quoted attribute.
fn extinf_name(line: &str) -> String {
    let mut quoted = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ',' if !quoted => return line[i + 1..].trim().to_string(),
            _ => {}
        }
    }
    String::new()
}

fn extract_attr(line: &str, key: &str) -> Option<String> {
    let needle = format!("{key}=\"");
    let start = line.find(&needle)? + needle.len();
    let rest = line.get(start..)?;
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

fn unix_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

fn unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn is_dead_event(ch: &LiveChannel) -> bool {
    let combined = format!("{} {}", ch.name, ch.category).to_ascii_lowercase();
    DEAD_EVENT_WORDS.iter().any(|w| combined.contains(w))
}

async fn fetch_text_ok(client: &reqwest::Client, url: &str) -> Option<String> {
    let resp = match client
        .get(url)
        .header("Cache-Control", "no-cache, no-store, must-revalidate")
        .header("Pragma", "no-cache")
        .send()
        .await
    {
        Ok(r) => r,
        Err(err) if url.starts_with("https://") && !err.is_timeout() => {
            let insecure = crate::livetv::doh::client_builder()
                .danger_accept_invalid_certs(true)
                .timeout(Duration::from_secs(15))
                .connect_timeout(Duration::from_secs(8))
                .user_agent("Mozilla/5.0 (X11; Linux x86_64) MovieBoxDesktop/2.0")
                .build()
                .ok()?;
            insecure
                .get(url)
                .header("Cache-Control", "no-cache, no-store, must-revalidate")
                .header("Pragma", "no-cache")
                .send()
                .await
                .ok()?
        }
        Err(_) => return None,
    };
    if !resp.status().is_success() {
        return None;
    }
    resp.text().await.ok()
}

fn norm_channel_name(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Fetches Manish Worker JSON channels (cached for 10 min) with full `keyId`/`key` parsing.
pub async fn fetch_manish_channels(client: &reqwest::Client, force: bool) -> Vec<LiveChannel> {
    let cache = MANISH_CHANNEL_CACHE.get_or_init(|| Mutex::new(None));
    if !force {
        if let Ok(guard) = cache.lock() {
            if let Some((list, ts)) = guard.as_ref() {
                if ts.elapsed() < MANISH_CACHE_TTL && !list.is_empty() {
                    return list.clone();
                }
            }
        }
    }

    let ms = unix_millis();
    let manish_url = format!("https://jiotv-api.manishjaiswal.workers.dev/?t={ms}");
    let Some(raw) = fetch_text_ok(client, &manish_url).await else {
        return Vec::new();
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return Vec::new();
    };
    let items = val
        .as_array()
        .or_else(|| val.get("channels").and_then(|v| v.as_array()));
    let Some(arr) = items else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for (idx, it) in arr.iter().enumerate() {
        let Some(url) = it
            .get("url")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| s.starts_with("http://") || s.starts_with("https://"))
        else {
            continue;
        };
        let name = it
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("JioTV Channel")
            .to_string();
        let cat = it
            .get("category")
            .or_else(|| it.get("cat"))
            .or_else(|| it.get("group"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("JioTV")
            .to_string();
        let logo = it
            .get("logo")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let id = it
            .get("id")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("jio_manish_{idx}"));

        let mut headers = BTreeMap::new();
        headers.insert("User-Agent".to_string(), JIO_USER_AGENT.to_string());
        if let Some(cookie) = it
            .get("cookie")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            headers.insert("Cookie".to_string(), cookie.to_string());
        }

        let (kid, key, ck_raw, lic_url) = if let (Some(kid_s), Some(key_s)) = (
            it.get("keyId")
                .or_else(|| it.get("kid"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty()),
            it.get("key")
                .or_else(|| it.get("k"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty()),
        ) {
            parse_license_key_spec(&format!("{kid_s}:{key_s}"))
        } else {
            it.get("drm")
                .or_else(|| it.get("clearkey"))
                .and_then(|v| v.as_str())
                .map(parse_license_key_spec)
                .unwrap_or((None, None, None, None))
        };

        let kids = is_kids_channel(&name, &cat);
        out.push(LiveChannel {
            id,
            name,
            stream_url: url.to_string(),
            logo_url: logo,
            category: cat,
            headers,
            clearkey_kid: kid,
            clearkey_key: key,
            clearkey_raw: ck_raw,
            clearkey_license_url: lic_url,
            is_kids: kids,
            is_jiotv: true,
            source_tag: "jiotv_manish".to_string(),
        });
    }

    if !out.is_empty() {
        if let Ok(mut guard) = cache.lock() {
            *guard = Some((out.clone(), Instant::now()));
        }
    }
    out
}

/// Fetches JioTV channels: primary multi-worker M3U playlists, falling back to Manish Worker JSON.
async fn fetch_jiotv_channels(client: &reqwest::Client) -> Vec<LiveChannel> {
    for &u in JIO_PLAYLIST_URLS {
        if let Some(txt) = fetch_text_ok(client, u).await {
            if txt.contains("#EXTM3U") || txt.contains("#EXTINF") {
                let parsed = parse_m3u(&txt, "JioTV", "jiotv");
                if !parsed.is_empty() {
                    return parsed;
                }
            }
        }
    }
    fetch_manish_channels(client, false).await
}

/// Returns alternate JioTV stream candidates from all JioTV playlists and Manish Worker
/// matching `channel` by ID or normalized name.
pub async fn fetch_jiotv_failover_candidates(
    client: &reqwest::Client,
    channel: &LiveChannel,
) -> Vec<LiveChannel> {
    let target_norm = norm_channel_name(&channel.name);
    let matches_ch = |cand: &LiveChannel| -> bool {
        (!channel.id.is_empty() && cand.id == channel.id)
            || (!target_norm.is_empty() && norm_channel_name(&cand.name) == target_norm)
    };

    let mut out = Vec::new();
    for &u in JIO_PLAYLIST_URLS {
        if let Some(txt) = fetch_text_ok(client, u).await {
            if txt.contains("#EXTM3U") || txt.contains("#EXTINF") {
                let parsed = parse_m3u(&txt, "JioTV", "jiotv");
                if let Some(m) = parsed.into_iter().find(|c| matches_ch(c)) {
                    out.push(m);
                }
            }
        }
    }

    let manish = fetch_manish_channels(client, false).await;
    if let Some(m) = manish.into_iter().find(|c| matches_ch(c)) {
        out.push(m);
    }
    out
}

async fn fetch_first_playlist(
    client: &reqwest::Client,
    urls: &[String],
    default_cat: &str,
    tag: &str,
    force_category: bool,
    filter_dead: bool,
) -> Vec<LiveChannel> {
    for u in urls {
        if let Some(txt) = fetch_text_ok(client, u).await {
            if txt.contains("#EXTM3U") || txt.contains("#EXTINF") {
                let mut parsed = parse_m3u(&txt, default_cat, tag);
                if filter_dead {
                    parsed.retain(|c| !is_dead_event(c));
                }
                if force_category {
                    for c in &mut parsed {
                        c.category = default_cat.to_string();
                    }
                }
                if !parsed.is_empty() {
                    return parsed;
                }
            }
        }
    }
    Vec::new()
}

/// Fetches the list of countries from iptv-org with built-in fallback (IN_GEO + AF + major regions).
pub async fn fetch_countries() -> Vec<CountryItem> {
    let mut out = default_countries();
    let mut seen: HashSet<String> = out.iter().map(|c| c.code.clone()).collect();

    let Ok(client) = crate::livetv::doh::client_builder()
        .timeout(Duration::from_secs(10))
        .user_agent("MovieBoxDesktop/2.0")
        .build()
    else {
        return out;
    };

    if let Ok(resp) = client
        .get("https://iptv-org.github.io/api/countries.json")
        .send()
        .await
    {
        if let Ok(items) = resp.json::<Vec<serde_json::Value>>().await {
            for item in items {
                let Some(code) = item.get("code").and_then(|v| v.as_str()) else {
                    continue;
                };
                let Some(name) = item.get("name").and_then(|v| v.as_str()) else {
                    continue;
                };
                let code_up = code.trim().to_ascii_uppercase();
                if code_up.is_empty() || !seen.insert(code_up.clone()) {
                    continue;
                }
                let flag = item
                    .get("flag")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&code_up)
                    .to_string();
                out.push(CountryItem {
                    code: code_up,
                    name: name.trim().to_string(),
                    flag,
                });
            }
        }
    }
    out
}

/// Fetches Live TV channels for `country_code` over verified HTTPS sources.
pub async fn fetch_channels_for_country(country_code: &str) -> Result<Vec<LiveChannel>, String> {
    let client = crate::livetv::doh::client_builder()
        .timeout(Duration::from_secs(15))
        .connect_timeout(Duration::from_secs(8))
        .user_agent("Mozilla/5.0 (X11; Linux x86_64) MovieBoxDesktop/2.0")
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let merged: Vec<LiveChannel> = if country_code.eq_ignore_ascii_case("IN_GEO") {
        let ts = unix_millis();
        let fancode_urls = vec![
            "https://fancodeyash.mehengipadegi.workers.dev/".to_string(),
            format!("https://raw.githubusercontent.com/sayanpal514-hue/FANCODE-AUTO-UPDATED-PLAYLIST/main/fancode.m3u?t={ts}"),
            format!("https://raw.githubusercontent.com/drmlive/fancode-live-events/refs/heads/main/fancode.m3u?t={ts}"),
        ];
        let sunxt_urls = vec![format!(
            "https://raw.githubusercontent.com/alexandermail371/cricfytv/refs/heads/main/sunxt.m3u?t={ts}"
        )];
        let dishtv_urls = vec![
            "https://raw.githubusercontent.com/alex4528y/m3u/refs/heads/main/dishtv.m3u"
                .to_string(),
        ];
        let waves_urls = vec![
            "https://playlists-by-playztv.pages.dev/wavesno.m3u".to_string(),
            "https://raw.githubusercontent.com/alex4528y/m3u/refs/heads/main/waves.m3u".to_string(),
        ];
        let dangal_urls = vec!["https://playlists-by-playztv.pages.dev/dangalp.m3u".to_string()];
        let lgtv_urls =
            vec!["https://raw.githubusercontent.com/himanshu-temp/m3u/main/lgtv.m3u".to_string()];
        let iptv_in_urls = vec!["https://iptv-org.github.io/iptv/countries/in.m3u".to_string()];

        let (fancode, cricket, sunxt, dishtv, waves, dangal, lgtv, jiotv, iptv_in) = tokio::join!(
            fetch_first_playlist(&client, &fancode_urls, "FanCode", "fancode", true, true),
            fetch_cricket_live(&client),
            fetch_first_playlist(&client, &sunxt_urls, "SunXT", "sunxt", false, false),
            fetch_first_playlist(&client, &dishtv_urls, "DishTV", "dishtv", false, false),
            fetch_first_playlist(&client, &waves_urls, "Waves", "waves", false, false),
            fetch_first_playlist(&client, &dangal_urls, "Waves", "dangal", false, false),
            fetch_first_playlist(&client, &lgtv_urls, "LG TV", "lgtv", false, false),
            fetch_jiotv_channels(&client),
            fetch_first_playlist(
                &client,
                &iptv_in_urls,
                "Entertainment",
                "iptvorg_in",
                false,
                false
            ),
        );

        let mut all = Vec::new();
        for batch in [
            fancode, cricket, sunxt, dishtv, waves, dangal, lgtv, jiotv, iptv_in,
        ] {
            all.extend(batch);
        }
        all
    } else if country_code.eq_ignore_ascii_case("AF") {
        let af_urls = vec![
            "https://raw.githubusercontent.com/dhasap/dhanytv/main/dhanytv.m3u".to_string(),
            "https://tv-api.isplay.my.id/api/v1/playlist.m3u".to_string(),
        ];
        let localnow_urls = vec!["https://www.apsattv.com/localnow.m3u".to_string()];
        let vizio_urls = vec!["https://www.apsattv.com/vizio.m3u".to_string()];
        let firetv_urls = vec!["https://www.apsattv.com/firetv.m3u".to_string()];
        let tdt_urls = vec!["https://www.tdtchannels.com/lists/tv.m3u".to_string()];

        let (primary, localnow, vizio, firetv, tdt) = tokio::join!(
            fetch_first_playlist(&client, &af_urls, "Global", "anyfilm", false, false),
            fetch_first_playlist(&client, &localnow_urls, "Local Now", "anyfilm_localnow", true, false),
            fetch_first_playlist(&client, &vizio_urls, "Vizio TV", "anyfilm_vizio", true, false),
            fetch_first_playlist(&client, &firetv_urls, "Fire TV", "anyfilm_firetv", true, false),
            fetch_first_playlist(&client, &tdt_urls, "TDT Global", "anyfilm_tdt", true, false),
        );
        let mut all = Vec::new();
        for batch in [primary, localnow, vizio, firetv, tdt] {
            all.extend(batch);
        }
        all
    } else {
        let code_l = country_code.trim().to_ascii_lowercase();
        let urls = vec![format!(
            "https://iptv-org.github.io/iptv/countries/{code_l}.m3u"
        )];
        fetch_first_playlist(&client, &urls, "General", "iptvorg", false, false).await
    };

    let mut out = Vec::new();
    let mut seen_urls = HashSet::new();
    for ch in merged {
        let dedup_key = strip_hdnea_param(&ch.stream_url);
        if seen_urls.insert(dedup_key) {
            out.push(ch);
        }
    }

    if out.is_empty() {
        Err(format!("No channels found for {country_code}"))
    } else {
        Ok(out)
    }
}

async fn fetch_cricket_live(client: &reqwest::Client) -> Vec<LiveChannel> {
    let u1 = vec![
        "https://raw.githubusercontent.com/srhady/willow-event/refs/heads/main/primevideo_sports.m3u"
            .to_string(),
    ];
    let u2 = vec![
        "https://raw.githubusercontent.com/srhady/willow-event/refs/heads/main/live_sports.m3u"
            .to_string(),
    ];
    let u3 = vec![
        "https://raw.githubusercontent.com/abusaeeidx/CricHd-playlists-Auto-Update-permanent/refs/heads/main/ALL.m3u"
            .to_string(),
    ];
    let (a, b, c) = tokio::join!(
        fetch_first_playlist(client, &u1, "Cricket Live", "cricket", true, true),
        fetch_first_playlist(client, &u2, "Cricket Live", "cricket", true, true),
        fetch_first_playlist(client, &u3, "Cricket Live", "cricket", true, true),
    );
    let mut out = Vec::new();
    out.extend(a);
    out.extend(b);
    out.extend(c);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_m3u_with_vlcopt_kodiprop_exthttp_and_pipe_headers() {
        let sample = r#"#EXTM3U
#EXTINF:-1 tvg-id="cn" tvg-logo="https://example.com/cn.png" group-title="Kids",Cartoon Network
#EXTVLCOPT:http-user-agent=CustomUA/1.0
#EXTHTTP:{"Cookie":"__hdnea__=st=1~exp=2~acl=*~hmac=abc"}
#KODIPROP:inputstream.adaptive.license_key=00112233445566778899aabbccddeeff:ffeeddccbbaa99887766554433221100
https://jiotv.live.cdn.jio.com/cn.mpd|Referer=https%3A%2F%2Fexample.com
"#;
        let list = parse_m3u(sample, "General", "jiotv");
        assert_eq!(list.len(), 1);
        let ch = &list[0];
        assert_eq!(ch.name, "Cartoon Network");
        assert!(ch.is_kids);
        assert!(ch.is_jiotv);
        assert!(ch.needs_proxy());
        assert_eq!(
            ch.headers.get("User-Agent").map(String::as_str),
            Some("CustomUA/1.0")
        );
        assert_eq!(
            ch.headers.get("Referer").map(String::as_str),
            Some("https://example.com")
        );
        assert_eq!(
            ch.headers.get("Cookie").map(String::as_str),
            Some("__hdnea__=st=1~exp=2~acl=*~hmac=abc")
        );
        assert_eq!(
            ch.clearkey_kid.as_deref(),
            Some("00112233445566778899aabbccddeeff")
        );
        assert_eq!(
            ch.clearkey_key.as_deref(),
            Some("ffeeddccbbaa99887766554433221100")
        );
    }

    #[test]
    fn parses_w3c_clearkey_json_and_clears_state_on_invalid_line() {
        let sample = r#"#EXTM3U
#EXTINF:-1,Broken Channel
#EXTVLCOPT:http-user-agent=LeakedUA/1.0
not-a-valid-url
#EXTINF:-1,Sony Sports
#KODIPROP:inputstream.adaptive.license_key={"keys":[{"kty":"oct","kid":"ABEiM0RVZneImaq7zN3u_w","k":"_-7dzLuqmYh3ZlVEMyIRAA"}]}
https://dai.google.com/sonyliv.com/live.mpd
"#;
        let list = parse_m3u(sample, "General", "test");
        assert_eq!(list.len(), 1);
        let ch = &list[0];
        assert!(ch.headers.get("User-Agent").is_none());
        assert_eq!(
            ch.headers.get("Referer").map(String::as_str),
            Some("https://www.sonyliv.com/")
        );
        assert_eq!(
            ch.clearkey_kid.as_deref(),
            Some("00112233445566778899aabbccddeeff")
        );
        assert!(ch.clearkey_raw.is_some());
    }

    #[test]
    fn extracts_checks_expiry_and_strips_hdnea_token() {
        let tok = extract_hdnea_token("foo=1; __hdnea__=st=100~exp=200~hmac=deadbeef; path=/");
        assert_eq!(
            tok.as_deref(),
            Some("__hdnea__=st=100~exp=200~hmac=deadbeef")
        );
        assert!(is_hdnea_expired("__hdnea__=st=100~exp=200~hmac=deadbeef"));
        assert!(!is_hdnea_expired("__hdnea__=st=100~exp=9999999999~hmac=deadbeef"));

        let stripped =
            strip_hdnea_param("https://cdn.jio.com/live/ch1.m3u8?__hdnea__=st=1~exp=2&quality=hd");
        assert_eq!(stripped, "https://cdn.jio.com/live/ch1.m3u8?quality=hd");
    }
}
