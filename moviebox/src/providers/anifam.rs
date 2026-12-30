//! AniFam anime provider, ported from the MovieBox-Tv app API client.
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::models::{
    CatalogItem, Episode, MediaDetails, MediaType, ProviderError, ProviderKind, ProviderMediaId,
    Release, Season, SourceMirror, SubtitleOption,
};
use super::{Provider, ProviderCapabilities, ReleaseProvider};

const SITE: &str = "https://anifam.net";
const API: &str = "https://anifam.net/api/v1/app";

/// Ids are AniFam's numeric anime ids. Subtitles are remembered per stream URL.
#[derive(Clone, Default)]
pub struct AniFamClient {
    subtitles: Arc<Mutex<HashMap<String, Vec<SubtitleOption>>>>,
}

fn fail(e: impl std::fmt::Display) -> ProviderError {
    ProviderError::Unavailable(format!("AniFam: {e}"))
}

fn text(v: &Value, key: &str) -> Option<String> {
    v[key].as_str().filter(|s| !s.is_empty()).map(str::to_string)
}

fn absolute(path: &str) -> String {
    if path.starts_with("http") {
        path.to_string()
    } else {
        format!("{SITE}/{}", path.trim_start_matches('/'))
    }
}

/// The API sends flags as booleans, numbers or strings.
fn flag(v: &Value) -> Option<bool> {
    match v {
        Value::Bool(b) => Some(*b),
        Value::Number(n) => n.as_f64().map(|n| n != 0.0),
        Value::String(s) => Some(s == "1" || s.eq_ignore_ascii_case("true")),
        _ => None,
    }
}

fn title_of(v: &Value) -> Option<String> {
    ["title", "name", "title_romaji", "title_jp"]
        .iter()
        .find_map(|key| text(v, key))
}

fn media_type(v: &Value) -> MediaType {
    if v["type"].as_str().is_some_and(|t| t.eq_ignore_ascii_case("movie")) {
        MediaType::Movie
    } else {
        MediaType::Series
    }
}

fn catalog<'a>(items: impl Iterator<Item = &'a Value>) -> Vec<CatalogItem> {
    let mut out: Vec<CatalogItem> = Vec::new();
    for item in items {
        let (Some(id), Some(title)) = (item["id"].as_u64(), title_of(item)) else {
            continue;
        };
        let value = id.to_string();
        if out.iter().any(|o| o.id.value == value) {
            continue;
        }
        out.push(CatalogItem {
            id: ProviderMediaId {
                provider: ProviderKind::AniFam,
                value,
            },
            title,
            media_type: media_type(item),
            year: None,
            poster_url: text(item, "poster").map(|p| absolute(&p)),
            season_count: None,
        });
    }
    out
}

async fn call(
    path: &str,
    query: &[(&str, String)],
    body: Option<Value>,
) -> Result<Value, ProviderError> {
    let client = crate::net::shared_http_client();
    let url = format!("{API}{path}");
    let request = match body {
        Some(body) => client.post(url).json(&body),
        None => client.get(url),
    };
    request
        .query(query)
        .header("Accept", "application/json")
        .header("User-Agent", "okhttp/4.12.0")
        .header("x-app-version", "20")
        .header("x-app-platform", "android")
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(fail)?
        .json::<Value>()
        .await
        .map_err(fail)
}

async fn episode_list(id: &str) -> Result<Vec<Value>, ProviderError> {
    let data = call(&format!("/anime/{id}/episodes"), &[], None).await?;
    Ok(data["data"].as_array().cloned().unwrap_or_default())
}

fn number_of(episode: &Value) -> usize {
    episode["number"].as_f64().map_or(1, |n| n as usize)
}

fn subtitle_options(source: &Value) -> Vec<SubtitleOption> {
    let mut list: Vec<(bool, SubtitleOption)> = source["subtitles"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| {
            let url = absolute(&text(s, "url")?);
            let name = text(s, "label")
                .or_else(|| text(s, "lang"))
                .unwrap_or_else(|| "Subtitle".into());
            Some((flag(&s["default"]).unwrap_or(false), SubtitleOption { name, url }))
        })
        .collect();
    // The default track goes first.
    list.sort_by_key(|(default, _)| !*default);
    list.into_iter().map(|(_, option)| option).collect()
}

impl AniFamClient {
    pub fn subtitles_for(&self, stream_url: &str) -> Vec<SubtitleOption> {
        self.subtitles
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(stream_url)
            .cloned()
            .unwrap_or_default()
    }

    /// Every section of the AniFam home feed, without duplicates.
    pub async fn home(&self) -> Result<Vec<CatalogItem>, ProviderError> {
        let data = call("/home", &[], None).await?;
        let sections = [
            "spotlight",
            "trending",
            "latest",
            "new_releases",
            "top_airing",
            "most_popular",
            "completed",
            "top_movies",
        ];
        Ok(catalog(sections.iter().flat_map(|key| {
            data[*key].as_array().into_iter().flatten()
        })))
    }

