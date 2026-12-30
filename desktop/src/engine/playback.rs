//! Async details, stream aggregation, mirror resolution, subtitle download, and media downloads.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use moviebox_tui::download::{DownloadOutcome, DownloadProgress};
use moviebox_tui::providers::addons::aggregator::{aggregate_streams_progressive, clean_addon_subject_id};
use moviebox_tui::providers::models::{
    MediaDetails, PlaybackSource, ProviderError, ProviderKind, Release, ResolutionIntent,
    SubtitleOption,
};
use moviebox_tui::providers::ReleaseProvider;
use moviebox_tui::service::MovieBoxService;

pub async fn fetch_details(
    service: &MovieBoxService,
    provider: ProviderKind,
    subject_id: &str,
) -> Result<MediaDetails, String> {
    service
        .details_typed(provider, subject_id)
        .await
        .map_err(|e| e.user_message(provider))
}

pub async fn fetch_streams<F>(
    service: &MovieBoxService,
    details: &MediaDetails,
    subject_id: &str,
    season: usize,
    episode: usize,
    mut on_partial: F,
) -> Result<(Vec<Release>, Vec<SubtitleOption>), String>
where
    F: FnMut(Vec<Release>),
{
    let provider = details.id.provider;
    let is_series = details.is_series();

    let streams = match provider {
        ProviderKind::MovieBox => service
            .client
            .episode_streams(subject_id, season, episode)
            .await
            .map_err(|e| e.user_message(provider))?,
        ProviderKind::FourKHdHub => {
            let fourk = service
                .fourk_client
                .as_ref()
                .ok_or_else(|| "4KHDHub client unavailable".to_string())?;
            fourk
                .episode_streams(subject_id, season, episode)
                .await
                .map_err(|e| e.user_message(provider))?
        }
        ProviderKind::Dramachi => service
            .dramachi_client
            .episode_streams(subject_id, season, episode)
            .await
            .map_err(|e| ProviderError::from(e).user_message(provider))?,
        ProviderKind::MxPlayer => service
            .mx_client
            .episode_streams(subject_id, season, episode)
            .await
            .map_err(|e| e.user_message(provider))?,
        ProviderKind::AniFam => service
            .anifam_client
            .episode_streams(subject_id, season, episode)
            .await
            .map_err(|e| e.user_message(provider))?,
        ProviderKind::BdixCircleFtp => service
            .circleftp_client
            .episode_streams(subject_id, season, episode)
            .await
            .map_err(|e| e.user_message(provider))?,
        ProviderKind::BdixDhakaFlix => service
            .dhakaflix_client
            .episode_streams(subject_id, season, episode)
            .await
            .map_err(|e| e.user_message(provider))?,
        ProviderKind::Addons => {
            let addons = tokio::task::spawn_blocking(moviebox_tui::config::load_addons)
                .await
                .unwrap_or_default();
            if !addons.iter().any(|a| a.enabled && a.provides_stream) {
                return Err(
                    "No stream addons are enabled. Install one in Menu > Addons & Sources."
                        .to_string(),
                );
            }
            let agg = aggregate_streams_progressive(
                &service.addon_client,
                &addons,
                subject_id,
                season,
                episode,
                is_series,
                |partial_releases, _remaining, _statuses| {
                    if !partial_releases.is_empty() {
                        on_partial(partial_releases);
                    }
                },
            )
            .await;
            if agg.releases.is_empty() {
                if agg.statuses.is_empty() {
                    let clean_id = clean_addon_subject_id(subject_id);
                    let kind = if is_series { "series" } else { "movie" };
                    return Err(format!(
                        "No enabled stream addon supports ID '{clean_id}' ({kind}). Use a Cinemeta/IMDb catalog or install an addon supporting this ID prefix."
                    ));
                }
                // Say why, instead of an empty list the user cannot act on.
                let mut reasons: Vec<String> = agg
                    .failed
                    .iter()
                    .map(|(name, reason)| format!("{name} ({reason})"))
                    .collect();
                reasons.extend(
                    agg.blocked
                        .iter()
                        .map(|name| format!("{name} (no playable streams)")),
                );
                return Err(if reasons.is_empty() {
                    "No addon returned streams for this title.".to_string()
                } else {
                    format!("No streams from: {}", reasons.join(", "))
                });
            }
            agg.releases
        }
    };

    // Fetch external subtitles for MovieBox releases if a resource_id is available.
    let mut subtitles = Vec::new();
    if provider == ProviderKind::MovieBox {
        if let Some(res_id) = streams
            .iter()
            .find_map(|r| r.resource_id.as_deref())
            .filter(|s| !s.is_empty())
        {
            let siblings = details.sibling_ids();
            if let Ok(caps) = service
                .get_ext_captions(subject_id, res_id, &siblings, season, episode)
                .await
            {
                subtitles = caps;
            }
        }
    }

    Ok((streams, subtitles))
}

