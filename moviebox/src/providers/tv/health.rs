use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const HEALTH_CONCURRENCY_LIMIT: usize = 8;
const HEALTH_REQUEST_TIMEOUT: Duration = Duration::from_secs(4);
const HEALTH_CACHE_TTL_SECS: u64 = 6 * 3600;
const HEALTH_CACHE_MAX_ENTRIES: usize = 4_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct HealthCacheEntry {
    alive: bool,
    checked_at: u64,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn health_cache_path() -> PathBuf {
    crate::config::cache_dir()
        .join("tv_playlists")
        .join("stream_health.json")
}

pub fn load_health_cache() -> HashMap<String, bool> {
    let path = health_cache_path();
    let Ok(raw) = std::fs::read_to_string(path) else {
        return HashMap::new();
    };
    let Ok(map) = serde_json::from_str::<HashMap<String, HealthCacheEntry>>(&raw) else {
        return HashMap::new();
    };
    let now = now_secs();
    map.into_iter()
        .filter(|(_, entry)| now.saturating_sub(entry.checked_at) < HEALTH_CACHE_TTL_SECS)
        .map(|(url, entry)| (url, entry.alive))
        .collect()
}

fn save_health_cache(results: &HashMap<String, bool>) {
    let path = health_cache_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let now = now_secs();
    let mut existing: HashMap<String, HealthCacheEntry> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    existing.retain(|_, entry| now.saturating_sub(entry.checked_at) < HEALTH_CACHE_TTL_SECS);
    for (url, &alive) in results {
        existing.insert(
            url.clone(),
            HealthCacheEntry {
                alive,
                checked_at: now,
            },
        );
    }
    if existing.len() > HEALTH_CACHE_MAX_ENTRIES {
        let mut entries: Vec<(String, HealthCacheEntry)> = existing.into_iter().collect();
        entries.sort_by(|a, b| b.1.checked_at.cmp(&a.1.checked_at));
        entries.truncate(HEALTH_CACHE_MAX_ENTRIES);
        existing = entries.into_iter().collect();
    }
    if let Ok(json) = serde_json::to_string(&existing) {
        let _ = crate::cache::atomic_write_file(&path, json.as_bytes());
    }
}

pub async fn check_streams_health(urls: Vec<String>) -> HashMap<String, bool> {
    let cached = tokio::task::spawn_blocking(load_health_cache)
        .await
        .unwrap_or_default();

    let mut final_results = HashMap::new();
    let mut to_probe = Vec::new();
    for url in urls {
        if let Some(&alive) = cached.get(&url) {
            final_results.insert(url, alive);
        } else {
            to_probe.push(url);
        }
    }

    if to_probe.is_empty() {
        return final_results;
    }

    let client = crate::net::build_http_client(|| {
        crate::net::http_client_builder()
            .connect_timeout(Duration::from_secs(3))
            .timeout(HEALTH_REQUEST_TIMEOUT)
    });
    let sem = Arc::new(tokio::sync::Semaphore::new(HEALTH_CONCURRENCY_LIMIT));

    let futs = to_probe.into_iter().map(|url| {
        let client = client.clone();
        let sem = Arc::clone(&sem);
        async move {
            let Ok(_permit) = sem.acquire_owned().await else {
                return (url, true);
            };
            let alive = match client.head(&url).send().await {
                Ok(resp) => {
                    let status = resp.status().as_u16();
                    // Some IPTV servers reject HEAD with 405 Method Not Allowed while GET works.
                    status < 400 || status == 405
                }
                Err(_) => false,
            };
            (url, alive)
        }
    });

    let probed: HashMap<String, bool> = futures::future::join_all(futs).await.into_iter().collect();
    for (url, alive) in &probed {
        final_results.insert(url.clone(), *alive);
    }

    let to_save = probed;
    let _ = tokio::task::spawn_blocking(move || save_health_cache(&to_save)).await;

    final_results
}
