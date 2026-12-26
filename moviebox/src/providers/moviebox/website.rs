use crate::providers::models::{ProviderKind, Release, SourceMirror, SubtitleOption};
use crate::providers::moviebox::adapt;
use crate::providers::moviebox::client::MovieBoxClient;
use crate::providers::moviebox::enc_id;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const WEB_API: &str = "https://h5-api.aoneroom.com";
pub const H5_WEB_BASE: &str = "https://h5.aoneroom.com";
pub const H5_WEB_REFERER_ROOT: &str = "https://h5.aoneroom.com/";
pub const H5_CDN_PRIMARY_REFERER: &str = "https://123movienow.cc/";
pub const H5_MOBILE_USER_AGENT: &str = "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Mobile Safari/537.36";
pub const WEB_ORIGIN: &str = "https://movieboxhd.net";
pub const WEB_REFERER_ROOT: &str = "https://movieboxhd.net/";
pub const WEB_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
pub const MEDIA_USER_AGENT: &str = "MovieBoxPro/16.2.1 (Android 14; com.community.mbox.in)";

const WEB_HOME_PATH: &str = "/wefeed-h5api-bff/home";
const WEB_PLAY_PATH: &str = "/wefeed-h5api-bff/subject/play";
const WEB_CAPTION_PATH: &str = "/wefeed-h5api-bff/subject/caption";
const WEB_SEARCH_PATH: &str = "/wefeed-h5api-bff/subject/search";
const H5_WEB_DETAIL_PATH: &str = "/wefeed-h5-bff/web/subject/detail";
const H5_WEB_PLAY_PATH: &str = "/wefeed-h5-bff/web/subject/play";
const H5_WEB_DOWNLOAD_PATH: &str = "/wefeed-h5-bff/web/subject/download";
const H5_WEB_CAPTION_PATH: &str = "/wefeed-h5-bff/web/subject/caption";
const WEB_CLIENT_INFO: &str = r#"{"timezone":"Asia/Kolkata"}"#;
const WEBSITE_LOOKUP_TIMEOUT: Duration = Duration::from_secs(15);

const DUMMY_MARKERS: &[&str] = &[
    "macdn.aoneroom.com",
    "b164fbfb4347792950bdfbfb563d39d9",
    "please_update",
    "update_app",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebStream {
    pub id: String,
    pub url: String,
    pub quality: String,
    pub resolution: u64,
    pub size_bytes: Option<u64>,
    pub duration_secs: Option<u64>,
    pub codec: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebPlay {
    pub streams: Vec<WebStream>,
    pub restricted: bool,
}

/// `X-Client-Token` for the public web guest session: `<seconds>,<md5(reversed seconds)>`.
pub fn web_client_token(now_ms: u64) -> String {
    let seconds = (now_ms / 1000).to_string();
    let reversed: String = seconds.chars().rev().collect();
    let hash = crate::cache::md5_hex_bytes(reversed.as_bytes());
    format!("{seconds},{hash}")
}

fn current_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Returns true for known placeholder/preview trap URLs that must never be treated as a full source.
pub fn is_placeholder_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return true;
    }
    DUMMY_MARKERS.iter().any(|marker| lower.contains(marker))
        || adapt::is_deprecation_notice_url(&lower)
}

pub fn is_https_url(raw: &str) -> bool {
    let text = raw.trim();
    if text.is_empty() || text.len() > 4096 {
        return false;
    }
    match url::Url::parse(text) {
        Ok(uri) => {
            uri.scheme().eq_ignore_ascii_case("https")
                && uri.host_str().is_some_and(|h| !h.trim().is_empty())
                && uri.username().is_empty()
                && uri.password().is_none()
        }
        Err(_) => false,
    }
}

/// Accepts only the provider's own detail path segment, e.g. `call-me-bae-hindi-Ig3hyhM07l4`.
pub fn detail_path_from_detail_url(detail_url: Option<&str>) -> Option<String> {
    let raw = detail_url?.trim();
    if raw.is_empty() {
        return None;
    }
    let after = if let Some((_, tail)) = raw.split_once("/detail/") {
        tail
    } else if !raw.contains("://") && !raw.contains('/') {
        raw
    } else {
        raw.rsplit('/').next().unwrap_or("")
    };
    let path = after
        .split('?')
        .next()
        .unwrap_or("")
        .split('#')
        .next()
        .unwrap_or("")
        .trim_matches('/');
    if path.is_empty() || path.len() > 240 {
        return None;
    }
    let allowed = path
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    allowed.then(|| path.to_string())
}

