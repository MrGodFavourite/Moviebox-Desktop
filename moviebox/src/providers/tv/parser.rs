use super::models::Channel;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub struct M3UParser {
    cache_dir: PathBuf,
    client: reqwest::Client,
}

impl Default for M3UParser {
    fn default() -> Self {
        Self::new()
    }
}

const MAX_PLAYLIST_BYTES: usize = 15 * 1024 * 1024;
const MAX_CHANNELS: usize = 100_000;
const MAX_FALLBACK_URLS: usize = 4;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct PlaylistCacheMeta {
    etag: Option<String>,
    last_modified: Option<String>,
}

impl M3UParser {
    pub fn new() -> Self {
        let cache_dir = crate::config::cache_dir().join("tv_playlists");
        std::fs::create_dir_all(&cache_dir).ok();
        let client = crate::net::build_http_client(|| {
            crate::net::http_client_builder()
                .connect_timeout(std::time::Duration::from_secs(10))
                .timeout(std::time::Duration::from_secs(30))
        });
        Self { cache_dir, client }
    }

    pub async fn fetch_playlist(
        &self,
        url: &str,
    ) -> Result<Vec<Channel>, Box<dyn std::error::Error + Send + Sync>> {
        self.fetch_playlist_with_options(url, "", false).await
    }

    pub async fn fetch_playlist_with_options(
        &self,
        url: &str,
        source_label: &str,
        force_refresh: bool,
    ) -> Result<Vec<Channel>, Box<dyn std::error::Error + Send + Sync>> {
        let trimmed = url.trim().trim_matches(|c| c == '"' || c == '\'').trim();
        let is_remote = crate::net::is_http_url(trimmed);
        let content = if is_remote {
            let file_path = self.cache_dir.join(cache_filename(trimmed));
            let meta_path = self.cache_dir.join(cache_meta_filename(trimmed));
            let has_cached = tokio::fs::try_exists(&file_path).await.unwrap_or(false);
            let mut cache_fresh = false;

            if has_cached && !force_refresh {
                if let Ok(metadata) = tokio::fs::metadata(&file_path).await {
                    if let Ok(modified) = metadata.modified() {
                        if let Ok(duration) = SystemTime::now().duration_since(modified) {
                            if duration.as_secs() < 24 * 3600 {
                                cache_fresh = true;
                            }
                        }
                    }
                }
            }

            if !cache_fresh {
                let meta = load_cache_meta(&meta_path).await;
                let mut req = self.client.get(trimmed);
                if has_cached {
                    if let Some(etag) = meta.etag.as_deref().filter(|s| !s.is_empty()) {
                        req = req.header(reqwest::header::IF_NONE_MATCH, etag);
                    }
                    if let Some(lm) = meta.last_modified.as_deref().filter(|s| !s.is_empty()) {
                        req = req.header(reqwest::header::IF_MODIFIED_SINCE, lm);
                    }
                }
                let resp = req.send().await?;
                if resp.status() == reqwest::StatusCode::NOT_MODIFIED && has_cached {
                    if let Ok(cached_body) = tokio::fs::read_to_string(&file_path).await {
                        // Touch cached body to refresh 24h TTL window.
                        let _ = crate::cache::atomic_write_file_async(
                            &file_path,
                            cached_body.as_bytes(),
                        )
                        .await;
                        cached_body
                    } else {
                        let resp = self.client.get(trimmed).send().await?.error_for_status()?;
                        fetch_and_store_remote(resp, &file_path, &meta_path).await?
                    }
                } else {
                    let resp = resp.error_for_status()?;
                    fetch_and_store_remote(resp, &file_path, &meta_path).await?
                }
            } else {
                match tokio::fs::read_to_string(&file_path).await {
                    Ok(content) => content,
                    Err(_) => {
                        let _ = tokio::fs::remove_file(&file_path).await;
                        let resp = self.client.get(trimmed).send().await?.error_for_status()?;
                        fetch_and_store_remote(resp, &file_path, &meta_path).await?
                    }
                }
            }
        } else {
            let path = if let Some(stripped) = trimmed
                .strip_prefix("~/")
                .or_else(|| trimmed.strip_prefix("~\\"))
            {
                dirs::home_dir()
                    .map(|h| h.join(stripped))
                    .unwrap_or_else(|| std::path::PathBuf::from(trimmed))
            } else if trimmed == "~" {
                dirs::home_dir().unwrap_or_else(|| std::path::PathBuf::from(trimmed))
            } else {
                std::path::PathBuf::from(trimmed)
            };
            let metadata = tokio::fs::metadata(&path)
                .await
                .map_err(|error| format!("failed to read playlist file {}: {error}", trimmed))?;
            if metadata.len() as usize > MAX_PLAYLIST_BYTES {
                return Err("local playlist exceeds maximum 15MB size limit".into());
            }
            tokio::fs::read_to_string(&path)
                .await
                .map_err(|error| format!("failed to read playlist file {}: {error}", trimmed))?
        };

        let mut channels = self.parse_m3u(&content);
        if is_remote && channels.is_empty() && !force_refresh {
            let file_path = self.cache_dir.join(cache_filename(trimmed));
            let meta_path = self.cache_dir.join(cache_meta_filename(trimmed));
            let _ = tokio::fs::remove_file(&file_path).await;
            let _ = tokio::fs::remove_file(&meta_path).await;
            let resp = self.client.get(trimmed).send().await?.error_for_status()?;
            let fresh = fetch_and_store_remote(resp, &file_path, &meta_path).await?;
            channels = self.parse_m3u(&fresh);
        }

        if !source_label.is_empty() {
            for ch in &mut channels {
                if ch.source.is_empty() {
                    ch.source = source_label.to_string();
                }
            }
        }
        Ok(channels)
    }

