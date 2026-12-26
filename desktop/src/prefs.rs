//! Atomic JSON preferences store compatible with `desktop_prefs.json`.
//!
//! Unknown keys written by older versions (or other phases) are preserved verbatim
//! when saving so existing user preferences are never lost.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::Value;

#[derive(Debug, Clone, Default)]
pub struct DesktopPrefs {
    path: Option<PathBuf>,
    data: BTreeMap<String, Value>,
}

impl DesktopPrefs {
    pub fn load_default() -> Self {
        let path = moviebox_tui::config::config_dir().map(|dir| dir.join("desktop_prefs.json"));
        match path {
            Some(p) => Self::load_from_path(p),
            None => Self::default(),
        }
    }

    pub fn load_from_path(path: PathBuf) -> Self {
        let mut data = BTreeMap::new();
        if path.is_file() {
            if let Ok(raw) = std::fs::read_to_string(&path) {
                if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw) {
                    for (k, v) in map {
                        data.insert(k, v);
                    }
                } else {
                    log::warn!("desktop_prefs.json was not a JSON object; using defaults");
                    // Keep the damaged file: the next save replaces the original.
                    let _ = std::fs::copy(&path, path.with_extension("json.bak"));
                }
            }
        }
        Self {
            path: Some(path),
            data,
        }
    }

    /// Returns a non-persisting clone with `player_id` overridden for one-shot launches ("Ask Every Time").
    pub fn with_player_override(&self, player_id: impl Into<String>) -> Self {
        let mut data = self.data.clone();
        data.insert("player_id".to_string(), Value::String(player_id.into()));
        Self { path: None, data }
    }

    pub fn get_str(&self, key: &str) -> Option<&str> {
        self.data.get(key).and_then(Value::as_str)
    }

    pub fn get_bool(&self, key: &str, default: bool) -> bool {
        self.data
            .get(key)
            .and_then(Value::as_bool)
            .unwrap_or(default)
    }

    pub fn player_id(&self) -> &str {
        self.get_str("player_id").unwrap_or("")
    }

    pub fn custom_player_cmd(&self) -> &str {
        self.get_str("custom_player_cmd").unwrap_or("")
    }

    pub fn download_dir(&self) -> &str {
        self.get_str("download_dir").unwrap_or("")
    }

    pub fn doh_provider(&self) -> &str {
        self.get_str("doh_provider").unwrap_or("")
    }

    pub fn doh_custom_url(&self) -> &str {
        self.get_str("doh_custom_url").unwrap_or("")
    }

    pub fn update_repo(&self) -> &str {
        self.get_str("update_repo").unwrap_or("")
    }

    pub fn livetv_country_code(&self) -> &str {
        self.get_str("livetv_country_code").unwrap_or("")
    }

    pub fn livetv_country_name(&self) -> &str {
        self.get_str("livetv_country_name").unwrap_or("")
    }

    pub fn livetv_country_flag(&self) -> &str {
        self.get_str("livetv_country_flag").unwrap_or("")
    }

    pub fn livetv_user_manually_set(&self) -> bool {
        self.get_bool("livetv_user_manually_set", false)
    }

    pub fn set_bool(&mut self, key: impl Into<String>, value: bool) {
        self.set_value(key.into(), Value::Bool(value));
    }

    pub fn set_str(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.set_value(key.into(), Value::String(value.into()));
    }

    pub fn set_value(&mut self, key: String, value: Value) {
        if self.data.get(&key) == Some(&value) {
            return;
        }
        self.data.insert(key, value);
        self.save();
    }

    pub fn save(&self) {
        let Some(path) = self.path.as_deref() else {
            return;
        };
        if let Some(parent) = path.parent() {
            if let Err(err) = std::fs::create_dir_all(parent) {
                log::warn!("failed to create prefs dir: {err}");
                return;
            }
        }
        if let Ok(json) = serde_json::to_string_pretty(&self.data) {
            if let Err(err) = moviebox_tui::cache::atomic_write_file(path, json.as_bytes()) {
                log::warn!("failed to write desktop_prefs.json: {err}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_unknown_keys_on_roundtrip() {
        let dir =
            std::env::temp_dir().join(format!("mb_desktop_prefs_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("desktop_prefs.json");
        let _ = std::fs::write(
            &path,
            r#"{"player_id":"mpv","livetv_country_code":"IN_GEO","custom_key":42}"#,
        );

        let mut prefs = DesktopPrefs::load_from_path(path.clone());
        assert_eq!(prefs.get_str("player_id"), Some("mpv"));
        prefs.set_bool("start_maximized", true);

        let reloaded = DesktopPrefs::load_from_path(path);
        assert_eq!(reloaded.get_str("livetv_country_code"), Some("IN_GEO"));
        assert!(reloaded.get_bool("start_maximized", false));
        assert_eq!(reloaded.data.get("custom_key"), Some(&Value::from(42)));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
