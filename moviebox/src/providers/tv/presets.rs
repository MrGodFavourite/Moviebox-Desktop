use super::models::TvPlaylistSource;
use serde::{Deserialize, Serialize};
use std::time::SystemTime;

pub const IPTV_ORG_COUNTRIES_API: &str = "https://iptv-org.github.io/api/countries.json";
const COUNTRIES_CACHE_TTL_SECS: u64 = 24 * 3600;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct IptvCountry {
    pub name: String,
    pub code: String,
    pub flag: String,
}

impl IptvCountry {
    pub fn playlist_url(&self) -> String {
        iptv_country_url(&self.code)
    }

    pub fn display_label(&self) -> String {
        let flag = self.flag.trim();
        if flag.is_empty() {
            format!("{} ({})", self.name, self.code.to_ascii_uppercase())
        } else {
            format!("{flag} {} ({})", self.name, self.code.to_ascii_uppercase())
        }
    }

    pub fn to_playlist_source(&self) -> TvPlaylistSource {
        TvPlaylistSource {
            name: format!("{} (iptv-org)", self.name),
            url: self.playlist_url(),
            builtin: false,
        }
    }
}

pub fn iptv_country_url(code: &str) -> String {
    format!(
        "https://iptv-org.github.io/iptv/countries/{}.m3u",
        code.trim().to_ascii_lowercase()
    )
}

pub fn iptv_language_url(code: &str) -> String {
    format!(
        "https://iptv-org.github.io/iptv/languages/{}.m3u",
        code.trim().to_ascii_lowercase()
    )
}

pub fn builtin_language_presets() -> Vec<TvPlaylistSource> {
    let langs = [
        ("Hindi", "hin", true),
        ("English", "eng", false),
        ("Tamil", "tam", false),
        ("Telugu", "tel", false),
        ("Malayalam", "mal", false),
        ("Bengali", "ben", false),
        ("Punjabi", "pan", false),
        ("Marathi", "mar", false),
        ("Urdu", "urd", false),
        ("Spanish", "spa", false),
        ("French", "fra", false),
        ("Arabic", "ara", false),
    ];
    langs
        .into_iter()
        .map(|(label, code, builtin)| TvPlaylistSource {
            name: format!("{label} (iptv-org)"),
            url: iptv_language_url(code),
            builtin,
        })
        .collect()
}

pub fn fallback_countries() -> Vec<IptvCountry> {
    let entries = [
        ("India", "IN", "🇮🇳"),
        ("United States", "US", "🇺🇸"),
        ("United Kingdom", "GB", "🇬🇧"),
        ("Canada", "CA", "🇨🇦"),
        ("Australia", "AU", "🇦🇺"),
        ("Germany", "DE", "🇩🇪"),
        ("France", "FR", "🇫🇷"),
        ("Japan", "JP", "🇯🇵"),
        ("South Korea", "KR", "🇰🇷"),
        ("Brazil", "BR", "🇧🇷"),
        ("Pakistan", "PK", "🇵🇰"),
        ("Bangladesh", "BD", "🇧🇩"),
        ("United Arab Emirates", "AE", "🇦🇪"),
    ];
    entries
        .into_iter()
        .map(|(name, code, flag)| IptvCountry {
            name: name.to_string(),
            code: code.to_string(),
            flag: flag.to_string(),
        })
        .collect()
}

pub async fn fetch_iptv_countries() -> Result<Vec<IptvCountry>, String> {
    let cache_dir = crate::config::cache_dir().join("tv_playlists");
    let _ = tokio::fs::create_dir_all(&cache_dir).await;
    let cache_path = cache_dir.join("iptv_org_countries.json");

    if let Ok(meta) = tokio::fs::metadata(&cache_path).await {
        if let Ok(modified) = meta.modified() {
            if SystemTime::now()
                .duration_since(modified)
                .is_ok_and(|d| d.as_secs() < COUNTRIES_CACHE_TTL_SECS)
            {
                if let Ok(raw) = tokio::fs::read_to_string(&cache_path).await {
                    if let Ok(parsed) = parse_countries_json(&raw) {
                        if !parsed.is_empty() {
                            return Ok(parsed);
                        }
                    }
                }
            }
        }
    }

    let client = crate::net::build_http_client(|| {
        crate::net::http_client_builder()
            .connect_timeout(std::time::Duration::from_secs(8))
            .timeout(std::time::Duration::from_secs(15))
    });
    let resp = client
        .get(IPTV_ORG_COUNTRIES_API)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?;
    let body = resp.text().await.map_err(|e| e.to_string())?;
    let countries = parse_countries_json(&body)?;
    if !countries.is_empty() {
        let _ = crate::cache::atomic_write_file_async(&cache_path, body.as_bytes()).await;
    }
    Ok(countries)
}

pub fn parse_countries_json(raw: &str) -> Result<Vec<IptvCountry>, String> {
    let mut list: Vec<IptvCountry> = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    list.retain(|c| !c.name.trim().is_empty() && !c.code.trim().is_empty());
    list.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
    Ok(list)
}
