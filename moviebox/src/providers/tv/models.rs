use serde::{Deserialize, Serialize};

pub const DEFAULT_HINDI_PLAYLIST_NAME: &str = "Hindi (iptv-org)";
pub const DEFAULT_HINDI_PLAYLIST_URL: &str = "https://iptv-org.github.io/iptv/languages/hin.m3u";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Channel {
    pub id: String,
    pub name: String,
    pub logo: String,
    pub group: String,
    pub groups: Vec<String>,
    pub language: String,
    pub country: String,
    pub source: String,
    pub stream_url: String,
    pub fallback_urls: Vec<String>,
    pub headers: Vec<(String, String)>,
}

impl Channel {
    pub fn primary_group(&self) -> &str {
        if !self.group.trim().is_empty() {
            self.group.trim()
        } else if let Some(first) = self.groups.first() {
            first.trim()
        } else {
            "Uncategorized"
        }
    }

    pub fn is_hd(&self) -> bool {
        let lower_name = self.name.to_ascii_lowercase();
        let lower_url = self.stream_url.to_ascii_lowercase();
        let hd_tokens = ["1080p", "1080", "720p", "fhd", "uhd", "4k", " hd", "(hd)", "[hd]"];
        hd_tokens
            .iter()
            .any(|tok| lower_name.contains(tok) || lower_url.contains(tok))
            || lower_name.ends_with("hd")
    }

    pub fn normalized_name(&self) -> String {
        let mut s = self.name.to_ascii_lowercase();
        for tag in [
            "(1080p)",
            "(720p)",
            "(576p)",
            "(480p)",
            "(360p)",
            "[geo-blocked]",
            "[not 24/7]",
            "(hd)",
            "[hd]",
            "fhd",
            "uhd",
            "1080p",
            "720p",
            "480p",
            "360p",
            "4k",
        ] {
            s = s.replace(tag, " ");
        }
        let cleaned: String = s
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
            .collect();
        let mut tokens: Vec<&str> = cleaned.split_whitespace().collect();
        while matches!(tokens.last().copied(), Some("hd" | "sd" | "hq")) && tokens.len() > 1 {
            tokens.pop();
        }
        tokens.join(" ")
    }