pub async fn resolve_release(
    service: &MovieBoxService,
    release: &Release,
    intent: ResolutionIntent,
    subtitles: &[SubtitleOption],
) -> Result<PlaybackSource, String> {
    let mut source = if release.provider == ProviderKind::FourKHdHub {
        let needs_resolve = release.mirrors.iter().any(|m| !m.direct_file);
        if needs_resolve {
            let fourk = service
                .fourk_client
                .as_ref()
                .ok_or_else(|| "4KHDHub resolver unavailable".to_string())?;
            fourk
                .resolve_release(release, intent)
                .await
                .map_err(|e| format!("Failed to resolve stream mirror: {e}"))?
        } else {
            direct_playback_source(release)?
        }
    } else {
        direct_playback_source(release)?
    };

    // Resolve Stremio addon torrent/magnet gateway URLs via librqbit torrent engine.
    if release.provider == ProviderKind::Addons
        && moviebox_tui::providers::addons::torrent::is_gateway_stream_url(&source.url)
    {
        moviebox_tui::torrent_engine::begin_session();
        let prepared = tokio::time::timeout(
            std::time::Duration::from_secs(100),
            moviebox_tui::providers::addons::torrent::prepare_playback_url(
                &source.url,
                release.season,
                release.episode,
            ),
        )
        .await
        .map_err(|_| "Torrent stream preparation timed out.".to_string())?
        .map_err(|e| format!("Torrent error: {e}"))?;
        source.url = prepared;
    }

    // AniFam subtitles belong to the chosen stream.
    let own_subtitles = if release.provider == ProviderKind::AniFam {
        service.anifam_client.subtitles_for(&source.url)
    } else {
        Vec::new()
    };
    let subtitles = if own_subtitles.is_empty() {
        subtitles
    } else {
        own_subtitles.as_slice()
    };

    // Download the best English (or first) subtitle to a local file for playback.
    if intent == ResolutionIntent::Playback && source.subtitle.is_none() && !subtitles.is_empty() {
        let preferred = subtitles
            .iter()
            .find(|s| {
                let lower = s.name.to_ascii_lowercase();
                lower.contains("english") || lower == "en" || lower.starts_with("en ")
            })
            .or_else(|| subtitles.first());

        if let Some(sub) = preferred {
            if let Ok(path) = service
                .download_subtitle_file(&sub.url, &source.headers, None)
                .await
            {
                source.subtitle = Some(path.to_string_lossy().into_owned());
            }
        }
    }

    Ok(source)
}

fn direct_playback_source(release: &Release) -> Result<PlaybackSource, String> {
    let mirror = release
        .mirrors
        .first()
        .ok_or_else(|| "Selected stream has no playable URL.".to_string())?;
    if mirror.resolver_url.trim().is_empty() {
        return Err("Selected stream URL is empty.".to_string());
    }
    Ok(PlaybackSource {
        provider: release.provider,
        url: mirror.resolver_url.clone(),
        headers: mirror.headers.clone(),
        subtitle: None,
        source_label: release.source_label().to_string(),
        max_height: Some(release.resolution_u64()).filter(|&h| h > 0),
    })
}

pub async fn download_media<F>(
    service: &MovieBoxService,
    details: &MediaDetails,
    release: &Release,
    season: usize,
    episode: usize,
    custom_dir: Option<&Path>,
    cancel: Arc<AtomicBool>,
    mut on_progress: F,
) -> Result<PathBuf, String>
where
    F: FnMut(DownloadProgress),
{
    let source = resolve_release(service, release, ResolutionIntent::Download, &[]).await?;
    let lower_url = source.url.to_ascii_lowercase();
    let is_hls = lower_url
        .split(['?', '#'])
        .next()
        .is_some_and(|p| p.ends_with(".m3u8"));
    if is_hls || moviebox_tui::player::is_dash_url(&source.url) {
        return Err(
            "This is a segmented (DASH/HLS) stream, which cannot be downloaded here.".to_string(),
        );
    }
    let base_dir = moviebox_tui::service::resolve_download_dir(custom_dir);
    let safe_title = moviebox_tui::download::safe_file_stem(&details.title);
    let (target_dir, file_stem) = moviebox_tui::download::resolve_media_target(
        &base_dir,
        &safe_title,
        details.is_series(),
        season,
        episode,
    );
    // Keep different dubs and qualities of one title in separate files.
    let mut tags = Vec::new();
    if let Some(lang) = release.language.as_deref().map(str::trim) {
        if !lang.is_empty() {
            tags.push(lang.to_string());
        }
    }
    let height = release.resolution_u64();
    if height > 0 {
        tags.push(format!("{height}p"));
    }
    let file_stem = if tags.is_empty() {
        file_stem.to_string()
    } else {
        let suffix = moviebox_tui::download::safe_file_stem(&tags.join(" "));
        format!("{file_stem} - {suffix}")
    };
    tokio::fs::create_dir_all(&target_dir)
        .await
        .map_err(|e| format!("Cannot create download directory: {e}"))?;

    let ext = guess_extension(&source.url, &release.filename);
    let destination = target_dir.join(format!("{file_stem}.{ext}"));

    let dl_client = if source.headers.is_empty() {
        service.http_client.clone()
    } else {
        let mut hmap = reqwest::header::HeaderMap::new();
        for (k, v) in &source.headers {
            if let (Ok(name), Ok(val)) = (
                reqwest::header::HeaderName::from_bytes(k.as_bytes()),
                reqwest::header::HeaderValue::from_str(v),
            ) {
                hmap.insert(name, val);
            }
        }
        reqwest::Client::builder()
            .dns_resolver(Arc::new(moviebox_tui::net::FallbackResolver::new()))
            .default_headers(hmap)
            .build()
            .unwrap_or_else(|_| service.http_client.clone())
    };

    let outcome = moviebox_tui::download::download(
        &dl_client,
        &source.url,
        &destination,
        cancel,
        |progress| on_progress(progress),
    )
    .await
    .map_err(|e| e.user_message())?;

    match outcome {
        DownloadOutcome::Completed { .. } => Ok(destination),
        DownloadOutcome::Paused { .. } => Err("Cancelled.".to_string()),
    }
}

fn guess_extension(url: &str, filename: &str) -> &'static str {
    let combined = format!("{filename} {url}").to_ascii_lowercase();
    if combined.contains(".mkv") {
        "mkv"
    } else if combined.contains(".webm") {
        "webm"
    } else if combined.contains(".avi") {
        "avi"
    } else {
        "mp4"
    }
}
