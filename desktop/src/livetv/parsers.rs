//! Live TV playlist parsers (M3U with #EXTVLCOPT/#KODIPROP/pipe headers, iptv-org, IN_GEO)
//! and Kids channel detection.

use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

use crate::livetv::clearkey::normalize_hex_key;
use crate::livetv::models::{CountryItem, LiveChannel, default_countries};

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

/// Splits pipe-delimited stream headers: `https://host/a.m3u8|User-Agent=Foo&Referer=Bar`.
pub fn split_pipe_headers(raw_url: &str) -> (String, BTreeMap<String, String>) {
    let mut headers = BTreeMap::new();
    let Some((url_part, hdr_part)) = raw_url.split_once('|') else {
        return (raw_url.trim().to_string(), headers);
    };
    for pair in hdr_part.split('&') {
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
    (url_part.trim().to_string(), headers)
}

/// Parses an M3U / M3U8 playlist supporting `#EXTINF`, `#EXTVLCOPT`, `#KODIPROP`
/// (including ClearKey `kid:key` and license URLs), and pipe-delimited headers.
pub fn parse_m3u(content: &str, default_category: &str, source_tag: &str) -> Vec<LiveChannel> {
    let mut channels = Vec::new();
    let mut cur_name = String::new();
    let mut cur_id = String::new();
    let mut cur_logo: Option<String> = None;
    let mut cur_cat = default_category.to_string();
    let mut cur_headers: BTreeMap<String, String> = BTreeMap::new();
    let mut cur_kid: Option<String> = None;
    let mut cur_key: Option<String> = None;
    let mut cur_lic_url: Option<String> = None;

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("#EXTINF:") {
            cur_id = extract_attr(line, "tvg-id").unwrap_or_default();
            cur_logo = extract_attr(line, "tvg-logo").filter(|s| !s.is_empty());
            cur_cat = extract_attr(line, "group-title")
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| default_category.to_string());
            cur_name = line
                .rsplit_once(',')
                .map(|(_, right)| right.trim().to_string())
                .unwrap_or_default();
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
                }
            }
        } else if let Some(prop) = line.strip_prefix("#KODIPROP:") {
            if let Some((k, v)) = prop.split_once('=') {
                let kl = k.trim().to_ascii_lowercase();
                let val = v.trim();
                if kl == "inputstream.adaptive.license_key" {
                    if val.starts_with("http://") || val.starts_with("https://") {
                        cur_lic_url = Some(val.to_string());
                    } else if let Some((kid_s, key_s)) = val.split_once(':') {
                        cur_kid = normalize_hex_key(kid_s);
                        cur_key = normalize_hex_key(key_s);
                    }
                } else if kl == "inputstream.adaptive.stream_headers" {
                    for pair in val.split('&') {
                        if let Some((hk, hv)) = pair.split_once('=') {
                            let hkey = hk.trim();
                            let hval = hv.trim();
                            if !hkey.is_empty() && !hval.is_empty() {
                                cur_headers.insert(hkey.to_string(), hval.to_string());
                            }
                        }
                    }
                }
            }
        } else if !line.starts_with('#') {
            let (url, pipe_hdrs) = split_pipe_headers(line);
            if url.starts_with("http://") || url.starts_with("https://") {
                for (k, v) in pipe_hdrs {
                    cur_headers.insert(k, v);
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
                    clearkey_license_url: cur_lic_url.take(),
                    is_kids: kids,
                    source_tag: source_tag.to_string(),
                });
            }
            cur_name.clear();
            cur_id.clear();
            cur_cat = default_category.to_string();
        }
    }

    channels
}

