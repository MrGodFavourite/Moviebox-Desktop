//! Live TV data models and `livetv_favorites.json` persistence.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CountryItem {
    pub code: String,
    pub name: String,
    pub flag: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveChannel {
    pub id: String,
    pub name: String,
    pub stream_url: String,
    pub logo_url: Option<String>,
    pub category: String,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub clearkey_kid: Option<String>,
    #[serde(default)]
    pub clearkey_key: Option<String>,
    #[serde(default)]
    pub clearkey_raw: Option<String>,
    #[serde(default)]
    pub clearkey_license_url: Option<String>,
    #[serde(default)]
    pub is_kids: bool,
    #[serde(default)]
    pub is_jiotv: bool,
    #[serde(default)]
    pub source_tag: String,
}

impl LiveChannel {
    pub fn identity_key(&self) -> String {
        // Strip query/fragment parameters so rotating auth tokens (e.g. __hdnea__) don't break favorites.
        let stable_url = self
            .stream_url
            .split(['?', '#'])
            .next()
            .unwrap_or(&self.stream_url);
        format!("{}|{}|{}", self.id, stable_url, self.name)
    }

    pub fn needs_proxy(&self) -> bool {
        if !self.headers.is_empty()
            || self.clearkey_kid.is_some()
            || self.clearkey_raw.is_some()
            || self.clearkey_license_url.is_some()
            || self.is_jiotv
            || crate::livetv::doh::is_active()
        {
            return true;
        }
        let lower = self.stream_url.to_ascii_lowercase();
        lower.contains("jio.com")
            || lower.contains("bpk-tv")
            || lower.contains(".mpd")
            || lower.contains("sonyliv.com")
    }
}

pub fn favorites_path() -> Option<PathBuf> {
    moviebox_tui::config::data_dir().map(|d| d.join("livetv_favorites.json"))
}

/// Loads `livetv_favorites.json` supporting both a plain JSON array of keys
/// and an object `{ "favorites": [...] }` written by older versions.
pub fn load_favorites() -> HashSet<String> {
    let Some(path) = favorites_path() else {
        return HashSet::new();
    };
    load_favorites_from(&path)
}

pub fn load_favorites_from(path: &Path) -> HashSet<String> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return HashSet::new();
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return HashSet::new();
    };
    let arr = match &val {
        serde_json::Value::Array(items) => Some(items),
        serde_json::Value::Object(map) => map.get("favorites").and_then(|v| v.as_array()),
        _ => None,
    };
    let mut out = HashSet::new();
    if let Some(items) = arr {
        for item in items {
            if let Some(s) = item.as_str() {
                if !s.trim().is_empty() {
                    out.insert(s.to_string());
                }
            }
        }
    }
    out
}

pub fn save_favorites(keys: &HashSet<String>) {
    let Some(path) = favorites_path() else {
        return;
    };
    save_favorites_to(&path, keys);
}

pub fn save_favorites_to(path: &Path, keys: &HashSet<String>) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut sorted: Vec<&String> = keys.iter().collect();
    sorted.sort();
    if let Ok(json) = serde_json::to_string_pretty(&sorted) {
        let _ = moviebox_tui::cache::atomic_write_file(path, json.as_bytes());
    }
}

pub fn default_countries() -> Vec<CountryItem> {
    vec![
        CountryItem {
            code: "IN_GEO".to_string(),
            name: "India Geo-Locked (JioTV + Sports + India)".to_string(),
            flag: "IN".to_string(),
        },
        CountryItem {
            code: "AF".to_string(),
            name: "AnyFilm TV (Global)".to_string(),
            flag: "GL".to_string(),
        },
        CountryItem {
            code: "IN".to_string(),
            name: "India (iptv-org)".to_string(),
            flag: "IN".to_string(),
        },
        CountryItem {
            code: "US".to_string(),
            name: "United States".to_string(),
            flag: "US".to_string(),
        },
        CountryItem {
            code: "GB".to_string(),
            name: "United Kingdom".to_string(),
            flag: "GB".to_string(),
        },
        CountryItem {
            code: "CA".to_string(),
            name: "Canada".to_string(),
            flag: "CA".to_string(),
        },
        CountryItem {
            code: "AU".to_string(),
            name: "Australia".to_string(),
            flag: "AU".to_string(),
        },
        CountryItem {
            code: "DE".to_string(),
            name: "Germany".to_string(),
            flag: "DE".to_string(),
        },
        CountryItem {
            code: "FR".to_string(),
            name: "France".to_string(),
            flag: "FR".to_string(),
        },
        CountryItem {
            code: "JP".to_string(),
            name: "Japan".to_string(),
            flag: "JP".to_string(),
        },
        CountryItem {
            code: "BR".to_string(),
            name: "Brazil".to_string(),
            flag: "BR".to_string(),
        },
        CountryItem {
            code: "AE".to_string(),
            name: "United Arab Emirates".to_string(),
            flag: "AE".to_string(),
        },
        CountryItem {
            code: "SG".to_string(),
            name: "Singapore".to_string(),
            flag: "SG".to_string(),
        },
    ]
}
