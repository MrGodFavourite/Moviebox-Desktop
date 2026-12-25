use super::adapter::stream_item_to_release;
use super::client::AddonClient;
use super::models::InstalledAddon;
use crate::providers::models::Release;
use futures::StreamExt;

/// Longest an addon gets to answer, retry included.
const ADDON_STREAM_DEADLINE: std::time::Duration = std::time::Duration::from_secs(45);

pub fn clean_addon_subject_id(subject_id: &str) -> &str {
    subject_id
        .strip_prefix("series:")
        .or_else(|| subject_id.strip_prefix("movie:"))
        .unwrap_or(subject_id)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddonStreamState {
    Loading,
    Found(usize),
    Empty,
    Blocked,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddonStreamStatus {
    pub name: String,
    pub state: AddonStreamState,
}

pub fn extract_addon_name_from_label(label: &str) -> &str {
    label.split(" · ").next().unwrap_or(label).trim()
}

pub fn mirror_matches_addon(mirror_label: &str, addon_name: &str) -> bool {
    let clean_addon = crate::providers::models::clean_stream_text(addon_name);
    let target = if clean_addon.is_empty() {
        addon_name.trim()
    } else {
        clean_addon.as_str()
    };
    if target.is_empty() {
        return false;
    }
    mirror_label.eq_ignore_ascii_case(target)
        || (mirror_label
            .get(..target.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(target))
            && mirror_label
                .get(target.len()..)
                .is_some_and(|rest| rest.starts_with(" · ")))
}

pub fn release_matches_addon(release: &Release, addon_name: &str) -> bool {
    release
        .mirrors
        .iter()
        .any(|m| mirror_matches_addon(&m.label, addon_name))
}

/// Everything one stream lookup learned: the ranked releases, the addons that
/// answered but offered nothing playable, and the addons that failed outright
/// (with the reason), so the UI can say why a source is missing.
#[derive(Debug, Default)]
pub struct StreamAggregation {
    pub releases: Vec<Release>,
    pub blocked: Vec<String>,
    pub failed: Vec<(String, String)>,
    pub statuses: Vec<AddonStreamStatus>,
}

pub async fn aggregate_streams(
    client: &AddonClient,
    addons: &[InstalledAddon],
    subject_id: &str,
    season: usize,
    episode: usize,
    is_series: bool,
) -> (Vec<Release>, Vec<String>) {
    let agg =
        aggregate_streams_detailed(client, addons, subject_id, season, episode, is_series).await;
    (agg.releases, agg.blocked)
}

pub async fn aggregate_streams_detailed(
    client: &AddonClient,
    addons: &[InstalledAddon],
    subject_id: &str,
    season: usize,
    episode: usize,
    is_series: bool,
) -> StreamAggregation {
    aggregate_streams_progressive(
        client,
        addons,
        subject_id,
        season,
        episode,
        is_series,
        |_, _, _| {},
    )
    .await
}

/// Like [`aggregate_streams_detailed`], but every time one more addon answers
/// with something playable, `on_update` gets the ranked list of everything
/// found so far and the number of addons still pending. The final, complete
/// result is still returned at the end.
pub async fn aggregate_streams_progressive(
    client: &AddonClient,
    addons: &[InstalledAddon],
    subject_id: &str,
    season: usize,
    episode: usize,
    is_series: bool,
    mut on_update: impl FnMut(Vec<Release>, usize, Vec<AddonStreamStatus>),
) -> StreamAggregation {
    let clean_id = clean_addon_subject_id(subject_id);
    let media_type = if is_series { "series" } else { "movie" };
    let stream_addons: Vec<&InstalledAddon> = addons
        .iter()
        .filter(|a| {
            a.enabled
                && a.provides_stream
                && (a.types.is_empty()
                    || a.types.iter().any(|t| t.eq_ignore_ascii_case(media_type)))
                && (a.id_prefixes.is_empty()
                    || a.id_prefixes.iter().any(|p| clean_id.starts_with(p.as_str())))
        })
        .collect();

    log::info!(
        "querying {} stream addons for {clean_id}: {}",
        stream_addons.len(),
        stream_addons
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    );
    if stream_addons.is_empty() {
        return StreamAggregation::default();
    }
    let stream_id = if is_series && episode > 0 {
        let suffix = format!(":{season}:{episode}");
        if clean_id.ends_with(&suffix) {
            clean_id.to_string()
        } else {
            format!("{clean_id}{suffix}")
        }
    } else {
        clean_id.to_string()
    };

    let mut statuses: Vec<AddonStreamStatus> = stream_addons
        .iter()
        .map(|a| AddonStreamStatus {
            name: a.name.clone(),
            state: AddonStreamState::Loading,
        })
        .collect();

    let mut tasks = Vec::new();
    for (idx, addon) in stream_addons.into_iter().enumerate() {
        let base_url = AddonClient::base_addon_url(&addon.manifest_url);
        let addon_name = addon.name.clone();
        let client_clone = client.clone();
        let id_clone = stream_id.clone();
        let m_type = media_type.to_string();

        tasks.push(async move {
            // One quick retry covers a dropped connection or a rate-limit
            // blip; the whole attempt still has to fit in the deadline.
            let streams_res = tokio::time::timeout(ADDON_STREAM_DEADLINE, async {
                let first = client_clone
                    .fetch_streams(&base_url, &m_type, &id_clone)
                    .await;
                if first.is_ok() {
                    return first;
                }
                tokio::time::sleep(std::time::Duration::from_millis(700)).await;
                client_clone
                    .fetch_streams(&base_url, &m_type, &id_clone)
                    .await
            })
            .await;
            match streams_res {
                Ok(Ok(items)) => {
                    let mut releases: Vec<Release> = Vec::new();
                    for item in &items {
                        if let Some(rel) =
                            stream_item_to_release(&addon_name, item, season, episode)
                        {
                            releases.push(rel);
                        }
                    }
                    if !items.is_empty() && releases.is_empty() {
                        (idx, releases, Some(addon_name), None)
                    } else {
                        (idx, releases, None, None)
                    }
                }
                Ok(Err(err)) => {
                    log::warn!("addon {addon_name} failed to fetch streams: {err}");
                    (idx, Vec::new(), None, Some((addon_name, err)))
                }
                Err(_) => {
                    log::warn!("addon {addon_name} timed out fetching streams");
                    (
                        idx,
                        Vec::new(),
                        None,
                        Some((addon_name, "timed out".to_string())),
                    )
                }
            }
        });
    }

    let total = tasks.len();
    on_update(Vec::new(), total, statuses.clone());
    let mut pending: futures::stream::FuturesUnordered<_> = tasks.into_iter().collect();
    // One slot per addon, so arrival order never changes the list order.
    let mut per_addon: Vec<Vec<Release>> = vec![Vec::new(); total];
    let mut blocked_addons = Vec::new();
    let mut failed_addons: Vec<(String, String)> = Vec::new();
    let mut answered = 0usize;

    while let Some((idx, releases, blocked, failed)) = pending.next().await {
        answered += 1;
        let stream_count = releases.len();
        per_addon[idx] = releases;
        if let Some(failed_entry) = failed {
            if let Some(status) = statuses.get_mut(idx) {
                status.state = AddonStreamState::Failed(failed_entry.1.clone());
            }
            failed_addons.push(failed_entry);
        } else if let Some(blocked_name) = blocked {
            if let Some(status) = statuses.get_mut(idx) {
                status.state = AddonStreamState::Blocked;
            }
            blocked_addons.push(blocked_name);
        } else if let Some(status) = statuses.get_mut(idx) {
            status.state = if stream_count == 0 {
                AddonStreamState::Empty
            } else {
                AddonStreamState::Found(stream_count)
            };
        }
        // Show what has arrived (and per-addon status updates) while slower addons keep working.
        if answered < total {
            let ranked = merge_releases(per_addon.concat());
            sync_found_counts(&mut statuses, &ranked);
            on_update(ranked, total - answered, statuses.clone());
        }
    }

    let releases = merge_releases(per_addon.concat());
    sync_found_counts(&mut statuses, &releases);
    StreamAggregation {
        releases,
        blocked: blocked_addons,
        failed: failed_addons,
        statuses,
    }
}

fn sync_found_counts(statuses: &mut [AddonStreamStatus], ranked: &[Release]) {
    for status in statuses.iter_mut() {
        if matches!(status.state, AddonStreamState::Found(_)) {
            let count = ranked
                .iter()
                .filter(|r| release_matches_addon(r, &status.name))
                .count();
            status.state = if count > 0 {
                AddonStreamState::Found(count)
            } else {
                AddonStreamState::Empty
            };
        }
    }
}

/// Merges duplicate links. The order is left alone: addons in the order they
/// were installed, and each addon's streams in the order that addon sent them
/// (addons already sort by their own settings).
fn merge_releases(releases: Vec<Release>) -> Vec<Release> {
    let mut merged: Vec<Release> = Vec::new();
    for rel in releases {
        let existing = rel
            .direct_url()
            .and_then(|url| merged.iter().position(|r| r.direct_url() == Some(url)));
        match existing {
            Some(i) => {
                for m in rel.mirrors {
                    if !merged[i]
                        .mirrors
                        .iter()
                        .any(|em| em.resolver_url == m.resolver_url && em.label == m.label)
                    {
                        merged[i].mirrors.push(m);
                    }
                }
            }
            None => merged.push(rel),
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn test_aggregate_streams_merges_deduplicates_sorts_and_reports_unplayable_addons() {
        let listener1 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr1 = listener1.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener1.accept().await {
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf).await;
                let body = r#"{"streams":[
                    {"name":"AddonA 720p","title":"Movie.720p.mp4\n💾 1.0 GB","url":"https://cdn.example.com/720p.mp4"},
                    {"name":"AddonA 4K","title":"Movie.2160p.HEVC.mkv\n💾 10.0 GB","url":"https://cdn.example.com/2160p.mkv"}
                ]}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });

        let listener2 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr2 = listener2.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener2.accept().await {
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf).await;
                let body = r#"{"streams":[
                    {"name":"TorrentOnly","title":"P2P Swarm","infoHash":"not-a-hash"}
                ]}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });

        let addons = vec![
            InstalledAddon {
                manifest_url: format!("http://{addr1}/manifest.json"),
                name: "HTTP Addon".to_string(),
                version: Some("1.0.0".to_string()),
                description: None,
                enabled: true,
                provides_catalog: false,
                provides_meta: false,
                provides_stream: true,
                id_prefixes: vec![],
                types: vec!["movie".to_string()],
                catalogs: vec![],
            },
            InstalledAddon {
                manifest_url: format!("http://{addr2}/manifest.json"),
                name: "P2P Addon".to_string(),
                version: Some("1.0.0".to_string()),
                description: None,
                enabled: true,
                provides_catalog: false,
                provides_meta: false,
                provides_stream: true,
                id_prefixes: vec![],
                types: vec!["movie".to_string()],
                catalogs: vec![],
            },
        ];

        let client = AddonClient::new();
        let (releases, blocked) =
            aggregate_streams(&client, &addons, "tt1234567", 0, 0, false).await;
        assert_eq!(blocked, vec!["P2P Addon".to_string()]);
        assert_eq!(releases.len(), 2);
        // kept in the order the addon sent them
        assert_eq!(releases[0].quality.as_deref(), Some("720p"));
        assert_eq!(releases[1].quality.as_deref(), Some("2160p"));
    }

    #[test]
    fn test_clean_addon_subject_id_preserves_namespaces() {
        assert_eq!(clean_addon_subject_id("series:kitsu:12345"), "kitsu:12345");
        assert_eq!(clean_addon_subject_id("movie:kitsu:999"), "kitsu:999");
        assert_eq!(clean_addon_subject_id("series:tt0903747"), "tt0903747");
        assert_eq!(clean_addon_subject_id("movie:tt1234567"), "tt1234567");
        assert_eq!(clean_addon_subject_id("tt1234567"), "tt1234567");
    }

    #[test]
    fn addon_label_matching_handles_prefixes_and_unicode() {
        assert_eq!(
            extract_addon_name_from_label("Torrentio · Torrent · 12 seeds"),
            "Torrentio"
        );
        assert_eq!(extract_addon_name_from_label("PenguPlay"), "PenguPlay");
        assert!(mirror_matches_addon("Torrentio · Torrent · 12 seeds", "Torrentio"));
        assert!(mirror_matches_addon("PenguPlay", "PenguPlay"));
        assert!(!mirror_matches_addon("TorrentioPlus · 1080p", "Torrentio"));
        assert!(!mirror_matches_addon("Flix-Streams", ""));
    }
}