    pub fn all_stream_urls(&self) -> Vec<&str> {
        let mut urls = Vec::with_capacity(1 + self.fallback_urls.len());
        if !self.stream_url.is_empty() {
            urls.push(self.stream_url.as_str());
        }
        for url in &self.fallback_urls {
            if !url.is_empty() && !urls.contains(&url.as_str()) {
                urls.push(url.as_str());
            }
        }
        urls
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TvPlaylistSource {
    pub name: String,
    pub url: String,
    pub builtin: bool,
}

impl TvPlaylistSource {
    pub fn default_hindi() -> Self {
        Self {
            name: DEFAULT_HINDI_PLAYLIST_NAME.to_string(),
            url: DEFAULT_HINDI_PLAYLIST_URL.to_string(),
            builtin: true,
        }
    }

    pub fn from_url(url: impl Into<String>) -> Self {
        let url = url.into().trim().to_string();
        if url == DEFAULT_HINDI_PLAYLIST_URL {
            return Self::default_hindi();
        }
        let name = derive_playlist_label(&url);
        Self {
            name,
            url,
            builtin: false,
        }
    }

    pub fn display_label(&self) -> String {
        if !self.name.trim().is_empty() {
            self.name.trim().to_string()
        } else {
            derive_playlist_label(&self.url)
        }
    }
}

pub fn derive_playlist_label(source: &str) -> String {
    let trimmed = source.trim();
    if trimmed == DEFAULT_HINDI_PLAYLIST_URL {
        return DEFAULT_HINDI_PLAYLIST_NAME.to_string();
    }
    if let Some(rest) = trimmed.strip_prefix("https://iptv-org.github.io/iptv/countries/") {
        if let Some(code) = rest.strip_suffix(".m3u") {
            return format!("{} (iptv-org)", code.to_ascii_uppercase());
        }
    }
    if let Some(rest) = trimmed.strip_prefix("https://iptv-org.github.io/iptv/languages/") {
        if let Some(code) = rest.strip_suffix(".m3u") {
            return format!("Lang: {} (iptv-org)", code.to_ascii_uppercase());
        }
    }
    trimmed
        .rsplit(['/', '\\'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(trimmed)
        .to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TvConfig {
    pub version: u32,
    pub default_seeded: bool,
    pub playlists: Vec<TvPlaylistSource>,
    pub recent_channels: Vec<String>,
    pub last_channel_url: Option<String>,
    pub hide_dead_streams: bool,
}

impl TvConfig {
    pub const CURRENT_VERSION: u32 = 2;

    pub fn parse_or_migrate(content: &str) -> Result<Self, serde_json::Error> {
        let trimmed = content.trim();
        if trimmed.starts_with('[') {
            let legacy: Vec<String> = serde_json::from_str(trimmed)?;
            let mut seen = std::collections::HashSet::new();
            let playlists = legacy
                .into_iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty() && seen.insert(s.clone()))
                .map(TvPlaylistSource::from_url)
                .collect();
            return Ok(Self {
                version: Self::CURRENT_VERSION,
                default_seeded: false,
                playlists,
                recent_channels: Vec::new(),
                last_channel_url: None,
                hide_dead_streams: false,
            });
        }
        let mut cfg: Self = serde_json::from_str(trimmed)?;
        if cfg.version == 0 {
            cfg.version = Self::CURRENT_VERSION;
        }
        let mut seen = std::collections::HashSet::new();
        cfg.playlists.retain(|p| {
            let u = p.url.trim();
            !u.is_empty() && seen.insert(u.to_string())
        });
        Ok(cfg)
    }

    pub fn ensure_default_seeded(&mut self) -> bool {
        if self.default_seeded {
            return false;
        }
        self.default_seeded = true;
        self.version = Self::CURRENT_VERSION;
        if !self
            .playlists
            .iter()
            .any(|p| p.url == DEFAULT_HINDI_PLAYLIST_URL)
        {
            self.playlists.insert(0, TvPlaylistSource::default_hindi());
        }
        true
    }

    pub fn record_watched(&mut self, stream_url: &str) {
        let trimmed = stream_url.trim();
        if trimmed.is_empty() {
            return;
        }
        self.last_channel_url = Some(trimmed.to_string());
        self.recent_channels.retain(|u| u != trimmed);
        self.recent_channels.insert(0, trimmed.to_string());
        self.recent_channels.truncate(30);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_tv_config_migrates_legacy_vec_and_seeds_default_once() {
        let legacy_json = r#"["https://example.com/custom.m3u", "https://example.com/custom.m3u"]"#;
        let mut cfg = TvConfig::parse_or_migrate(legacy_json).expect("legacy parse");
        assert_eq!(cfg.playlists.len(), 1);
        assert_eq!(cfg.playlists[0].url, "https://example.com/custom.m3u");

        assert!(cfg.ensure_default_seeded());
        assert_eq!(cfg.playlists.len(), 2);
        assert_eq!(cfg.playlists[0].name, DEFAULT_HINDI_PLAYLIST_NAME);
        assert_eq!(cfg.playlists[0].url, DEFAULT_HINDI_PLAYLIST_URL);

        // Removing the built-in default must not re-add it on next launch.
        cfg.playlists.remove(0);
        assert!(!cfg.ensure_default_seeded());
        assert_eq!(cfg.playlists.len(), 1);
    }

    #[test]
    fn test_channel_hd_and_normalized_name() {
        let hd = Channel {
            name: "Star Plus HD (1080p) [Geo-blocked]".to_string(),
            stream_url: "https://example.com/star_1080.m3u8".to_string(),
            ..Default::default()
        };
        let sd = Channel {
            name: "Star Plus SD".to_string(),
            stream_url: "https://example.com/star_sd.ts".to_string(),
            ..Default::default()
        };
        assert!(hd.is_hd());
        assert!(!sd.is_hd());
        assert_eq!(hd.normalized_name(), sd.normalized_name());
        assert_eq!(hd.normalized_name(), "star plus");
    }
}