/// Extracts `detailUrl` or `detailPath` from a `subject-api/get` response payload (if present).
pub fn extract_detail_url(details_payload: &Value) -> Option<String> {
    let root = details_payload.get("data").unwrap_or(details_payload);
    root.get("detailUrl")
        .or_else(|| root.get("detailPath"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

/// Extracts the subject title from a `subject-api/get` response payload for web search fallback.
pub fn extract_subject_title(details_payload: &Value) -> Option<String> {
    let root = details_payload.get("data").unwrap_or(details_payload);
    root.get("title")
        .or_else(|| root.get("name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

pub fn build_play_path(
    subject_id: &str,
    season: usize,
    episode: usize,
    detail_path: &str,
) -> String {
    format!(
        "{WEB_PLAY_PATH}?subjectId={}&se={season}&ep={episode}&detailPath={}&streamSignType=1",
        enc_id(subject_id),
        enc_id(detail_path)
    )
}

pub fn build_caption_path(subject_id: &str, stream_id: &str) -> String {
    format!(
        "{WEB_CAPTION_PATH}?subjectId={}&id={}",
        enc_id(subject_id),
        enc_id(stream_id)
    )
}

pub fn build_search_body(keyword: &str) -> Value {
    json!({
        "keyword": keyword,
        "page": 1,
        "perPage": 24,
        "subjectType": 0
    })
}

/// Search terms to try when a title's mobile detail has no `detailUrl`/`detailPath`.
pub fn search_keywords(title: &str) -> Vec<String> {
    let clean = title.trim();
    if clean.is_empty() {
        return Vec::new();
    }
    let without_tags = strip_bracketed_tags(clean);
    let mut out = Vec::new();
    for candidate in [clean.to_string(), without_tags] {
        if !candidate.is_empty() && !out.contains(&candidate) {
            out.push(candidate);
        }
        if out.len() >= 3 {
            break;
        }
    }
    out
}

fn strip_bracketed_tags(input: &str) -> String {
    let mut stripped = String::with_capacity(input.len());
    let mut bracket_depth: usize = 0;
    let mut paren_depth: usize = 0;
    for ch in input.chars() {
        match ch {
            '[' => {
                if bracket_depth == 0 && paren_depth == 0 {
                    stripped.push(' ');
                }
                bracket_depth += 1;
            }
            ']' => {
                bracket_depth = bracket_depth.saturating_sub(1);
            }
            '(' => {
                if bracket_depth == 0 && paren_depth == 0 {
                    stripped.push(' ');
                }
                paren_depth += 1;
            }
            ')' => {
                paren_depth = paren_depth.saturating_sub(1);
            }
            _ if bracket_depth == 0 && paren_depth == 0 => {
                stripped.push(ch);
            }
            _ => {}
        }
    }
    stripped.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Finds the web detail path whose `subjectId` matches exactly.
pub fn detail_path_for_subject(search_response: &Value, subject_id: &str) -> Option<String> {
    let target = subject_id.trim();
    if target.is_empty() {
        return None;
    }
    let data = search_response.get("data")?;
    let items = data
        .get("items")
        .or_else(|| data.get("list"))
        .and_then(Value::as_array)?;
    for item in items {
        let id = text_id(item.get("subjectId"))
            .filter(|s| !s.is_empty())
            .or_else(|| text_id(item.get("id")));
        if id.as_deref() != Some(target) {
            continue;
        }
        let detail = val_str(item, "detailPath").or_else(|| val_str(item, "detailUrl"));
        if let Some(path) = detail_path_from_detail_url(detail.as_deref()) {
            return Some(path);
        }
    }
    None
}

pub fn parse_play(root: &Value, season: usize, episode: usize) -> WebPlay {
    if let Some(code) = root.get("code").and_then(json_i64) {
        if code != 0 && code != 200 {
            return WebPlay {
                streams: Vec::new(),
                restricted: false,
            };
        }
    }
    let data = root.get("data").unwrap_or(root);
    if data
        .get("hasResource")
        .and_then(Value::as_bool)
        .is_some_and(|has| !has)
    {
        return WebPlay {
            streams: Vec::new(),
            restricted: false,
        };
    }
    if flag_true(data, "limited") || flag_true(data, "vipLocked") {
        return WebPlay {
            streams: Vec::new(),
            restricted: true,
        };
    }
    let Some(array) = data.get("streams").and_then(Value::as_array) else {
        return WebPlay {
            streams: Vec::new(),
            restricted: false,
        };
    };

    let mut streams: Vec<WebStream> = Vec::new();
    let mut seen_urls = HashSet::new();
    for stream in array {
        if flag_true(stream, "vipLocked") || has_drm(stream.get("drm")) {
            continue;
        }
        let codec_raw = val_str(stream, "codecName");
        if let Some(ref c) = codec_raw {
            let norm = c.trim().to_ascii_lowercase().replace('.', "");
            if !norm.is_empty() && !matches!(norm.as_str(), "h264" | "avc" | "h265" | "hevc") {
                continue;
            }
        }
        if episode_mismatch(stream, season, episode) {
            continue;
        }
        let Some(raw_url) = val_str(stream, "url")
            .or_else(|| val_str(stream, "playUrl"))
            .or_else(|| val_str(stream, "src"))
        else {
            continue;
        };
        let url = raw_url.trim().to_string();
        let size_bytes = json_u64(stream, "size").filter(|&s| s > 0);
        let duration_secs = json_u64(stream, "duration").filter(|&d| d > 0);
        if !is_https_url(&url)
            || is_placeholder_url(&url)
            || adapt::is_trap_video_entry(&url, duration_secs, size_bytes)
        {
            continue;
        }
        if !seen_urls.insert(url.clone()) {
            continue;
        }
        let resolution = resolution_of(stream);
        let quality = resolution
            .map(|r| format!("{r}p"))
            .or_else(|| val_str(stream, "quality").filter(|s| !s.trim().is_empty()))
            .or_else(|| val_str(stream, "label").filter(|s| !s.trim().is_empty()))
            .unwrap_or_else(|| "Source".to_string());
        let id = text_id(stream.get("id")).unwrap_or_default();
        let codec = codec_raw.and_then(|s| {
            let trimmed = s.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        });
        streams.push(WebStream {
            id,
            url,
            quality,
            resolution: resolution.unwrap_or(0),
            size_bytes,
            duration_secs,
            codec,
        });
    }

    streams.sort_by(|a, b| {
        b.resolution
            .cmp(&a.resolution)
            .then_with(|| b.size_bytes.unwrap_or(0).cmp(&a.size_bytes.unwrap_or(0)))
    });
    streams.truncate(8);
    WebPlay {
        streams,
        restricted: false,
    }
}

/// Parses direct MP4 entries and optional captions from `/wefeed-h5-bff/web/subject/download`.
pub fn parse_h5_download(root: &Value, season: usize, episode: usize) -> (Vec<WebStream>, Vec<SubtitleOption>) {
    if let Some(code) = root.get("code").and_then(json_i64) {
        if code != 0 && code != 200 {
            return (Vec::new(), Vec::new());
        }
    }
    let data = root.get("data").unwrap_or(root);
    let captions = parse_captions(data);
    let Some(array) = data
        .get("downloads")
        .or_else(|| data.get("streams"))
        .and_then(Value::as_array)
    else {
        return (Vec::new(), captions);
    };

    let mut streams: Vec<WebStream> = Vec::new();
    let mut seen_urls = HashSet::new();
    for item in array {
        if flag_true(item, "vipLocked") || has_drm(item.get("drm")) {
            continue;
        }
        if episode_mismatch(item, season, episode) {
            continue;
        }
        let Some(raw_url) = val_str(item, "url")
            .or_else(|| val_str(item, "resourceLink"))
            .or_else(|| val_str(item, "sourceUrl"))
        else {
            continue;
        };
        let url = raw_url.trim().to_string();
        let size_bytes = json_u64(item, "size").filter(|&s| s > 0);
        let duration_secs = json_u64(item, "duration").filter(|&d| d > 0);
        if !is_https_url(&url)
            || is_placeholder_url(&url)
            || adapt::is_trap_video_entry(&url, duration_secs, size_bytes)
        {
            continue;
        }
        if !seen_urls.insert(url.clone()) {
            continue;
        }
        let resolution = resolution_of(item);
        let quality = resolution
            .map(|r| format!("{r}p"))
            .or_else(|| val_str(item, "quality").filter(|s| !s.trim().is_empty()))
            .unwrap_or_else(|| "Source".to_string());
        let id = text_id(item.get("id")).unwrap_or_default();
        let codec = val_str(item, "codecName").and_then(|s| {
            let trimmed = s.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        });
        streams.push(WebStream {
            id,
            url,
            quality,
            resolution: resolution.unwrap_or(0),
            size_bytes,
            duration_secs,
            codec,
        });
    }

    streams.sort_by(|a, b| {
        b.resolution
            .cmp(&a.resolution)
            .then_with(|| b.size_bytes.unwrap_or(0).cmp(&a.size_bytes.unwrap_or(0)))
    });
    streams.truncate(8);
    (streams, captions)
}

pub fn build_h5_spa_referer(subject_id: &str, detail_path: &str) -> String {
    format!(
        "{H5_WEB_BASE}/spa/videoPlayPage/movies/{detail_path}?id={}&type=/movie/detail",
        enc_id(subject_id)
    )
}

pub fn parse_captions(root: &Value) -> Vec<SubtitleOption> {
    let data = root.get("data").unwrap_or(root);
    let Some(array) = data.get("captions").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut captions = Vec::new();
    let mut seen_urls = HashSet::new();
    for item in array {
        let Some(raw_url) = val_str(item, "url").or_else(|| val_str(item, "src")) else {
            continue;
        };
        let url = raw_url.trim().to_string();
        if !is_https_url(&url) || !seen_urls.insert(url.clone()) {
            continue;
        }
        let lan = val_str(item, "lan")
            .or_else(|| val_str(item, "lang"))
            .or_else(|| val_str(item, "language"))
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "und".to_string());
        let name = val_str(item, "lanName")
            .or_else(|| val_str(item, "label"))
            .or_else(|| val_str(item, "name"))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or(lan);
        captions.push(SubtitleOption { name, url });
    }
    captions
}

/// Fetches direct MP4 streams and captions from the public MovieBox H5 web API
/// (`https://h5-api.aoneroom.com/wefeed-h5api-bff/subject/play`) using a guest
/// Bearer token bootstrapped from `/wefeed-h5api-bff/home`.
///
/// Returned releases carry `Referer: https://movieboxhd.net/`, `Origin: https://movieboxhd.net`,
/// and `User-Agent: MovieBoxPro/16.2.1 (Android 14; com.community.mbox.in)` so the CDN does not
/// answer HTTP 429 during playback or download.
pub async fn fetch_episode_releases(
    client: &MovieBoxClient,
    subject_id: &str,
    season: usize,
    episode: usize,
    detail_url_hint: Option<&str>,
    title_hint: Option<&str>,
) -> Vec<(Release, Option<u64>)> {
    if subject_id.trim().is_empty() || client.uses_custom_hosts() {
        return Vec::new();
    }

    let cache_key = format!("{subject_id}:{season}:{episode}");
    if let Some((is_h5, cached)) = client.cached_website_streams(&cache_key) {
        return if is_h5 {
            h5_streams_to_releases(&cached, season, episode)
        } else {
            streams_to_releases(&cached, season, episode)
        };
    }

    let Some(detail_path) =
        resolve_detail_path(client, subject_id, detail_url_hint, title_hint).await
    else {
        return Vec::new();
    };

    // 1. Try token-free h5.aoneroom.com/wefeed-h5-bff/web endpoints (play -> download).
    if let Some((h5_streams, h5_captions)) =
        fetch_h5_web_streams(client, subject_id, season, episode, &detail_path).await
    {
        log::info!(
            "moviebox h5 web playback resolved {} stream(s) for {subject_id} s{season}e{episode}",
            h5_streams.len()
        );
        client.cache_website_streams(&cache_key, true, h5_streams.clone());
        if !h5_captions.is_empty() {
            client.cache_website_captions(&cache_key, h5_captions);
        } else if let Some(stream_id) = h5_streams
            .first()
            .map(|s| s.id.as_str())
            .filter(|id| !id.is_empty())
        {
            let spa_referer = build_h5_spa_referer(subject_id, &detail_path);
            let caps =
                fetch_h5_web_captions(client, subject_id, &detail_path, stream_id, &spa_referer)
                    .await;
            if !caps.is_empty() {
                client.cache_website_captions(&cache_key, caps);
            }
        }
        return h5_streams_to_releases(&h5_streams, season, episode);
    }

    // 2. Fallback to guest-Bearer h5-api.aoneroom.com/wefeed-h5api-bff/subject/play.
    let play_path = build_play_path(subject_id, season, episode, &detail_path);
    let Some(play_json) = web_request_json(client, &play_path, Some(&detail_path), None).await
    else {
        return Vec::new();
    };

    let play = parse_play(&play_json, season, episode);
    if play.streams.is_empty() {
        log::info!(
            "moviebox web playback returned no full streams for {subject_id} s{season}e{episode} (restricted={})",
            play.restricted
        );
        return Vec::new();
    }

    log::info!(
        "moviebox web playback resolved {} stream(s) for {subject_id} s{season}e{episode}",
        play.streams.len()
    );
    client.cache_website_streams(&cache_key, false, play.streams.clone());

    if let Some(stream_id) = play
        .streams
        .first()
        .map(|s| s.id.as_str())
        .filter(|id| !id.is_empty())
    {
        let caption_path = build_caption_path(subject_id, stream_id);
        if let Some(cap_json) =
            web_request_json(client, &caption_path, Some(&detail_path), None).await
        {
            let captions = parse_captions(&cap_json);
            if !captions.is_empty() {
                client.cache_website_captions(&cache_key, captions);
            }
        }
    }

    streams_to_releases(&play.streams, season, episode)
}

/// Fetches captions from `/wefeed-h5api-bff/subject/caption` on demand when not already cached.
pub async fn fetch_episode_captions(
    client: &MovieBoxClient,
    subject_id: &str,
    season: usize,
    episode: usize,
    stream_id_hint: Option<&str>,
) -> Vec<SubtitleOption> {
    if subject_id.trim().is_empty() || client.uses_custom_hosts() {
        return Vec::new();
    }

    let cache_key = format!("{subject_id}:{season}:{episode}");
    if let Some(cached) = client.cached_website_captions(&cache_key) {
        return cached;
    }

    let detail_path = client
        .cached_website_detail_url(subject_id)
        .and_then(|raw| detail_path_from_detail_url(Some(&raw)));
    let stream_id = stream_id_hint
        .map(str::trim)
        .filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
        .map(ToString::to_string)
        .or_else(|| {
            client
                .cached_website_streams(&cache_key)
                .and_then(|(_, list)| list.into_iter().find(|s| !s.id.is_empty()).map(|s| s.id))
        });

    let Some(stream_id) = stream_id else {
        return Vec::new();
    };

    if let Some(ref dp) = detail_path {
        let spa_referer = build_h5_spa_referer(subject_id, dp);
        let h5_caps = fetch_h5_web_captions(client, subject_id, dp, &stream_id, &spa_referer).await;
        if !h5_caps.is_empty() {
            client.cache_website_captions(&cache_key, h5_caps.clone());
            return h5_caps;
        }
    }

    let caption_path = build_caption_path(subject_id, &stream_id);
    let Some(cap_json) =
        web_request_json(client, &caption_path, detail_path.as_deref(), None).await
    else {
        return Vec::new();
    };

    let captions = parse_captions(&cap_json);
    if !captions.is_empty() {
        client.cache_website_captions(&cache_key, captions.clone());
    }
    captions
}

async fn resolve_detail_path(
    client: &MovieBoxClient,
    subject_id: &str,
    detail_url_hint: Option<&str>,
    title_hint: Option<&str>,
) -> Option<String> {
    if let Some(cached) = client.cached_website_detail_url(subject_id) {
        if let Some(path) = detail_path_from_detail_url(Some(&cached)) {
            return Some(path);
        }
    }

    if let Some(path) = detail_path_from_detail_url(detail_url_hint) {
        client.cache_website_detail_url(subject_id, path.clone());
        return Some(path);
    }

    if let Some(path) = fetch_h5_web_detail_path(client, subject_id).await {
        client.cache_website_detail_url(subject_id, path.clone());
        return Some(path);
    }

    if let Some(title) = title_hint.map(str::trim).filter(|t| !t.is_empty()) {
        if let Some(path) = web_search_detail_path(client, subject_id, title).await {
            client.cache_website_detail_url(subject_id, path.clone());
            return Some(path);
        }
    }

    None
}

async fn web_search_detail_path(
    client: &MovieBoxClient,
    subject_id: &str,
    title: &str,
) -> Option<String> {
    for keyword in search_keywords(title) {
        let body = build_search_body(&keyword);
        let Some(json) = web_request_json(client, WEB_SEARCH_PATH, None, Some(&body)).await else {
            continue;
        };
        if let Some(path) = detail_path_for_subject(&json, subject_id) {
            log::info!("moviebox web search resolved detailPath for {subject_id}");
            return Some(path);
        }
    }
    None
}

async fn web_bearer(client: &MovieBoxClient, force_new: bool) -> Option<String> {
    if !force_new {
        if let Some(cached) = client.cached_web_bearer() {
            return Some(cached);
        }
    }

    let _guard = client.web_bearer_lock().lock().await;
    if !force_new {
        if let Some(cached) = client.cached_web_bearer() {
            return Some(cached);
        }
    } else {
        client.clear_web_bearer();
    }

    let url = format!("{WEB_API}{WEB_HOME_PATH}");
    let resp = match client
        .http_client()
        .get(&url)
        .timeout(WEBSITE_LOOKUP_TIMEOUT)
        .header(reqwest::header::ACCEPT, "application/json")
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .header("X-Client-Info", WEB_CLIENT_INFO)
        .header("X-Request-Lang", "en")
        .header("x-site-domain", "")
        .header(reqwest::header::REFERER, WEB_REFERER_ROOT)
        .header(reqwest::header::ORIGIN, WEB_ORIGIN)
        .header(reqwest::header::USER_AGENT, WEB_USER_AGENT)
        .header("X-Client-Token", web_client_token(current_epoch_ms()))
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        Ok(r) => {
            log::warn!("moviebox web guest token HTTP {}", r.status().as_u16());
            return None;
        }
        Err(error) => {
            log::warn!("moviebox web guest token failed: {error}");
            return None;
        }
    };

    let x_user = resp.headers().get("x-user")?.to_str().ok()?;
    let parsed: Value = serde_json::from_str(x_user).ok()?;
    let token = parsed
        .get("token")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|t| !t.is_empty())?
        .to_string();

    client.cache_web_bearer(token.clone());
    Some(token)
}

async fn web_request_json(
    client: &MovieBoxClient,
    path_with_query: &str,
    detail_path: Option<&str>,
    post_body: Option<&Value>,
) -> Option<Value> {
    let mut bearer = web_bearer(client, false).await?;
    let referer = match detail_path.filter(|p| !p.is_empty()) {
        Some(path) => format!("{WEB_ORIGIN}/detail/{path}"),
        None => WEB_REFERER_ROOT.to_string(),
    };
    let url = format!("{WEB_API}{path_with_query}");

    for attempt in 0..2 {
        let mut req = if let Some(body) = post_body {
            client
                .http_client()
                .post(&url)
                .header(
                    reqwest::header::CONTENT_TYPE,
                    "application/json;charset=UTF-8",
                )
                .body(body.to_string())
        } else {
            client
                .http_client()
                .get(&url)
                .header(reqwest::header::CONTENT_TYPE, "application/json")
        };

        req = req
            .timeout(WEBSITE_LOOKUP_TIMEOUT)
            .header(reqwest::header::ACCEPT, "application/json")
            .header("X-Client-Info", WEB_CLIENT_INFO)
            .header("X-Request-Lang", "en")
            .header("x-site-domain", "")
            .header(reqwest::header::REFERER, &referer)
            .header(reqwest::header::ORIGIN, WEB_ORIGIN)
            .header(reqwest::header::USER_AGENT, WEB_USER_AGENT)
            .header(reqwest::header::AUTHORIZATION, format!("Bearer {bearer}"));

        let resp = match req.send().await {
            Ok(r) => r,
            Err(error) => {
                log::warn!("moviebox web API request failed: {error}");
                return None;
            }
        };

        let status = resp.status();
        let body = match resp.text().await {
            Ok(b) => b,
            Err(error) => {
                log::warn!("moviebox web API body read failed: {error}");
                return None;
            }
        };

        let unauthorized = status.as_u16() == 401
            || body.contains("JWT token has expired")
            || body.contains("\"code\":401")
            || body.contains("\"code\": 401")
            || body.contains("\"code\":441")
            || body.contains("\"code\": 441");

        if unauthorized && attempt == 0 {
            bearer = web_bearer(client, true).await?;
            continue;
        }

        if !status.is_success() {
            log::warn!("moviebox web API {path_with_query}: HTTP {}", status.as_u16());
            return None;
        }

        return serde_json::from_str(&body).ok();
    }

    None
}

async fn h5_web_get_json(client: &MovieBoxClient, url: &str, referer: &str) -> Option<Value> {
    let resp = match client
        .http_client()
        .get(url)
        .timeout(WEBSITE_LOOKUP_TIMEOUT)
        .header(reqwest::header::USER_AGENT, H5_MOBILE_USER_AGENT)
        .header(reqwest::header::ACCEPT, "application/json")
        .header(reqwest::header::REFERER, referer)
        .header("X-No-High-Risk-Restrict", "1")
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        Ok(r) => {
            log::debug!("moviebox h5 web GET HTTP {} for {}", r.status().as_u16(), url);
            return None;
        }
        Err(error) => {
            log::debug!("moviebox h5 web GET failed: {error}");
            return None;
        }
    };
    let body = resp.text().await.ok()?;
    serde_json::from_str(&body).ok()
}

async fn fetch_h5_web_detail_path(client: &MovieBoxClient, subject_id: &str) -> Option<String> {
    let url = format!(
        "{H5_WEB_BASE}{H5_WEB_DETAIL_PATH}?subjectId={}",
        enc_id(subject_id)
    );
    let json = h5_web_get_json(client, &url, H5_WEB_REFERER_ROOT).await?;
    let data = json.get("data").unwrap_or(&json);
    let raw = data
        .get("subject")
        .and_then(|s| val_str(s, "detailPath").or_else(|| val_str(s, "detailUrl")))
        .or_else(|| val_str(data, "detailPath"))
        .or_else(|| val_str(data, "detailUrl"));
    detail_path_from_detail_url(raw.as_deref())
}

fn h5_se_ep_attempts(season: usize, episode: usize) -> Vec<(usize, usize)> {
    let mut attempts = vec![(season, episode)];
    if season == 0 && episode == 0 {
        attempts.push((1, 1));
    } else if season == 1 && episode == 1 {
        attempts.push((0, 0));
    }
    attempts
}

async fn fetch_h5_web_streams(
    client: &MovieBoxClient,
    subject_id: &str,
    season: usize,
    episode: usize,
    detail_path: &str,
) -> Option<(Vec<WebStream>, Vec<SubtitleOption>)> {
    let spa_referer = build_h5_spa_referer(subject_id, detail_path);
    let encoded_id = enc_id(subject_id);
    let encoded_dp = enc_id(detail_path);

    for (se, ep) in h5_se_ep_attempts(season, episode) {
        let play_url = format!(
            "{H5_WEB_BASE}{H5_WEB_PLAY_PATH}?subjectId={encoded_id}&se={se}&ep={ep}&detail_path={encoded_dp}"
        );
        if let Some(play_json) = h5_web_get_json(client, &play_url, &spa_referer).await {
            let play = parse_play(&play_json, se, ep);
            if !play.streams.is_empty() {
                return Some((play.streams, Vec::new()));
            }
        }
    }

    for (se, ep) in h5_se_ep_attempts(season, episode) {
        let dl_url = format!(
            "{H5_WEB_BASE}{H5_WEB_DOWNLOAD_PATH}?subjectId={encoded_id}&se={se}&ep={ep}&detail_path={encoded_dp}"
        );
        if let Some(dl_json) = h5_web_get_json(client, &dl_url, &spa_referer).await {
            let (streams, captions) = parse_h5_download(&dl_json, se, ep);
            if !streams.is_empty() {
                return Some((streams, captions));
            }
        }
    }

    None
}

async fn fetch_h5_web_captions(
    client: &MovieBoxClient,
    subject_id: &str,
    detail_path: &str,
    stream_id: &str,
    spa_referer: &str,
) -> Vec<SubtitleOption> {
    let url = format!(
        "{H5_WEB_BASE}{H5_WEB_CAPTION_PATH}?format=MP4&id={}&subjectId={}&detail_path={}",
        enc_id(stream_id),
        enc_id(subject_id),
        enc_id(detail_path)
    );
    let Some(json) = h5_web_get_json(client, &url, spa_referer).await else {
        return Vec::new();
    };
    parse_captions(&json)
}

fn h5_streams_to_releases(
    streams: &[WebStream],
    season: usize,
    episode: usize,
) -> Vec<(Release, Option<u64>)> {
    streams
        .iter()
        .map(|stream| {
            let filename = match stream.codec.as_deref() {
                Some(c) => format!("MovieBox H5 {} ({c})", stream.quality),
                None => format!("MovieBox H5 {}", stream.quality),
            };
            let release = Release {
                provider: ProviderKind::MovieBox,
                filename,
                quality: Some(stream.quality.clone()),
                codec: stream.codec.clone(),
                language: None,
                size_bytes: stream.size_bytes,
                season: (season > 0).then_some(season),
                episode: (episode > 0).then_some(episode),
                mirrors: vec![SourceMirror {
                    label: "MovieBox H5".to_string(),
                    resolver_url: stream.url.clone(),
                    headers: vec![
                        ("Referer".to_string(), H5_CDN_PRIMARY_REFERER.to_string()),
                        ("User-Agent".to_string(), H5_MOBILE_USER_AGENT.to_string()),
                    ],
                    direct_file: true,
                }],
                resource_id: (!stream.id.is_empty()).then(|| stream.id.clone()),
            };
            (release, stream.duration_secs)
        })
        .collect()
}

fn streams_to_releases(
    streams: &[WebStream],
    season: usize,
    episode: usize,
) -> Vec<(Release, Option<u64>)> {
    streams
        .iter()
        .map(|stream| {
            let filename = match stream.codec.as_deref() {
                Some(c) => format!("MovieBox Web {} ({c})", stream.quality),
                None => format!("MovieBox Web {}", stream.quality),
            };
            let release = Release {
                provider: ProviderKind::MovieBox,
                filename,
                quality: Some(stream.quality.clone()),
                codec: stream.codec.clone(),
                language: None,
                size_bytes: stream.size_bytes,
                season: (season > 0).then_some(season),
                episode: (episode > 0).then_some(episode),
                mirrors: vec![SourceMirror {
                    label: "MovieBox Web".to_string(),
                    resolver_url: stream.url.clone(),
                    headers: vec![
                        ("Referer".to_string(), WEB_REFERER_ROOT.to_string()),
                        ("Origin".to_string(), WEB_ORIGIN.to_string()),
                        ("User-Agent".to_string(), MEDIA_USER_AGENT.to_string()),
                    ],
                    direct_file: true,
                }],
                resource_id: (!stream.id.is_empty()).then(|| stream.id.clone()),
            };
            (release, stream.duration_secs)
        })
        .collect()
}

fn val_str(obj: &Value, key: &str) -> Option<String> {
    let value = obj.get(key)?;
    match value {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn text_id(value: Option<&Value>) -> Option<String> {
    let value = value?;
    let raw = match value {
        Value::Null => return None,
        Value::String(s) => s.trim().to_string(),
        Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                u.to_string()
            } else if let Some(i) = n.as_i64() {
                i.to_string()
            } else {
                n.to_string()
            }
        }
        _ => return None,
    };
    (!raw.is_empty() && raw.len() <= 64 && raw.bytes().all(|b| b.is_ascii_digit())).then_some(raw)
}

fn flag_true(obj: &Value, key: &str) -> bool {
    let Some(value) = obj.get(key) else {
        return false;
    };
    match value {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_i64() == Some(1),
        Value::String(s) => s.trim().eq_ignore_ascii_case("true"),
        _ => false,
    }
}

fn has_drm(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

fn episode_mismatch(stream: &Value, season: usize, episode: usize) -> bool {
    if episode > 0 {
        if let Some(ep) = first_number(stream, &["episode", "episodeNumber", "ep"]) {
            if ep != episode as i64 {
                return true;
            }
        }
    }
    if season > 0 {
        if let Some(se) = first_number(stream, &["season", "seasonNumber", "se"]) {
            if se != season as i64 {
                return true;
            }
        }
    }
    false
}

fn first_number(stream: &Value, keys: &[&str]) -> Option<i64> {
    for key in keys {
        if let Some(v) = stream.get(*key).and_then(json_i64) {
            return Some(v);
        }
    }
    None
}

fn json_i64(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_u64().and_then(|n| i64::try_from(n).ok()))
        .or_else(|| {
            value
                .as_str()
                .and_then(|s| s.trim().parse::<f64>().ok())
                .map(|f| f as i64)
        })
}

fn json_u64(value: &Value, key: &str) -> Option<u64> {
    value.get(key).and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_i64().and_then(|n| u64::try_from(n).ok()))
            .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
    })
}