    pub fn parse_m3u(&self, content: &str) -> Vec<Channel> {
        parse_m3u_content(content)
    }
}

async fn load_cache_meta(meta_path: &Path) -> PlaylistCacheMeta {
    tokio::fs::read_to_string(meta_path)
        .await
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

async fn fetch_and_store_remote(
    resp: reqwest::Response,
    file_path: &Path,
    meta_path: &Path,
) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
    if let Some(cl) = resp.content_length() {
        if cl as usize > MAX_PLAYLIST_BYTES {
            return Err("remote playlist exceeds maximum 15MB size limit".into());
        }
    }
    let meta = PlaylistCacheMeta {
        etag: resp
            .headers()
            .get(reqwest::header::ETAG)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string()),
        last_modified: resp
            .headers()
            .get(reqwest::header::LAST_MODIFIED)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string()),
    };
    let body = read_playlist_capped(resp).await?;
    let _ = crate::cache::atomic_write_file_async(file_path, body.as_bytes()).await;
    if meta.etag.is_some() || meta.last_modified.is_some() {
        if let Ok(meta_json) = serde_json::to_string(&meta) {
            let _ = crate::cache::atomic_write_file_async(meta_path, meta_json.as_bytes()).await;
        }
    }
    Ok(body)
}

/// Splits `url|User-Agent=...&Referer=...` pipe-suffixed stream URLs into
/// `(clean_url, headers)` matching IPTV / Kodi / AnyFilm conventions.
pub fn parse_pipe_headers(raw_url: &str) -> (String, Vec<(String, String)>) {
    let Some((base_url, header_part)) = raw_url.split_once('|') else {
        return (raw_url.trim().to_string(), Vec::new());
    };
    let clean_url = base_url.trim().to_string();
    let mut headers = Vec::new();
    for pair in header_part.split('&') {
        let pair = pair.trim();
        if pair.is_empty() {
            continue;
        }
        let Some((raw_key, raw_val)) = pair.split_once('=') else {
            continue;
        };
        let key = canonical_header_name(raw_key.trim());
        let val = decode_header_value(raw_val.trim().trim_matches('"').trim_matches('\''));
        if !key.is_empty() && !val.is_empty() {
            headers.push((key, val));
        }
    }
    (clean_url, headers)
}

fn canonical_header_name(raw: &str) -> String {
    match raw.to_ascii_lowercase().as_str() {
        "user-agent" | "http-user-agent" | "useragent" => "User-Agent".to_string(),
        "referer" | "referrer" | "http-referrer" | "http-referer" => "Referer".to_string(),
        "origin" | "http-origin" => "Origin".to_string(),
        "cookie" | "http-cookie" => "Cookie".to_string(),
        "authorization" => "Authorization".to_string(),
        _ => raw.to_string(),
    }
}

