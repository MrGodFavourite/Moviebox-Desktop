//! MX Player provider. Ported from AnyFilm (MIT, Copyright (c) 2026 solo12345689).
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde_json::Value;

use super::models::{
    CatalogItem, Episode, MediaDetails, MediaType, ProviderError, ProviderKind, ProviderMediaId,
    Release, Season, SourceMirror,
};
use super::{Provider, ProviderCapabilities, ReleaseProvider};

const API: &str = "https://api.mxplayer.in/v1/web";
const CDN: &str = "https://d3sgzbosmwirao.cloudfront.net";
const SITE: &str = "https://www.mxplayer.in";
const HOME_TAB: &str = "/home/tab/87c3ddc974dcf12294e9412bec44b097";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/125.0.0.0 Safari/537.36";

/// Ids are "type~id". Search results are kept for titles and posters.
#[derive(Clone, Default)]
pub struct MxPlayerClient {
    seen: Arc<Mutex<HashMap<String, Value>>>,
}

fn text(v: &Value, key: &str) -> Option<String> {
    v[key].as_str().filter(|s| !s.is_empty()).map(str::to_string)
}

fn absolute(path: &str) -> String {
    if path.starts_with("http") {
        ["https://isa-1.mxplay.com", "https://isa-2.mxplay.com", "https://qqcdn.mxplay.com"]
            .iter()
            .fold(path.to_string(), |p, host| p.replace(host, CDN))
    } else {
        format!("{CDN}/{}", path.trim_start_matches('/'))
    }
}

fn poster(v: &Value) -> Option<String> {
    let images = v["imageInfo"].as_array()?;
    let best = images
        .iter()
        .find(|i| i["type"].as_str().is_some_and(|t| t.contains("portrait")))
        .or_else(|| images.first())?;
    text(best, "url").map(|u| absolute(&u))
}

/// Playable URLs, HLS first. DASH is kept so there is a second choice.
fn stream_urls(stream: &Value) -> Vec<(&'static str, String)> {
    let first = |paths: &[&str]| {
        paths
            .iter()
            .filter_map(|p| stream.pointer(p)?.as_str())
            .find(|s| !s.is_empty() && *s != "null")
            .map(absolute)
    };
    let hls = first(&[
        "/hls/high",
        "/hls/base",
        "/hls/main",
        "/thirdParty/hlsUrl",
        "/altBalaji/hlsUrl",
        "/mxplay/hls/high",
    ]);
    let dash = first(&[
        "/dash/high",
        "/dash/base",
        "/dash/main",
        "/thirdParty/dashUrl",
        "/altBalaji/dashUrl",
        "/mxplay/dash/high",
    ]);
    [("HLS", hls), ("DASH", dash)]
        .into_iter()
        .filter_map(|(kind, url)| Some((kind, url?)))
        .collect()
}

async fn call(path: &str, query: &[(&str, &str)], post: bool) -> Result<Value, ProviderError> {
    let mut params = vec![
        ("device-density", "2"),
        ("platform", "com.mxplay.desktop"),
        ("content-languages", "hi,en"),
        ("kids-mode-enabled", "false"),
        ("userid", "8f1c2a4e-5b7d-4c9a-9e31-2d6f0a7b4c15"),
    ];
    params.extend_from_slice(query);
    let url = reqwest::Url::parse_with_params(&format!("{API}{path}"), &params)
        .map_err(|e| ProviderError::Unavailable(e.to_string()))?;
    let client = crate::net::shared_http_client();
    let request = if post {
        client.post(url).header("Content-Type", "application/json").body("{}")
    } else {
        client.get(url)
    };
    let fail = |e: reqwest::Error| ProviderError::Unavailable(format!("MX Player: {e}"));
    let body = request
        .header("User-Agent", USER_AGENT)
        .header("Referer", format!("{SITE}/"))
        .header("Origin", SITE)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(fail)?
        .text()
        .await
        .map_err(fail)?;
    let mut json: Value = serde_json::from_str(&body)
        .map_err(|e| ProviderError::Unavailable(format!("MX Player: {e}")))?;
    Ok(if json["data"].is_object() { json["data"].take() } else { json })
}