fn extract_attr(line: &str, key: &str) -> Option<String> {
    let needle = format!("{key}=\"");
    let start = line.find(&needle)? + needle.len();
    let rest = line.get(start..)?;
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

/// Fetches the list of countries from iptv-org with built-in fallback.
pub async fn fetch_countries() -> Vec<CountryItem> {
    let mut out = default_countries();
    let mut seen: HashSet<String> = out.iter().map(|c| c.code.clone()).collect();

    let Ok(client) = reqwest::Client::builder()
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
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(18))
        .connect_timeout(Duration::from_secs(8))
        .user_agent("Mozilla/5.0 (X11; Linux x86_64) MovieBoxDesktop/2.0")
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let sources: Vec<(String, &'static str, &'static str)> =
        if country_code.eq_ignore_ascii_case("IN_GEO") {
            vec![
                (
                    "https://raw.githubusercontent.com/alex4528y/m3u/refs/heads/main/dishtv.m3u"
                        .to_string(),
                    "DishTV",
                    "dishtv",
                ),
                (
                    "https://raw.githubusercontent.com/himanshu-temp/m3u/main/lgtv.m3u".to_string(),
                    "LG TV",
                    "lgtv",
                ),
                (
                    "https://raw.githubusercontent.com/alex4528y/m3u/refs/heads/main/waves.m3u"
                        .to_string(),
                    "Waves",
                    "waves",
                ),
                (
                    "https://raw.githubusercontent.com/sayanpal514-hue/FANCODE-AUTO-UPDATED-PLAYLIST/main/fancode.m3u"
                        .to_string(),
                    "Cricket Live",
                    "fancode",
                ),
                (
                    "https://iptv-org.github.io/iptv/countries/in.m3u".to_string(),
                    "Entertainment",
                    "iptvorg_in",
                ),
            ]
        } else {
            let code_l = country_code.trim().to_ascii_lowercase();
            vec![(
                format!("https://iptv-org.github.io/iptv/countries/{code_l}.m3u"),
                "General",
                "iptvorg",
            )]
        };

    let mut all = Vec::new();
    let mut seen_urls = HashSet::new();

    for (url, default_cat, tag) in sources {
        let Ok(resp) = client.get(&url).send().await else {
            continue;
        };
        if !resp.status().is_success() {
            continue;
        }
        let Ok(text) = resp.text().await else {
            continue;
        };
        for ch in parse_m3u(&text, default_cat, tag) {
            if seen_urls.insert(ch.stream_url.clone()) {
                all.push(ch);
            }
        }
    }

    if all.is_empty() {
        Err(format!("No channels found for {country_code}"))
    } else {
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_m3u_with_kodiprop_extvlcopt_pipe_headers_and_kids() {
        let sample = r#"#EXTM3U
#EXTINF:-1 tvg-id="cn.in" tvg-logo="https://example.com/cn.png" group-title="Kids",Cartoon Network
#EXTVLCOPT:http-user-agent=CustomUA/1.0
#EXTVLCOPT:http-referrer=https://example.com/
#KODIPROP:inputstream.adaptive.license_key=00112233445566778899aabbccddeeff:ffeeddccbbaa99887766554433221100
https://cdn.example.com/cn/master.mpd|Origin=https://example.com
#EXTINF:-1 group-title="Entertainment",Sony SAB HD
https://cdn.example.com/sab/index.m3u8
"#;

        let channels = parse_m3u(sample, "General", "test");
        assert_eq!(channels.len(), 2);

        let cn = &channels[0];
        assert_eq!(cn.name, "Cartoon Network");
        assert!(cn.is_kids);
        assert_eq!(cn.stream_url, "https://cdn.example.com/cn/master.mpd");
        assert_eq!(
            cn.headers.get("User-Agent").map(String::as_str),
            Some("CustomUA/1.0")
        );
        assert_eq!(
            cn.headers.get("Origin").map(String::as_str),
            Some("https://example.com")
        );
        assert_eq!(
            cn.clearkey_kid.as_deref(),
            Some("00112233445566778899aabbccddeeff")
        );
        assert_eq!(
            cn.clearkey_key.as_deref(),
            Some("ffeeddccbbaa99887766554433221100")
        );

        let sab = &channels[1];
        assert_eq!(sab.name, "Sony SAB HD");
        assert!(!sab.is_kids);
    }
}
