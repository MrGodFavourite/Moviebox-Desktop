//! Geo-location country detection and default Live TV region mapping (strict TLS).

use std::time::Duration;

use crate::livetv::models::CountryItem;

pub fn livetv_region_for_iso(iso: &str) -> CountryItem {
    let code = iso.trim().to_ascii_uppercase();
    if code == "IN" {
        return CountryItem {
            code: "IN_GEO".to_string(),
            name: "India Geo-Locked".to_string(),
            flag: "IN".to_string(),
        };
    }
    if code.len() == 2 && code.bytes().all(|b| b.is_ascii_alphabetic()) {
        CountryItem {
            code: code.clone(),
            name: code.clone(),
            flag: code,
        }
    } else {
        CountryItem {
            code: "IN_GEO".to_string(),
            name: "India Geo-Locked".to_string(),
            flag: "IN".to_string(),
        }
    }
}

/// Detects the user's 2-letter ISO country code over verified HTTPS endpoints.
pub async fn detect_country_iso() -> Option<String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(6))
        .connect_timeout(Duration::from_secs(4))
        .user_agent("MovieBoxDesktop/2.0")
        .build()
        .ok()?;

    let endpoints = [
        ("https://ipwho.is/", "country_code"),
        ("https://ipapi.co/json/", "country_code"),
        ("https://api.country.is/", "country"),
    ];

    for (url, key) in endpoints {
        let Ok(resp) = client.get(url).send().await else {
            continue;
        };
        if !resp.status().is_success() {
            continue;
        }
        let Ok(json) = resp.json::<serde_json::Value>().await else {
            continue;
        };
        if let Some(raw) = json.get(key).and_then(|v| v.as_str()) {
            let trimmed = raw.trim().to_ascii_uppercase();
            if trimmed.len() == 2 && trimmed.bytes().all(|b| b.is_ascii_alphabetic()) {
                return Some(trimmed);
            }
        }
    }
    None
}