/// All episodes of a season, following the "next" page token.
async fn episodes(season_id: &str) -> Result<Vec<Value>, ProviderError> {
    let mut all = Vec::new();
    let mut next = String::new();
    for _ in 0..40 {
        let extra: Vec<(String, String)> = reqwest::Url::parse(&format!("{SITE}/?{next}"))
            .map(|u| u.query_pairs().into_owned().collect())
            .unwrap_or_default();
        let mut query = vec![("type", "season"), ("id", season_id), ("sortOrder", "0")];
        query.extend(extra.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        let page = call("/detail/tab/tvshowepisodes", &query, false).await?;
        let Some(items) = page["items"].as_array().filter(|i| !i.is_empty()) else { break };
        all.extend(items.iter().cloned());
        match text(&page, "next") {
            Some(n) if n != next => next = n,
            _ => break,
        }
    }
    Ok(all)
}

/// The first number in a title such as "Season 2".
fn number_in(title: &str) -> Option<usize> {
    title
        .split(|c: char| !c.is_ascii_digit())
        .find_map(|part| part.parse().ok())
}

/// (season number, season id)
async fn seasons(kind: &str, id: &str) -> Result<Vec<(usize, String)>, ProviderError> {
    if kind == "season" {
        return Ok(vec![(1, id.to_string())]);
    }
    let data = call("/detail/tab/tvshowseasons", &[("type", "tvshow"), ("id", id)], false).await?;
    let mut list: Vec<(usize, String)> = data["items"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(i, s)| {
            let number = s["seasonNo"]
                .as_u64()
                .or_else(|| s["season_no"].as_u64())
                .map(|n| n as usize)
                .or_else(|| number_in(s["title"].as_str()?))
                .unwrap_or(i + 1);
            Some((number.max(1), text(s, "id")?))
        })
        .collect();
    list.sort();
    Ok(list)
}

fn number_of(episode: &Value, index: usize) -> usize {
    episode["episodeNo"].as_u64().filter(|n| *n > 0).map_or(index + 1, |n| n as usize)
}

fn is_show(kind: &str) -> bool {
    matches!(kind, "tvshow" | "season" | "show" | "series")
}

impl MxPlayerClient {
    fn catalog(&self, items: Vec<&Value>) -> Vec<CatalogItem> {
        let mut out: Vec<CatalogItem> = Vec::new();
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        for item in items {
            let (Some(id), Some(title)) = (text(item, "id"), text(item, "title")) else {
                continue;
            };
            let kind = text(item, "type").unwrap_or_else(|| "movie".into()).to_lowercase();
            let value = format!("{kind}~{id}");
            if poster(item).is_none() || out.iter().any(|o| o.id.value == value) {
                continue;
            }
            seen.insert(value.clone(), item.clone());
            out.push(CatalogItem {
                id: ProviderMediaId {
                    provider: ProviderKind::MxPlayer,
                    value,
                },
                title,
                media_type: if is_show(&kind) {
                    MediaType::Series
                } else {
                    MediaType::Movie
                },
                year: text(item, "releaseDate").and_then(|d| d.get(..4).map(str::to_string)),
                poster_url: poster(item),
                season_count: None,
            });
        }
        out
    }

    /// Movies and shows from the first pages of MX Player's web home tab.
    pub async fn home(&self) -> Result<Vec<CatalogItem>, ProviderError> {
        let mut found: Vec<Value> = Vec::new();
        let mut next = String::new();
        for _ in 0..3 {
            let extra: Vec<(String, String)> = reqwest::Url::parse(&format!("{SITE}/?{next}"))
                .map(|u| u.query_pairs().into_owned().collect())
                .unwrap_or_default();
            let mut query: Vec<(&str, &str)> = Vec::new();
            if !extra.iter().any(|(k, _)| k == "pageSize") {
                query.push(("pageSize", "20"));
            }
            query.extend(extra.iter().map(|(k, v)| (k.as_str(), v.as_str())));
            let data = match call(HOME_TAB, &query, false).await {
                Ok(data) => data,
                // Keep what earlier pages returned.
                Err(_) if !found.is_empty() => break,
                Err(e) => return Err(e),
            };
            found.extend(
                data["sections"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .flat_map(|section| section["items"].as_array().into_iter().flatten())
                    .filter(|item| {
                        item["type"]
                            .as_str()
                            .is_some_and(|t| t == "movie" || is_show(t))
                    })
                    .cloned(),
            );
            match text(&data, "next") {
                Some(n) if n != next => next = n,
                _ => break,
            }
        }
        Ok(self.catalog(found.iter().collect()))
    }
}

impl Provider for MxPlayerClient {
    fn id(&self) -> ProviderKind {
        ProviderKind::MxPlayer
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            supports_subtitles: false,
            ..Default::default()
        }
    }

    async fn search(&self, query: &str, page: usize) -> Result<Vec<CatalogItem>, ProviderError> {
        if page > 1 || query.trim().is_empty() {
            return Ok(Vec::new());
        }
        let data = call("/search/resultv2", &[("query", query.trim())], true).await?;
        let mut items: Vec<&Value> = data["items"].as_array().into_iter().flatten().collect();
        for section in data["sections"].as_array().into_iter().flatten() {
            items.extend(section["items"].as_array().into_iter().flatten());
        }
        Ok(self.catalog(items))
    }

    async fn details(&self, value: &str) -> Result<MediaDetails, ProviderError> {
        let (kind, id) = value.split_once('~').unwrap_or(("movie", value));
        let cached = self.seen.lock().unwrap_or_else(|e| e.into_inner()).get(value).cloned();
        let item = match cached {
            Some(item) => item,
            None => call("/detail/video", &[("type", kind), ("id", id)], false).await?,
        };
        let mut list = Vec::new();
        if is_show(kind) {
            for (number, season_id) in seasons(kind, id).await? {
                let found = episodes(&season_id).await?;
                list.push(Season {
                    number,
                    episodes: found
                        .iter()
                        .enumerate()
                        .map(|(i, e)| Episode {
                            season: number,
                            number: number_of(e, i),
                            title: text(e, "title"),
                            overview: text(e, "description"),
                        })
                        .collect(),
                });
            }
            // Some shows list no season, only a first video.
            if list.is_empty() && item["firstVideo"].is_object() {
                list.push(Season {
                    number: 1,
                    episodes: vec![Episode {
                        season: 1,
                        number: 1,
                        title: text(&item["firstVideo"], "title"),
                        overview: None,
                    }],
                });
            }
        }
        Ok(MediaDetails {
            id: ProviderMediaId { provider: ProviderKind::MxPlayer, value: value.to_string() },
            title: text(&item, "title").unwrap_or_else(|| "MX Player".into()),
            media_type: if is_show(kind) { MediaType::Series } else { MediaType::Movie },
            year: text(&item, "releaseDate").and_then(|d| d.get(..4).map(str::to_string)),
            description: text(&item, "description"),
            tagline: None,
            imdb_rating: None,
            director: None,
            stars: None,
            prints: None,
            audios: None,
            poster_url: poster(&item),
            duration: None,
            genres: item["genres"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|g| g.as_str().map(str::to_string))
                .collect(),
            seasons: list,
            dubs: Vec::new(),
        })
    }
}

impl ReleaseProvider for MxPlayerClient {
    async fn episode_streams(
        &self,
        value: &str,
        season: usize,
        episode: usize,
    ) -> Result<Vec<Release>, ProviderError> {
        let (kind, id) = value.split_once('~').unwrap_or(("movie", value));
        let video = if is_show(kind) {
            let list = seasons(kind, id).await?;
            if list.is_empty() && season <= 1 && episode <= 1 {
                let data = call("/detail/video", &[("type", kind), ("id", id)], false).await?;
                data["firstVideo"].clone()
            } else {
                let Some((_, season_id)) = list.iter().find(|s| s.0 == season.max(1)) else {
                    return Ok(Vec::new());
                };
                let found = episodes(season_id).await?;
                found
                    .into_iter()
                    .enumerate()
                    .find(|(i, e)| number_of(e, *i) == episode.max(1))
                    .map(|(_, e)| e)
                    .unwrap_or_default()
            }
        } else {
            call("/detail/video", &[("type", kind), ("id", id)], false).await?
        };
        let mut urls = stream_urls(&video["stream"]);
        if urls.is_empty()
            && let (Some(t), Some(i)) = (text(&video, "type"), text(&video, "id"))
        {
            let full = call("/detail/video", &[("type", &t), ("id", &i)], false).await?;
            urls = stream_urls(&full["stream"]);
        }
        Ok(urls
            .into_iter()
            .map(|(format, resolver_url)| Release {
                provider: ProviderKind::MxPlayer,
                filename: format!("MX Player {format}"),
                quality: Some("Auto".into()),
                codec: None,
                language: None,
                size_bytes: None,
                season: (season > 0).then_some(season),
                episode: (episode > 0).then_some(episode),
                mirrors: vec![SourceMirror {
                    label: format!("MX Player {format}"),
                    resolver_url,
                    headers: vec![
                        ("Referer".into(), format!("{SITE}/")),
                        ("User-Agent".into(), USER_AGENT.into()),
                    ],
                    direct_file: true,
                }],
                resource_id: None,
            })
            .collect())
    }
}