fn decode_header_value(raw: &str) -> String {
    url::form_urlencoded::parse(format!("v={raw}").as_bytes())
        .next()
        .map(|(_, v)| v.into_owned())
        .unwrap_or_else(|| raw.to_string())
}

fn merge_header(headers: &mut Vec<(String, String)>, name: String, value: String) {
    if name.is_empty() || value.is_empty() {
        return;
    }
    if let Some(existing) = headers
        .iter_mut()
        .find(|(k, _)| k.eq_ignore_ascii_case(&name))
    {
        existing.1 = value;
    } else {
        headers.push((name, value));
    }
}

fn parse_exthttp_headers(raw_json: &str, headers: &mut Vec<(String, String)>) {
    let trimmed = raw_json.trim();
    if !trimmed.starts_with('{') {
        return;
    }
    let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(trimmed)
    else {
        return;
    };
    for (k, v) in map {
        if let Some(val_str) = v.as_str() {
            let clean_val = val_str.trim();
            if !clean_val.is_empty() {
                merge_header(headers, canonical_header_name(k.trim()), clean_val.to_string());
            }
        }
    }
}

pub fn parse_m3u_content(content: &str) -> Vec<Channel> {
    let estimated = content.as_bytes().iter().filter(|&&b| b == b'\n').count() / 2;
    let mut channels = Vec::with_capacity(estimated.clamp(16, MAX_CHANNELS));
    let mut current_channel = Channel::default();

    for line in content.lines() {
        let line = line.trim().trim_start_matches('\u{feff}');
        if line.is_empty() {
            continue;
        }
        if line.starts_with("#EXTINF:") {
            current_channel = Channel::default();
            let tvg_id = extract_attr_slice(line, "tvg-id");
            if !tvg_id.is_empty() {
                current_channel.id = tvg_id.to_string();
            }
            let tvg_logo = extract_attr_slice(line, "tvg-logo");
            if !tvg_logo.is_empty() {
                current_channel.logo = tvg_logo.to_string();
            }
            let tvg_language = extract_attr_slice(line, "tvg-language");
            if !tvg_language.is_empty() {
                current_channel.language = tvg_language.to_string();
            }
            let tvg_country = extract_attr_slice(line, "tvg-country");
            if !tvg_country.is_empty() {
                current_channel.country = tvg_country.to_string();
            }
            let group_title = extract_attr_slice(line, "group-title");
            if !group_title.is_empty() {
                let mut split_groups: Vec<String> = Vec::new();
                for part in group_title.split(';') {
                    let g = part.trim();
                    if !g.is_empty()
                        && !split_groups
                            .iter()
                            .any(|existing| existing.eq_ignore_ascii_case(g))
                    {
                        split_groups.push(g.to_string());
                    }
                }
                if let Some(first) = split_groups.first() {
                    current_channel.group = first.clone();
                } else {
                    current_channel.group = group_title.to_string();
                }
                current_channel.groups = split_groups;
            }

            if let Some(idx) = find_extinf_title_comma(line) {
                current_channel.name = line[idx + 1..].trim().to_string();
            }
        } else if let Some(opt) = line.strip_prefix("#EXTVLCOPT:") {
            if let Some((key, value)) = opt.split_once('=') {
                let header_name = match key.trim().to_ascii_lowercase().as_str() {
                    "http-user-agent" => Some("User-Agent"),
                    "http-referrer" | "http-referer" => Some("Referer"),
                    "http-origin" => Some("Origin"),
                    "http-cookie" => Some("Cookie"),
                    _ => None,
                };
                if let Some(name) = header_name {
                    let value = value.trim().trim_matches('"').trim_matches('\'');
                    if !value.is_empty() {
                        merge_header(
                            &mut current_channel.headers,
                            name.to_string(),
                            value.to_string(),
                        );
                    }
                }
            }
        } else if let Some(exthttp) = line.strip_prefix("#EXTHTTP:") {
            parse_exthttp_headers(exthttp, &mut current_channel.headers);
        } else if line.starts_with("http://") || line.starts_with("https://") {
            let (clean_url, pipe_headers) = parse_pipe_headers(line);
            for (k, v) in pipe_headers {
                merge_header(&mut current_channel.headers, k, v);
            }
            current_channel.stream_url = clean_url;
            if current_channel.id.is_empty() {
                current_channel.id = current_channel.name.clone();
            }
            channels.push(std::mem::take(&mut current_channel));
            if channels.len() >= MAX_CHANNELS {
                log::warn!("tv playlist exceeded {MAX_CHANNELS} channels; truncating");
                break;
            }
        }
    }

    channels
}