    fn release(
        &self,
        source: &Value,
        track: &str,
        season: usize,
        episode: usize,
    ) -> Option<Release> {
        let url = absolute(&text(source, "url")?);
        let kind = text(source, "kind").unwrap_or_default().to_ascii_lowercase();
        if kind.contains("embed") || kind.contains("iframe") {
            return None;
        }
        let server = text(source, "server").unwrap_or_else(|| "AniFam".into());
        let height = source["qualities"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|q| q["height"].as_u64())
            .max();
        let mut headers: Vec<(String, String)> = source["media_headers"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
            .collect();
        if headers.is_empty() {
            headers.push(("Referer".into(), format!("{SITE}/")));
        }
        let subtitles = subtitle_options(source);
        if !subtitles.is_empty() {
            self.subtitles
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(url.clone(), subtitles);
        }
        let track = track.to_ascii_uppercase();
        Some(Release {
            provider: ProviderKind::AniFam,
            filename: format!("{server} {track}"),
            quality: Some(height.map_or_else(|| "Auto".into(), |h| format!("{h}p"))),
            codec: None,
            language: Some(track.clone()),
            size_bytes: None,
            season: (season > 0).then_some(season),
            episode: (episode > 0).then_some(episode),
            mirrors: vec![SourceMirror {
                label: format!("{server} ({track})"),
                resolver_url: url,
                headers,
                direct_file: true,
            }],
            resource_id: None,
        })
    }
}

impl Provider for AniFamClient {
    fn id(&self) -> ProviderKind {
        ProviderKind::AniFam
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            supports_pagination: true,
            supports_homepage: true,
            ..Default::default()
        }
    }

    async fn search(&self, query: &str, page: usize) -> Result<Vec<CatalogItem>, ProviderError> {
        if query.trim().is_empty() {
            return Ok(Vec::new());
        }
        let params = [
            ("q", query.trim().to_string()),
            ("page", page.max(1).to_string()),
        ];
        let data = call("/search", &params, None).await?;
        Ok(catalog(data["data"].as_array().into_iter().flatten()))
    }

    async fn details(&self, id: &str) -> Result<MediaDetails, ProviderError> {
        let item = call(&format!("/anime/{id}"), &[], None).await?;
        let media_type = media_type(&item);
        let mut seasons = Vec::new();
        if media_type == MediaType::Series {
            let mut episodes: Vec<Episode> = episode_list(id)
                .await?
                .iter()
                .map(|e| Episode {
                    season: 1,
                    number: number_of(e),
                    title: text(e, "title"),
                    overview: None,
                })
                .collect();
            episodes.sort_by_key(|e| e.number);
            episodes.dedup_by_key(|e| e.number);
            seasons.push(Season {
                number: 1,
                episodes,
            });
        }
        let audios = [("sub", "Sub"), ("dub", "Dub")]
            .iter()
            .filter(|(key, _)| item[*key].as_u64().is_some_and(|n| n > 0))
            .map(|(_, label)| *label)
            .collect::<Vec<_>>()
            .join(", ");
        Ok(MediaDetails {
            id: ProviderMediaId {
                provider: ProviderKind::AniFam,
                value: id.to_string(),
            },
            title: title_of(&item).unwrap_or_else(|| "AniFam".into()),
            media_type,
            year: None,
            description: text(&item, "synopsis"),
            tagline: None,
            imdb_rating: None,
            director: None,
            stars: None,
            prints: None,
            audios: (!audios.is_empty()).then_some(audios),
            poster_url: text(&item, "poster").map(|p| absolute(&p)),
            duration: text(&item, "duration"),
            genres: item["genres"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|g| text(g, "name"))
                .collect(),
            seasons,
            dubs: Vec::new(),
        })
    }
}

impl ReleaseProvider for AniFamClient {
    async fn episode_streams(
        &self,
        id: &str,
        season: usize,
        episode: usize,
    ) -> Result<Vec<Release>, ProviderError> {
        let list = episode_list(id).await?;
        let found = if episode == 0 {
            list.first()
        } else {
            list.iter().find(|e| number_of(e) == episode)
        };
        let Some(found) = found else {
            return Ok(Vec::new());
        };
        let Some(episode_id) = found["id"].as_u64() else {
            return Ok(Vec::new());
        };

        let mut releases: Vec<Release> = Vec::new();
        let mut error = None;
        for (track, key) in [("sub", "has_sub"), ("dub", "has_dub")] {
            if flag(&found[key]) == Some(false) {
                continue;
            }
            let path = format!("/episodes/{episode_id}/play");
            let play = match call(&path, &[], Some(json!({ "track": track }))).await {
                Ok(play) => play,
                Err(e) => {
                    error = Some(e);
                    continue;
                }
            };
            // The server may answer with another track than the one asked for.
            let actual = text(&play, "track").unwrap_or_else(|| track.to_string());
            for source in play["sources"].as_array().into_iter().flatten() {
                let mut source = source.clone();
                if text(&source, "url").is_none()
                    && let Some(server_id) = source["server_id"].as_u64()
                {
                    let path = format!("/episodes/{episode_id}/resolve");
                    let body = json!({ "server_id": server_id, "track": actual });
                    match call(&path, &[], Some(body)).await {
                        Ok(resolved) => source = resolved,
                        Err(e) => error = Some(e),
                    }
                }
                if let Some(release) = self.release(&source, &actual, season, episode)
                    && !releases
                        .iter()
                        .any(|r| r.direct_url() == release.direct_url())
                {
                    releases.push(release);
                }
            }
        }
        match error {
            Some(e) if releases.is_empty() => Err(e),
            _ => Ok(releases),
        }
    }
}