fn resolution_of(stream: &Value) -> Option<u64> {
    if let Some(r) = first_number(stream, &["resolution"]).filter(|&n| (1..=4320).contains(&n)) {
        return Some(r as u64);
    }
    if let Some(raw) = stream.get("resolutions").and_then(Value::as_str) {
        let best = raw
            .split(',')
            .filter_map(|part| {
                part.trim()
                    .trim_end_matches(['p', 'P'])
                    .parse::<u64>()
                    .ok()
            })
            .filter(|&n| (1..=4320).contains(&n))
            .max();
        if best.is_some() {
            return best;
        }
    }
    if let Some(arr) = stream.get("resolutions").and_then(Value::as_array) {
        let best = arr
            .iter()
            .filter_map(|item| {
                item.as_u64()
                    .or_else(|| item.as_i64().and_then(|n| u64::try_from(n).ok()))
                    .or_else(|| {
                        item.as_str()
                            .and_then(|s| s.trim().trim_end_matches(['p', 'P']).parse::<u64>().ok())
                    })
            })
            .filter(|&n| (1..=4320).contains(&n))
            .max();
        if best.is_some() {
            return best;
        }
    }
    if let Some(raw) = val_str(stream, "quality") {
        if let Ok(n) = raw.trim().trim_end_matches(['p', 'P']).parse::<u64>() {
            if (1..=4320).contains(&n) {
                return Some(n);
            }
        }
    }
    first_number(stream, &["height"])
        .filter(|&n| (1..=4320).contains(&n))
        .map(|n| n as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn generates_web_client_token_from_reversed_seconds() {
        let token = web_client_token(1_700_000_000_000);
        let expected_hash = crate::cache::md5_hex_bytes(b"0000000071");
        assert_eq!(token, format!("1700000000,{expected_hash}"));
    }

    #[test]
    fn extracts_detail_path_from_url_and_slug() {
        assert_eq!(
            detail_path_from_detail_url(Some(
                "https://movieboxhd.net/detail/call-me-bae-hindi-Ig3hyhM07l4?id=1"
            )),
            Some("call-me-bae-hindi-Ig3hyhM07l4".to_string())
        );
        assert_eq!(
            detail_path_from_detail_url(Some("call-me-bae-hindi-Ig3hyhM07l4")),
            Some("call-me-bae-hindi-Ig3hyhM07l4".to_string())
        );
        assert_eq!(detail_path_from_detail_url(Some("bad path/with spaces")), None);
    }

    #[test]
    fn strips_tags_for_web_search_keywords() {
        assert_eq!(
            search_keywords("Call Me Bae [Hindi] (2024)"),
            vec![
                "Call Me Bae [Hindi] (2024)".to_string(),
                "Call Me Bae".to_string()
            ]
        );
    }

    #[test]
    fn matches_detail_path_for_exact_subject_id() {
        let resp = json!({
            "data": {
                "items": [
                    {"subjectId": "111", "detailPath": "wrong-slug"},
                    {"subjectId": 222, "detailUrl": "https://movieboxhd.net/detail/right-slug-abc"}
                ]
            }
        });
        assert_eq!(
            detail_path_for_subject(&resp, "222"),
            Some("right-slug-abc".to_string())
        );
        assert_eq!(detail_path_for_subject(&resp, "333"), None);
    }

    #[test]
    fn parses_web_play_filters_placeholders_and_sets_media_headers() {
        let payload = json!({
            "code": 0,
            "data": {
                "hasResource": true,
                "streams": [
                    {
                        "id": "998877",
                        "url": "https://cdn.example.com/movie-1080p.mp4",
                        "resolutions": "1080",
                        "size": "1500000000",
                        "duration": 7200,
                        "codecName": "H.264"
                    },
                    {
                        "id": "112233",
                        "url": "https://macdn.aoneroom.com/other/2026/b164fbfb4347792950bdfbfb563d39d9.mp4",
                        "resolutions": "720",
                        "size": "1000"
                    },
                    {
                        "id": "445566",
                        "url": "https://cdn.example.com/movie-drm.mp4",
                        "resolutions": "1080",
                        "drm": true
                    }
                ]
            }
        });
        let play = parse_play(&payload, 0, 0);
        assert!(!play.restricted);
        assert_eq!(play.streams.len(), 1);
        let releases = streams_to_releases(&play.streams, 0, 0);
        assert_eq!(releases.len(), 1);
        let (rel, dur) = &releases[0];
        assert_eq!(rel.quality.as_deref(), Some("1080p"));
        assert_eq!(rel.size_bytes, Some(1_500_000_000));
        assert_eq!(*dur, Some(7200));
        assert_eq!(rel.resource_id.as_deref(), Some("998877"));
        assert!(rel.mirrors[0].direct_file);
        assert!(rel.mirrors[0]
            .headers
            .iter()
            .any(|(k, v)| k == "Referer" && v == WEB_REFERER_ROOT));
        assert!(rel.mirrors[0]
            .headers
            .iter()
            .any(|(k, v)| k == "Origin" && v == WEB_ORIGIN));
        assert!(rel.mirrors[0]
            .headers
            .iter()
            .any(|(k, v)| k == "User-Agent" && v == MEDIA_USER_AGENT));
    }

    #[test]
    fn parses_web_captions_deduplicating_by_url() {
        let payload = json!({
            "data": {
                "captions": [
                    {"lan": "en", "lanName": "English", "url": "https://cdn.example.com/en.srt"},
                    {"lan": "en", "lanName": "English Dup", "url": "https://cdn.example.com/en.srt"},
                    {"lan": "hi", "url": "https://cdn.example.com/hi.srt"},
                    {"lan": "bad", "url": "http://insecure.example.com/bad.srt"}
                ]
            }
        });
        let caps = parse_captions(&payload);
        assert_eq!(caps.len(), 2);
        assert_eq!(caps[0].name, "English");
        assert_eq!(caps[1].name, "hi");
    }

    #[test]
    fn rejects_short_small_trap_clip_even_on_unknown_host() {
        let payload = json!({
            "code": 0,
            "data": {
                "hasResource": true,
                "streams": [
                    {
                        "id": "1",
                        "url": "https://cdn.example.com/rotated-trap.mp4",
                        "resolutions": "720",
                        "size": "1500000",
                        "duration": 15
                    },
                    {
                        "id": "2",
                        "url": "https://cdn.example.com/real-movie.mp4",
                        "resolutions": "1080",
                        "size": "950000000",
                        "duration": 6400
                    }
                ]
            }
        });
        let play = parse_play(&payload, 0, 0);
        assert_eq!(play.streams.len(), 1);
        assert_eq!(play.streams[0].id, "2");
    }

    #[test]
    fn parses_h5_download_bundle_with_captions_and_filters_traps() {
        let payload = json!({
            "code": 0,
            "data": {
                "downloads": [
                    {
                        "id": "101",
                        "url": "https://cdn.example.com/dl-720p.mp4",
                        "resolution": 720,
                        "size": "750000000",
                        "duration": 5400
                    },
                    {
                        "id": "102",
                        "url": "https://cdn.example.com/trap.mp4",
                        "resolution": 480,
                        "size": "500000",
                        "duration": 20
                    }
                ],
                "captions": [
                    {"lan": "en", "lanName": "English", "url": "https://cdn.example.com/sub.srt"}
                ]
            }
        });
        let (streams, captions) = parse_h5_download(&payload, 0, 0);
        assert_eq!(streams.len(), 1);
        assert_eq!(streams[0].quality, "720p");
        assert_eq!(captions.len(), 1);
        assert_eq!(captions[0].name, "English");
        assert_eq!(h5_se_ep_attempts(0, 0), vec![(0, 0), (1, 1)]);
        assert_eq!(h5_se_ep_attempts(1, 1), vec![(1, 1), (0, 0)]);
        assert_eq!(h5_se_ep_attempts(2, 3), vec![(2, 3)]);
    }
}
