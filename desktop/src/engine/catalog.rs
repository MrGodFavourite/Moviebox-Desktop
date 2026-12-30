//! Catalog, local library (Continue Watching & Favorites), and homepage fetching.

use moviebox_tui::favorites::FavoritesManager;
use moviebox_tui::history::HistoryManager;
use moviebox_tui::providers::models::{CatalogItem, MediaType, ProviderError, ProviderKind};
use moviebox_tui::service::MovieBoxService;

use crate::engine::EngineEvent;
use crate::state::home::HomeCard;

pub async fn load_local_library() -> (Vec<HomeCard>, Vec<HomeCard>) {
    tokio::task::spawn_blocking(|| {
        let history = HistoryManager::new();
        let favorites = FavoritesManager::new();

        let mut cw: Vec<HomeCard> = history
            .recent
            .iter()
            .rev()
            .take(24)
            .map(|item| {
                let provider =
                    ProviderKind::parse(&item.provider).unwrap_or(ProviderKind::MovieBox);
                HomeCard {
                    id: item.subject_id.clone(),
                    provider,
                    title: item.title.clone(),
                    year: item.release_year.clone(),
                    duration: None,
                    rating: None,
                    media_type: if item.stype == 2 {
                        MediaType::Series
                    } else {
                        MediaType::Movie
                    },
                    poster_url: item.cover_url.clone(),
                    season: if item.stype == 2 { item.season } else { 0 },
                    episode: if item.stype == 2 { item.episode.max(1) } else { 0 },
                    progress: item.progress_percentage(),
                }
            })
            .collect();

        cw.truncate(20);

        let favs: Vec<HomeCard> = favorites
            .items
            .iter()
            .rev()
            .map(|item| {
                let provider =
                    ProviderKind::parse(&item.provider).unwrap_or(ProviderKind::MovieBox);
                HomeCard {
                    id: item.subject_id.clone(),
                    provider,
                    title: item.title.clone(),
                    year: item.release_year.clone(),
                    duration: None,
                    rating: None,
                    media_type: if item.stype == 2 {
                        MediaType::Series
                    } else {
                        MediaType::Movie
                    },
                    poster_url: item.cover_url.clone(),
                    season: 0,
                    episode: if item.stype == 2 { 1 } else { 0 },
                    progress: None,
                }
            })
            .collect();

        (cw, favs)
    })
    .await
    .unwrap_or_default()
}

pub async fn fetch_home(
    service: &MovieBoxService,
    req: u64,
    provider: ProviderKind,
) -> EngineEvent {
    match provider {
        ProviderKind::MovieBox => match service.homepage("2", 1).await {
            Ok((items, metrics)) => {
                let cards = items
                    .into_iter()
                    .map(|item| {
                        let rating = metrics
                            .get(&item.id.value)
                            .and_then(|m| m.rating)
                            .filter(|r| *r > 0.0)
                            .map(|r| format!("{r:.1}"));
                        let poster_url = item
                            .poster_url
                            .as_deref()
                            .map(|u| moviebox_tui::service::upgrade_poster_url(u).into_owned());
                        HomeCard {
                            id: item.id.value,
                            provider: item.id.provider,
                            title: item.title,
                            year: item.year.unwrap_or_default(),
                            duration: None,
                            rating,
                            media_type: item.media_type,
                            poster_url,
                            season: 0,
                            episode: if item.media_type == MediaType::Series { 1 } else { 0 },
                            progress: None,
                        }
                    })
                    .collect();
                EngineEvent::HomeLoaded {
                    req,
                    provider,
                    title: "Trending Now".to_string(),
                    cards,
                }
            }
            Err(err) => EngineEvent::HomeFailed {
                req,
                provider,
                error: format!("Could not load Trending Now: {err}"),
            },
        },
        ProviderKind::Addons => {
            let addons = tokio::task::spawn_blocking(moviebox_tui::config::load_addons)
                .await
                .unwrap_or_default();
            let catalog_target = addons.into_iter().find_map(|addon| {
                if !addon.enabled || !addon.provides_catalog {
                    return None;
                }
                addon
                    .catalogs
                    .into_iter()
                    .next()
                    .map(|cat| (addon.manifest_url, cat.r#type, cat.id, cat.name))
            });
            let Some((manifest_url, media_type, cat_id, cat_name)) = catalog_target else {
                return EngineEvent::HomeFailed {
                    req,
                    provider,
                    error: "No enabled addon catalog found. Press M or / to search.".to_string(),
                };
            };
            match service
                .fetch_addon_catalog(&manifest_url, &media_type, &cat_id)
                .await
            {
                Ok(items) => {
                    let cards = items
                        .into_iter()
                        .map(|item| HomeCard {
                            id: item.id.value,
                            provider: item.id.provider,
                            title: item.title,
                            year: item.year.unwrap_or_default(),
                            duration: None,
                            rating: None,
                            media_type: item.media_type,
                            poster_url: item.poster_url,
                            season: 0,
                            episode: if item.media_type == MediaType::Series { 1 } else { 0 },
                            progress: None,
                        })
                        .collect();
                    let title = cat_name
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("Addons Catalog")
                        .to_string();
                    EngineEvent::HomeLoaded {
                        req,
                        provider,
                        title,
                        cards,
                    }
                }
                Err(err) => EngineEvent::HomeFailed {
                    req,
                    provider,
                    error: format!("Could not load addon catalog: {err}"),
                },
            }
        }
        ProviderKind::FourKHdHub => {
            let result = match service.fourk_client.as_ref() {
                Some(client) => client
                    .latest()
                    .await
                    .map_err(|e| ProviderError::from(e).user_message(provider)),
                None => Err("4KHDHub client unavailable".to_string()),
            };
            listing_event(req, provider, "Latest on 4KHDHub", result)
        }
        ProviderKind::Dramachi => {
            let result = service
                .dramachi_client
                .browse()
                .await
                .map_err(|e| ProviderError::from(e).user_message(provider));
            listing_event(req, provider, "Browse Dramachi", result)
        }
        ProviderKind::MxPlayer => {
            let result = service
                .mx_client
                .home()
                .await
                .map_err(|e| e.user_message(provider));
            listing_event(req, provider, "MX Player", result)
        }
        ProviderKind::AniFam => {
            let result = service
                .anifam_client
                .home()
                .await
                .map_err(|e| e.user_message(provider));
            listing_event(req, provider, "AniFam", result)
        }
        other => EngineEvent::HomeLoaded {
            req,
            provider: other,
            title: format!("{} — Press M or / to search", other.label()),
            cards: Vec::new(),
        },
    }
}

fn listing_event(
    req: u64,
    provider: ProviderKind,
    title: &str,
    result: Result<Vec<CatalogItem>, String>,
) -> EngineEvent {
    match result {
        Ok(items) if !items.is_empty() => EngineEvent::HomeLoaded {
            req,
            provider,
            title: title.to_string(),
            cards: items
                .into_iter()
                .map(|item| HomeCard {
                    id: item.id.value,
                    provider: item.id.provider,
                    title: item.title,
                    year: item.year.unwrap_or_default(),
                    duration: None,
                    rating: None,
                    media_type: item.media_type,
                    poster_url: item.poster_url,
                    season: 0,
                    episode: if item.media_type == MediaType::Series { 1 } else { 0 },
                    progress: None,
                })
                .collect(),
        },
        Ok(_) => EngineEvent::HomeFailed {
            req,
            provider,
            error: format!("{} returned no titles. Press / to search.", provider.label()),
        },
        Err(error) => EngineEvent::HomeFailed {
            req,
            provider,
            error,
        },
    }
}