/// Deduplicates channels by exact stream URL and by normalized name, preferring HD streams
/// and preserving alternate stream URLs on the winning channel for playback failover.
pub fn deduplicate_channels(channels: Vec<Channel>) -> Vec<Channel> {
    let mut seen_urls: HashSet<String> = HashSet::new();
    let mut by_norm_name: HashMap<String, usize> = HashMap::new();
    let mut out: Vec<Channel> = Vec::with_capacity(channels.len());

    for mut ch in channels {
        if ch.stream_url.is_empty() || !seen_urls.insert(ch.stream_url.clone()) {
            continue;
        }
        let norm = ch.normalized_name();
        if !norm.is_empty() {
            if let Some(&existing_idx) = by_norm_name.get(&norm) {
                let existing = &mut out[existing_idx];
                let incoming_is_hd = ch.is_hd();
                let existing_is_hd = existing.is_hd();
                if incoming_is_hd && !existing_is_hd {
                    let old_url = std::mem::replace(&mut existing.stream_url, ch.stream_url);
                    if existing.fallback_urls.len() < MAX_FALLBACK_URLS
                        && !existing.fallback_urls.contains(&old_url)
                    {
                        existing.fallback_urls.insert(0, old_url);
                    }
                    if !ch.name.is_empty() {
                        existing.name = ch.name;
                    }
                    if existing.headers.is_empty() && !ch.headers.is_empty() {
                        existing.headers = ch.headers;
                    }
                } else if existing.fallback_urls.len() < MAX_FALLBACK_URLS
                    && !existing.fallback_urls.contains(&ch.stream_url)
                {
                    existing.fallback_urls.push(ch.stream_url);
                }
                if existing.logo.is_empty() && !ch.logo.is_empty() {
                    existing.logo = ch.logo;
                }
                if existing.language.is_empty() && !ch.language.is_empty() {
                    existing.language = ch.language;
                }
                if existing.country.is_empty() && !ch.country.is_empty() {
                    existing.country = ch.country;
                }
                for g in ch.groups.drain(..) {
                    if !existing
                        .groups
                        .iter()
                        .any(|eg| eg.eq_ignore_ascii_case(&g))
                    {
                        existing.groups.push(g);
                    }
                }
                continue;
            }
            by_norm_name.insert(norm, out.len());
        }
        out.push(ch);
    }

    out
}

fn extract_attr_slice<'a>(line: &'a str, attr_name: &str) -> &'a str {
    let attr_section = match find_extinf_title_comma(line) {
        Some(comma) => &line[..comma],
        None => line,
    };
    let bytes = attr_section.as_bytes();
    let name_bytes = attr_name.as_bytes();
    let mut i = 0;
    let mut in_quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = in_quote {
            if b == q {
                in_quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'"' || b == b'\'' {
            in_quote = Some(b);
            i += 1;
            continue;
        }
        if i + name_bytes.len() <= bytes.len() && &bytes[i..i + name_bytes.len()] == name_bytes {
            let boundary_ok = i == 0
                || !(bytes[i - 1].is_ascii_alphanumeric()
                    || bytes[i - 1] == b'-'
                    || bytes[i - 1] == b'_');
            if boundary_ok {
                let mut j = i + name_bytes.len();
                while j < bytes.len() && bytes[j] == b' ' {
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b'=' {
                    j += 1;
                    while j < bytes.len() && bytes[j] == b' ' {
                        j += 1;
                    }
                    if j < bytes.len() {
                        let quote = bytes[j];
                        if quote == b'"' || quote == b'\'' {
                            let start = j + 1;
                            if let Some(end_rel) = bytes[start..].iter().position(|&b| b == quote) {
                                return &attr_section[start..start + end_rel];
                            }
                        } else {
                            let start = j;
                            let end = bytes[start..]
                                .iter()
                                .position(|&b| b == b' ' || b == b',' || b == b'\t')
                                .map(|rel| start + rel)
                                .unwrap_or(bytes.len());
                            return &attr_section[start..end];
                        }
                    }
                }
            }
        }
        i += 1;
    }
    ""
}

fn find_extinf_title_comma(line: &str) -> Option<usize> {
    let mut in_quote: Option<char> = None;
    for (idx, ch) in line.char_indices() {
        match in_quote {
            Some(quote) if ch == quote => in_quote = None,
            None if ch == '"' || ch == '\'' => in_quote = Some(ch),
            None if ch == ',' => return Some(idx),
            _ => {}
        }
    }
    line.find(',')
}

async fn read_playlist_capped(
    resp: reqwest::Response,
) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
    crate::net::read_capped_text(resp, MAX_PLAYLIST_BYTES)
        .await
        .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> {
            if e.contains("exceeds") {
                "remote playlist exceeds maximum 15MB size limit"
                    .to_string()
                    .into()
            } else {
                e.into()
            }
        })
}

fn cache_filename(raw: &str) -> String {
    format!("{}.m3u", crate::cache::md5_hex(raw))
}

fn cache_meta_filename(raw: &str) -> String {
    format!("{}.meta.json", crate::cache::md5_hex(raw))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_m3u_double_and_single_quotes() {
        let parser = M3UParser::new();
        let content = r#"#EXTM3U
#EXTINF:-1 tvg-id="cnn.us" tvg-logo="http://logo.png/cnn.png" group-title="News",CNN HD
http://example.com/cnn.m3u8
#EXTINF:-1 tvg-id='bbc.uk' tvg-logo='http://logo.png/bbc.png' group-title='News',BBC World News
http://example.com/bbc.m3u8
#EXTINF:-1,Discovery Channel
http://example.com/discovery.m3u8
"#;
        let channels = parser.parse_m3u(content);
        assert_eq!(channels.len(), 3);

        assert_eq!(channels[0].id, "cnn.us");
        assert_eq!(channels[0].name, "CNN HD");
        assert_eq!(channels[0].logo, "http://logo.png/cnn.png");
        assert_eq!(channels[0].group, "News");
        assert_eq!(channels[0].stream_url, "http://example.com/cnn.m3u8");

        assert_eq!(channels[1].id, "bbc.uk");
        assert_eq!(channels[1].name, "BBC World News");
        assert_eq!(channels[1].logo, "http://logo.png/bbc.png");
        assert_eq!(channels[1].group, "News");
        assert_eq!(channels[1].stream_url, "http://example.com/bbc.m3u8");

        assert_eq!(channels[2].id, "Discovery Channel");
        assert_eq!(channels[2].name, "Discovery Channel");
        assert_eq!(channels[2].group, "");
        assert_eq!(channels[2].stream_url, "http://example.com/discovery.m3u8");
    }

    #[test]
    fn test_parse_m3u_title_with_commas_and_quoted_attributes() {
        let parser = M3UParser::new();
        let content = r#"#EXTM3U
#EXTINF:-1 tvg-id="cnn.us" group-title="News, International",CNN, The Worldwide News Leader
http://example.com/cnn.m3u8
#EXTINF:0,Movie Channel, HD (US), 24/7
http://example.com/movie.m3u8
"#;
        let channels = parser.parse_m3u(content);
        assert_eq!(channels.len(), 2);
        assert_eq!(channels[0].name, "CNN, The Worldwide News Leader");
        assert_eq!(channels[0].group, "News, International");
        assert_eq!(channels[1].name, "Movie Channel, HD (US), 24/7");
    }

    #[tokio::test]
    async fn test_load_channels_local_file_size_limit() {
        let temp_dir = tempfile::tempdir().unwrap();
        let file_path = temp_dir.path().join("oversized.m3u");
        let file = std::fs::File::create(&file_path).unwrap();
        file.set_len((MAX_PLAYLIST_BYTES + 1) as u64).unwrap();

        let parser = M3UParser::new();
        let result = parser.fetch_playlist(file_path.to_str().unwrap()).await;
        assert!(result.is_err());
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("maximum 15MB size limit")
        );
    }

    #[test]
    fn test_parse_m3u_handles_utf8_bom_and_stream_inf_headers() {
        let parser = M3UParser::new();
        let content = "\u{feff}#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=2500000\n#EXTINF:-1 tvg-id=\"sp1\" group-title=\"Sports\",Sports Live\n#EXTVLCOPT:http-user-agent=CustomUA\nhttps://live.example.com/sports.m3u8\n";
        let channels = parser.parse_m3u(content);
        assert_eq!(channels.len(), 1);
        assert_eq!(channels[0].id, "sp1");
        assert_eq!(channels[0].name, "Sports Live");
        assert_eq!(channels[0].group, "Sports");
        assert_eq!(
            channels[0].stream_url,
            "https://live.example.com/sports.m3u8"
        );
    }

    #[test]
    fn test_extract_attr_ignores_quoted_query_and_title_comma() {
        let parser = M3UParser::new();
        let content = "#EXTM3U\n#EXTINF:-1 tvg-logo=\"https://cdn.example/img?tvg-id=bad\" tvg-id=\"real\",Show Name group-title=Fake\nhttps://live.example.com/ch.m3u8\n";
        let channels = parser.parse_m3u(content);
        assert_eq!(channels.len(), 1);
        assert_eq!(channels[0].id, "real");
        assert_eq!(channels[0].group, "");
        assert_eq!(channels[0].name, "Show Name group-title=Fake");
    }

    #[test]
    fn test_parse_m3u_pipe_headers_exthttp_and_multi_group() {
        let content = r#"#EXTM3U
#EXTINF:-1 tvg-id="dd.in" tvg-language="Hindi" tvg-country="IN" group-title="News;Public;India",DD News
#EXTHTTP:{"Referer":"https://ddnews.gov.in","Cookie":"sid=123"}
https://live.example.com/ddnews.ts|User-Agent=Mozilla%2F5.0&Origin=https://ddnews.gov.in
"#;
        let channels = parse_m3u_content(content);
        assert_eq!(channels.len(), 1);
        let ch = &channels[0];
        assert_eq!(ch.id, "dd.in");
        assert_eq!(ch.language, "Hindi");
        assert_eq!(ch.country, "IN");
        assert_eq!(ch.group, "News");
        assert_eq!(ch.groups, vec!["News", "Public", "India"]);
        assert_eq!(ch.stream_url, "https://live.example.com/ddnews.ts");
        assert!(ch
            .headers
            .iter()
            .any(|(k, v)| k == "Referer" && v == "https://ddnews.gov.in"));
        assert!(ch
            .headers
            .iter()
            .any(|(k, v)| k == "User-Agent" && v == "Mozilla/5.0"));
        assert!(ch
            .headers
            .iter()
            .any(|(k, v)| k == "Origin" && v == "https://ddnews.gov.in"));
        assert!(ch
            .headers
            .iter()
            .any(|(k, v)| k == "Cookie" && v == "sid=123"));
    }

    #[test]
    fn test_deduplicate_channels_prefers_hd_and_keeps_fallbacks() {
        let content = r#"#EXTM3U
#EXTINF:-1 tvg-id="aajtak.in" group-title="News",Aaj Tak SD
https://stream.example.com/aajtak_sd.m3u8
#EXTINF:-1 tvg-id="aajtak.in" tvg-logo="https://logo.example/aajtak.png" group-title="News;Hindi",Aaj Tak HD (1080p)
https://stream.example.com/aajtak_hd.m3u8
#EXTINF:-1 tvg-id="aajtak.in",Aaj Tak
https://stream.example.com/aajtak_sd.m3u8
"#;
        let parsed = parse_m3u_content(content);
        let deduped = deduplicate_channels(parsed);
        assert_eq!(deduped.len(), 1);
        assert_eq!(deduped[0].stream_url, "https://stream.example.com/aajtak_hd.m3u8");
        assert_eq!(
            deduped[0].fallback_urls,
            vec!["https://stream.example.com/aajtak_sd.m3u8".to_string()]
        );
        assert_eq!(deduped[0].logo, "https://logo.example/aajtak.png");
        assert_eq!(deduped[0].groups, vec!["News", "Hindi"]);
    }
}
