//! Async tokio engine bridge for MovieBox Desktop.
//!
//! All network, disk, playback, download, Live TV proxy, addon server, backup,
//! and update operations run on the background tokio runtime. The UI thread only
//! sends `EngineCommand` and polls `EngineEvent`, waking egui via `request_repaint()`.

pub mod catalog;
pub mod playback;
pub mod player;

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;

use moviebox_tui::config::Config;
use moviebox_tui::favorites::{FavoriteItem, FavoritesManager};
use moviebox_tui::history::{HistoryManager, WatchHistoryItem};
use moviebox_tui::providers::addons::models::InstalledAddon;
use moviebox_tui::providers::models::{
    MediaDetails, ProviderKind, Release, ResolutionIntent, SubtitleOption,
};
use moviebox_tui::service::MovieBoxService;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

use crate::livetv::models::{CountryItem, LiveChannel};
use crate::livetv::proxy::LiveTvProxy;
use crate::platform::StorageChoice;
use crate::prefs::DesktopPrefs;
use crate::services::addons_web::AddonWebServerHandle;
use crate::services::updater::ReleaseInfo;
use crate::state::home::HomeCard;

#[derive(Debug, Clone)]
pub enum EngineCommand {
    LoadInitial {
        req: u64,
        provider: ProviderKind,
    },
    LoadHome {
        req: u64,
        provider: ProviderKind,
    },
    SyncProgress,
    CancelDownload,
    Search {
        req: u64,
        provider: ProviderKind,
        query: String,
    },
    Suggest {
        query: String,
    },
    FetchDetails {
        req: u64,
        provider: ProviderKind,
        subject_id: String,
        season: usize,
        episode: usize,
        fallback_details: MediaDetails,
    },
    FetchStreams {
        req: u64,
        details: MediaDetails,
        subject_id: String,
        season: usize,
        episode: usize,
    },
    PlayRelease {
        details: MediaDetails,
        release: Release,
        subtitles: Vec<SubtitleOption>,
        season: usize,
        episode: usize,
        prefs: DesktopPrefs,
    },
    DownloadRelease {
        details: MediaDetails,
        release: Release,
        season: usize,
        episode: usize,
        custom_dir: String,
    },
    ToggleFavorite {
        details: MediaDetails,
    },
    ClearHistory,
    RemoveHistory(moviebox_tui::providers::models::ProviderKind, String),
    SaveConfig(Config),
    // Addons
    LoadAddons,
    InstallAddon {
        manifest_url: String,
    },
    ToggleAddon {
        id: String,
    },
    RemoveAddon {
        id: String,
    },
    StartAddonWebServer,
    StopAddonWebServer,
    // Live TV
    InitLiveTv {
        req: u64,
        saved_code: String,
        manually_set: bool,
    },
    FetchLiveChannels {
        req: u64,
        country_code: String,
    },
    PlayLiveChannel {
        channel: LiveChannel,
        prefs: DesktopPrefs,
    },
    /// Resolve a channel to a playable (proxied) URL for the embedded player.
    ResolveLiveChannel {
        seq: u64,
        channel: LiveChannel,
        attempt: usize,
    },
    SaveLiveFavorites(HashSet<String>),
    // System / Services
    LoadStorageAndPlayers,
    RunDohBenchmark,
    BackupNow,
    RestoreNow,
    RunDiagnostics,
    ExportDiagnostics(Vec<String>),
    CheckUpdates {
        repo: String,
    },
    InstallUpdate(ReleaseInfo),
}

#[derive(Debug, Clone)]
pub enum EngineEvent {
    LocalLibraryLoaded {
        continue_watching: Vec<HomeCard>,
        favorites: Vec<HomeCard>,
        history: Vec<WatchHistoryItem>,
    },
    HomeLoaded {
        req: u64,
        provider: ProviderKind,
        title: String,
        cards: Vec<HomeCard>,
    },
    HomeFailed {
        req: u64,
        provider: ProviderKind,
        error: String,
    },
    SearchLoaded {
        req: u64,
        provider: ProviderKind,
        query: String,
        cards: Vec<HomeCard>,
    },
    SearchFailed {
        req: u64,
        error: String,
    },
    SuggestionsLoaded(String, Vec<String>),
    DetailsLoaded {
        req: u64,
        details: MediaDetails,
        is_favorite: bool,
    },
    DetailsFailed {
        req: u64,
        error: String,
    },
    StreamsPartial {
        req: u64,
        streams: Vec<Release>,
    },
    StreamsLoaded {
        req: u64,
        streams: Vec<Release>,
        subtitles: Vec<SubtitleOption>,
    },
    StreamsFailed {
        req: u64,
        error: String,
    },
    PlaybackResult(Result<String, String>),
    /// Reply to `ResolveLiveChannel`: URL ready for the embedded player.
    LiveStreamResolved {
        seq: u64,
        url: String,
        #[allow(dead_code)]
        title: String,
    },
    LiveStreamFailed {
        seq: u64,
        error: String,
    },
    DownloadProgress(String),
    DownloadFinished(Result<PathBuf, String>),
    FavoriteToggled {
        is_favorite: bool,
    },
    Restored,
    AddonsLoaded(Vec<InstalledAddon>),
    AddonWebServerStarted {
        url: String,
        token_preview: String,
    },
    AddonWebServerStopped,
    LiveTvInitialized {
        req: u64,
        countries: Vec<CountryItem>,
        favorites: HashSet<String>,
        detected_country: Option<CountryItem>,
    },
    LiveChannelsLoaded {
        req: u64,
        country_code: String,
        channels: Vec<LiveChannel>,
    },
    LiveChannelsFailed {
        req: u64,
        error: String,
    },
    StorageAndPlayersLoaded {
        players: Vec<(String, String)>,
        storage: Vec<StorageChoice>,
    },
    DohBenchmarkDone(Vec<(String, Option<u128>)>),
    DiagnosticsDone(Vec<String>),
    UpdateAvailable(ReleaseInfo),
    UpdateStatus(String),
    Toast(String),
}

pub struct EngineBridge {
    cmd_tx: UnboundedSender<EngineCommand>,
    evt_rx: Receiver<EngineEvent>,
}

impl EngineBridge {
    pub fn start(ctx: egui::Context) -> Self {
        let (cmd_tx, cmd_rx) = unbounded_channel::<EngineCommand>();
        let (evt_tx, evt_rx) = mpsc::channel::<EngineEvent>();

        std::thread::Builder::new()
            .name("moviebox-engine".to_string())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(4)
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(err) => {
                        let _ = evt_tx.send(EngineEvent::Toast(format!(
                            "Failed to start async engine: {err}"
                        )));
                        ctx.request_repaint();
                        return;
                    }
                };
                rt.block_on(run_engine_loop(cmd_rx, evt_tx, ctx));
            })
            .ok();

        Self { cmd_tx, evt_rx }
    }

    pub fn send(&self, cmd: EngineCommand) {
        let _ = self.cmd_tx.send(cmd);
    }

    pub fn drain_events(&self) -> Vec<EngineEvent> {
        let mut out = Vec::new();
        while let Ok(evt) = self.evt_rx.try_recv() {
            out.push(evt);
        }
        out
    }
}

fn emit(tx: &Sender<EngineEvent>, ctx: &egui::Context, evt: EngineEvent) {
    let _ = tx.send(evt);
    ctx.request_repaint();
}

async fn emit_library(tx: &Sender<EngineEvent>, ctx: &egui::Context) {
    let (continue_watching, favorites) = catalog::load_local_library().await;
    let history = tokio::task::spawn_blocking(|| {
        let h = HistoryManager::new();
        h.recent.into_iter().rev().take(60).collect::<Vec<_>>()
    })
    .await
    .unwrap_or_default();
    emit(
        tx,
        ctx,
        EngineEvent::LocalLibraryLoaded {
            continue_watching,
            favorites,
            history,
        },
    );
}

/// Cancel flags of all active downloads.
static DOWNLOAD_CANCEL: std::sync::Mutex<Vec<Arc<AtomicBool>>> = std::sync::Mutex::new(Vec::new());
/// Monotonic sequence counter for Live TV retry tasks (also incremented on VOD PlayRelease).
static LIVE_PLAY_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Refreshes tokens/keys for `channel`, registers it with the loopback proxy when needed and
/// returns the URL a player should open plus the prepared channel. Shared by the external
/// player launcher and the embedded player.
async fn resolve_live_stream(
    channel: &LiveChannel,
    attempt: usize,
    proxy_slot: &Arc<tokio::sync::Mutex<Option<LiveTvProxy>>>,
) -> Result<(String, LiveChannel), String> {
    let mut ch = channel.clone();
    let ext_hint = crate::livetv::proxy::prepare_channel_for_playback(&mut ch, attempt).await;
    // Route all HTTP(S) channels through the local proxy by default (v4.0.6), but if a plain
    // channel (not requiring proxy/DRM/headers/DoH) failed twice, allow direct playback on
    // attempt 3 as a last-resort fallback.
    let use_proxy = ch.needs_proxy()
        || (attempt < 3
            && (ch.stream_url.starts_with("http://") || ch.stream_url.starts_with("https://")));
    let url = if use_proxy {
        let mut guard = proxy_slot.lock().await;
        if guard.is_none() {
            *guard = Some(LiveTvProxy::start().await?);
        }
        match guard.as_ref() {
            Some(p) => p.register_channel_async_with_hint(&ch, ext_hint).await,
            None => ch.stream_url.clone(),
        }
    } else {
        ch.stream_url.clone()
    };
    Ok((url, ch))
}
/// Prevents overlapping 15-second SyncProgress background tasks from piling up on slow disks.
static SYNC_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

struct AtomicBoolResetGuard(&'static AtomicBool);
impl Drop for AtomicBoolResetGuard {
    fn drop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

async fn run_engine_loop(
    mut cmd_rx: UnboundedReceiver<EngineCommand>,
    evt_tx: Sender<EngineEvent>,
    ctx: egui::Context,
) {
    let service = Arc::new(MovieBoxService::new());
    let livetv_proxy: Arc<tokio::sync::Mutex<Option<LiveTvProxy>>> =
        Arc::new(tokio::sync::Mutex::new(None));
    let addon_server: Arc<tokio::sync::Mutex<Option<AddonWebServerHandle>>> =
        Arc::new(tokio::sync::Mutex::new(None));
    let playback_sidecar: Arc<tokio::sync::Mutex<Vec<std::process::Child>>> =
        Arc::new(tokio::sync::Mutex::new(Vec::new()));

    while let Some(cmd) = cmd_rx.recv().await {
        let service = Arc::clone(&service);
        let tx = evt_tx.clone();
        let ctx = ctx.clone();
        let proxy_slot = Arc::clone(&livetv_proxy);
        let server_slot = Arc::clone(&addon_server);
        let sidecar_slot = Arc::clone(&playback_sidecar);

        // Read-modify-write settings commands run one at a time, in order.
        if matches!(
            cmd,
            EngineCommand::SaveConfig(_)
                | EngineCommand::ToggleAddon { .. }
                | EngineCommand::RemoveAddon { .. }
                | EngineCommand::ToggleFavorite { .. }
                | EngineCommand::SaveLiveFavorites(_)
        ) {
            handle_command(cmd, service, tx, ctx, proxy_slot, server_slot, sidecar_slot).await;
            continue;
        }

        tokio::spawn(async move {
            handle_command(cmd, service, tx, ctx, proxy_slot, server_slot, sidecar_slot).await;
        });
    }
}

async fn handle_command(
    cmd: EngineCommand,
    service: Arc<MovieBoxService>,
    tx: Sender<EngineEvent>,
    ctx: egui::Context,
    proxy_slot: Arc<tokio::sync::Mutex<Option<LiveTvProxy>>>,
    server_slot: Arc<tokio::sync::Mutex<Option<AddonWebServerHandle>>>,
    sidecar_slot: Arc<tokio::sync::Mutex<Vec<std::process::Child>>>,
) {
    match cmd {
        EngineCommand::LoadInitial { req, provider } => {
            // Reconcile any mpv playback progress from previous sessions.
            let _ = tokio::task::spawn_blocking(|| {
                let mut h = HistoryManager::new();
                h.reconcile_pending_playback_states();
            })
            .await;

            emit_library(&tx, &ctx).await;

            let home_evt = catalog::fetch_home(&service, req, provider).await;
            emit(&tx, &ctx, home_evt);
        }

        EngineCommand::CancelDownload => {
            if let Ok(mut flags) = DOWNLOAD_CANCEL.lock() {
                for flag in flags.iter() {
                    flag.store(true, std::sync::atomic::Ordering::SeqCst);
                }
                flags.clear();
            }
        }

        EngineCommand::SyncProgress => {
            if SYNC_IN_FLIGHT
                .compare_exchange(
                    false,
                    true,
                    std::sync::atomic::Ordering::SeqCst,
                    std::sync::atomic::Ordering::SeqCst,
                )
                .is_err()
            {
                return;
            }
            let _guard = AtomicBoolResetGuard(&SYNC_IN_FLIGHT);
            let _ = tokio::task::spawn_blocking(|| {
                HistoryManager::new().reconcile_pending_playback_states();
            })
            .await;
            emit_library(&tx, &ctx).await;
        }

        EngineCommand::LoadHome { req, provider } => {
            let home_evt = catalog::fetch_home(&service, req, provider).await;
            emit(&tx, &ctx, home_evt);
        }

        EngineCommand::Search {
            req,
            provider,
            query,
        } => match service.search_typed(provider, &query, 1).await {
            Ok(items) => {
                let cards: Vec<HomeCard> = items
                    .into_iter()
                    .map(|item| HomeCard {
                        id: item.id.value,
                        provider: item.id.provider,
                        title: item.title,
                        year: item.year.unwrap_or_default(),
                        duration: None,
                        rating: None,
                        media_type: item.media_type,
                        poster_url: item
                            .poster_url
                            .as_deref()
                            .map(|u| moviebox_tui::service::upgrade_poster_url(u).into_owned()),
                        season: 0,
                        episode: if item.media_type == moviebox_tui::providers::models::MediaType::Series {
                            1
                        } else {
                            0
                        },
                        progress: None,
                    })
                    .collect();
                emit(
                    &tx,
                    &ctx,
                    EngineEvent::SearchLoaded {
                        req,
                        provider,
                        query,
                        cards,
                    },
                );
            }
            Err(e) => {
                emit(
                    &tx,
                    &ctx,
                    EngineEvent::SearchFailed {
                        req,
                        error: e.user_message(provider),
                    },
                );
            }
        },

        EngineCommand::Suggest { query } => {
            if let Ok(suggestions) = service.suggest(&query).await {
                emit(&tx, &ctx, EngineEvent::SuggestionsLoaded(query, suggestions));
            }
        }

        EngineCommand::FetchDetails {
            req,
            provider,
            subject_id,
            season,
            episode,
            fallback_details,
        } => {
            let details_res = match playback::fetch_details(&service, provider, &subject_id).await {
                Ok(details) => Ok(details),
                // For Addons, metadata lookups frequently fail on custom/non-Cinemeta catalogs even when
                // stream addons can still resolve the ID directly — proceed with card placeholder details.
                Err(_) if provider == ProviderKind::Addons => Ok(fallback_details),
                Err(error) => Err(error),
            };
            match details_res {
                Ok(details) => {
                    let d_clone = details.clone();
                    let is_fav = tokio::task::spawn_blocking(move || {
                        let favs = FavoritesManager::new();
                        let item =
                            FavoriteItem::from_details(d_clone.id.provider.cache_key(), &d_clone);
                        favs.is_favorite(&item.identity())
                    })
                    .await
                    .unwrap_or(false);

                    let (eff_season, eff_ep) = if details.is_series() {
                        let chosen = details
                            .seasons
                            .iter()
                            .find(|s| s.number == season)
                            .or_else(|| details.seasons.first());
                        match chosen {
                            Some(s) => (
                                s.number,
                                s.episodes
                                    .iter()
                                    .find(|e| e.number == episode)
                                    .or_else(|| s.episodes.first())
                                    .map(|e| e.number)
                                    .unwrap_or(1),
                            ),
                            None => (season.max(1), episode.max(1)),
                        }
                    } else {
                        (0, 0)
                    };
                    let sid = details.id.value.clone();
                    let d_for_streams = details.clone();

                    emit(
                        &tx,
                        &ctx,
                        EngineEvent::DetailsLoaded {
                            req,
                            details,
                            is_favorite: is_fav,
                        },
                    );

                    let tx_p = tx.clone();
                    let ctx_p = ctx.clone();
                    match playback::fetch_streams(
                        &service,
                        &d_for_streams,
                        &sid,
                        eff_season,
                        eff_ep,
                        move |partial| {
                            emit(
                                &tx_p,
                                &ctx_p,
                                EngineEvent::StreamsPartial {
                                    req,
                                    streams: partial,
                                },
                            );
                        },
                    )
                    .await
                    {
                        Ok((streams, subtitles)) => {
                            emit(
                                &tx,
                                &ctx,
                                EngineEvent::StreamsLoaded {
                                    req,
                                    streams,
                                    subtitles,
                                },
                            );
                        }
                        Err(error) => {
                            emit(&tx, &ctx, EngineEvent::StreamsFailed { req, error });
                        }
                    }
                }
                Err(error) => emit(&tx, &ctx, EngineEvent::DetailsFailed { req, error }),
            }
        }

        EngineCommand::FetchStreams {
            req,
            details,
            subject_id,
            season,
            episode,
        } => {
            let tx_p = tx.clone();
            let ctx_p = ctx.clone();
            match playback::fetch_streams(
                &service,
                &details,
                &subject_id,
                season,
                episode,
                move |partial| {
                    emit(
                        &tx_p,
                        &ctx_p,
                        EngineEvent::StreamsPartial {
                            req,
                            streams: partial,
                        },
                    );
                },
            )
            .await
            {
                Ok((streams, subtitles)) => {
                    emit(
                        &tx,
                        &ctx,
                        EngineEvent::StreamsLoaded {
                            req,
                            streams,
                            subtitles,
                        },
                    );
                }
                Err(error) => emit(&tx, &ctx, EngineEvent::StreamsFailed { req, error }),
            }
        }

        EngineCommand::PlayRelease {
            details,
            release,
            subtitles,
            season,
            episode,
            prefs,
        } => {
            // Cancel any pending Live TV retry loop when starting VOD playback.
            LIVE_PLAY_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);

            let resolved = playback::resolve_release(
                &service,
                &release,
                ResolutionIntent::Playback,
                &subtitles,
            )
            .await;

            match resolved {
                Ok(source) => {
                    let prov_key = details.id.provider.cache_key().to_string();
                    let sid = details.id.value.clone();
                    let d_lookup = details.clone();

                    // Look up resume position first; only record watch history after player spawn succeeds.
                    let resume_seconds = tokio::task::spawn_blocking(move || {
                        let hist = HistoryManager::new();
                        hist.get_item(&prov_key, &sid, season, episode, Some(&d_lookup.title))
                            .filter(|item| item.is_in_progress() && item.progress_seconds > 10)
                            .map(|item| item.progress_seconds)
                    })
                    .await
                    .ok()
                    .flatten();

                    let is_dash = moviebox_tui::player::is_dash_url(&source.url);
                    let pref_player = prefs.player_id().trim().to_ascii_lowercase();
                    let player_drops_headers = matches!(
                        pref_player.as_str(),
                        "vlc" | "celluloid" | "smplayer" | "custom"
                    );
                    let needs_sidecar = is_dash
                        || (!source.headers.is_empty()
                            && (source.provider == ProviderKind::MovieBox || player_drops_headers));

                    let (effective_url, effective_headers) = if needs_sidecar {
                        let url_c = source.url.clone();
                        let hdr_c = source.headers.clone();
                        let max_h = source.max_height;
                        match tokio::task::spawn_blocking(move || {
                            moviebox_tui::proxy::spawn_sidecar(&url_c, &hdr_c, None, max_h)
                        })
                        .await
                        {
                            Ok(Ok((local_url, child))) => {
                                let mut guard = sidecar_slot.lock().await;
                                // Reap already-exited sidecars without killing any active player's sidecar.
                                guard.retain_mut(|c| matches!(c.try_wait(), Ok(None)));
                                guard.push(child);
                                (local_url, Vec::new())
                            }
                            _ => {
                                emit(
                                    &tx,
                                    &ctx,
                                    EngineEvent::Toast(
                                        "Local stream proxy failed to start; trying direct playback."
                                            .into(),
                                    ),
                                );
                                (source.url.clone(), source.headers.clone())
                            }
                        }
                    } else {
                        (source.url.clone(), source.headers.clone())
                    };

                    let vod_title = details.title.clone();
                    let d_record = details.clone();
                    let launch_res = tokio::task::spawn_blocking(move || {
                        let prov = details.id.provider.cache_key();
                        let req = player::PlaybackLaunch {
                            url: &effective_url,
                            subtitle_path: source.subtitle.as_deref(),
                            headers: &effective_headers,
                            resume_seconds,
                            tracker: Some((prov, &details.id.value, season, episode)),
                            max_height: source.max_height,
                            title: &details.title,
                            is_live: false,
                        };
                        player::launch_media_spawn(&prefs, &req)
                    })
                    .await
                    .unwrap_or_else(|e| Err(format!("Player spawn error: {e}")));

                    match launch_res {
                        Ok(spawned) => {
                            let _ = tokio::task::spawn_blocking(move || {
                                let mut hist = HistoryManager::new();
                                let prov_key = d_record.id.provider.cache_key().to_string();
                                let item = WatchHistoryItem::from_details(
                                    &prov_key,
                                    &d_record,
                                    season,
                                    episode,
                                );
                                hist.record_start(&item, resume_seconds.unwrap_or(0));
                            })
                            .await;

                            let msg = spawned.message.clone();
                            let tx_watch = tx.clone();
                            let ctx_watch = ctx.clone();
                            spawned.watch_quick_exit(
                                std::time::Duration::from_secs(8),
                                move |reason| {
                                    if let Some(reason) = reason {
                                        emit(
                                            &tx_watch,
                                            &ctx_watch,
                                            EngineEvent::PlaybackResult(Err(format!(
                                                "Player failed ({vod_title}): {reason}"
                                            ))),
                                        );
                                    }
                                },
                            );
                            emit(&tx, &ctx, EngineEvent::PlaybackResult(Ok(msg)));
                            // Refresh local Continue Watching row.
                            emit_library(&tx, &ctx).await;
                        }
                        Err(err) => {
                            emit(&tx, &ctx, EngineEvent::PlaybackResult(Err(err)));
                        }
                    }
                }
                Err(err) => emit(&tx, &ctx, EngineEvent::PlaybackResult(Err(err))),
            }
        }

        EngineCommand::DownloadRelease {
            details,
            release,
            season,
            episode,
            custom_dir,
        } => {
            let custom_path = if custom_dir.trim().is_empty() {
                None
            } else {
                Some(PathBuf::from(custom_dir.trim()))
            };
            let cancel = Arc::new(AtomicBool::new(false));
            if let Ok(mut flags) = DOWNLOAD_CANCEL.lock() {
                flags.push(Arc::clone(&cancel));
            }
            let tx_prog = tx.clone();
            let ctx_prog = ctx.clone();
            let mut last_pct: i32 = -1;

            let res = playback::download_media(
                &service,
                &details,
                &release,
                season,
                episode,
                custom_path.as_deref(),
                Arc::clone(&cancel),
                move |p| {
                    let pct = p
                        .total
                        .filter(|&t| t > 0)
                        .map(|t| ((p.downloaded as f64 / t as f64) * 100.0) as i32)
                        .unwrap_or(-1);
                    if pct != last_pct || pct < 0 {
                        last_pct = pct;
                        let speed = crate::platform::format_bytes(p.bytes_per_second as u64);
                        let msg = if let Some(total) = p.total {
                            format!(
                                "Downloading: {} / {} ({pct}%, {speed}/s)",
                                crate::platform::format_bytes(p.downloaded),
                                crate::platform::format_bytes(total)
                            )
                        } else {
                            format!(
                                "Downloading: {} ({speed}/s)",
                                crate::platform::format_bytes(p.downloaded)
                            )
                        };
                        emit(&tx_prog, &ctx_prog, EngineEvent::DownloadProgress(msg));
                    }
                },
            )
            .await;

            if let Ok(mut flags) = DOWNLOAD_CANCEL.lock() {
                flags.retain(|f| !Arc::ptr_eq(f, &cancel));
            }
            emit(&tx, &ctx, EngineEvent::DownloadFinished(res));
        }

        EngineCommand::ToggleFavorite { details } => {
            let is_fav = tokio::task::spawn_blocking(move || {
                let mut favs = FavoritesManager::new();
                let item = FavoriteItem::from_details(details.id.provider.cache_key(), &details);
                favs.toggle(item)
            })
            .await
            .unwrap_or(false);

            emit(
                &tx,
                &ctx,
                EngineEvent::FavoriteToggled {
                    is_favorite: is_fav,
                },
            );

            emit_library(&tx, &ctx).await;
        }

        EngineCommand::RemoveHistory(provider, id) => {
            let _ = tokio::task::spawn_blocking(move || {
                use moviebox_tui::providers::models::ProviderKind;
                let mut h = HistoryManager::new();
                // Every episode of the title, so an older one does not reappear.
                let matches: Vec<(String, usize, usize)> = h
                    .recent
                    .iter()
                    .filter(|i| {
                        i.subject_id == id
                            && ProviderKind::parse(&i.provider).unwrap_or(ProviderKind::MovieBox)
                                == provider
                    })
                    .map(|i| (i.provider.clone(), i.season, i.episode))
                    .collect();
                for (p, season, episode) in matches {
                    h.remove(&p, &id, season, episode);
                }
            })
            .await;
            emit_library(&tx, &ctx).await;
            emit(
                &tx,
                &ctx,
                EngineEvent::Toast("Removed from history.".into()),
            );
        }

        EngineCommand::ClearHistory => {
            let _ = tokio::task::spawn_blocking(|| {
                let mut h = HistoryManager::new();
                h.clear();
            })
            .await;
            emit_library(&tx, &ctx).await;
            emit(
                &tx,
                &ctx,
                EngineEvent::Toast("Watch history cleared.".into()),
            );
        }

        EngineCommand::SaveConfig(cfg) => {
            let _ = tokio::task::spawn_blocking(move || {
                let _ = moviebox_tui::config::save(&cfg);
            })
            .await;
        }

        EngineCommand::LoadAddons => {
            let addons = tokio::task::spawn_blocking(|| {
                let _guard = crate::services::addons_web::ADDONS_FILE_LOCK
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                moviebox_tui::config::load_addons()
            })
            .await
            .unwrap_or_default();
            emit(&tx, &ctx, EngineEvent::AddonsLoaded(addons));
        }

        EngineCommand::InstallAddon { manifest_url } => {
            match crate::services::addons_web::install_addon_url(&manifest_url).await {
                Ok(name) => {
                    let addons = tokio::task::spawn_blocking(moviebox_tui::config::load_addons)
                        .await
                        .unwrap_or_default();
                    emit(&tx, &ctx, EngineEvent::AddonsLoaded(addons));
                    emit(
                        &tx,
                        &ctx,
                        EngineEvent::Toast(format!("Installed addon: {name}")),
                    );
                }
                Err(err) => {
                    emit(
                        &tx,
                        &ctx,
                        EngineEvent::Toast(format!("Addon install failed: {err}")),
                    );
                }
            }
        }

        EngineCommand::ToggleAddon { id } => {
            let addons = tokio::task::spawn_blocking(move || {
                let _guard = crate::services::addons_web::ADDONS_FILE_LOCK
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                let mut list = moviebox_tui::config::load_addons();
                for a in &mut list {
                    if a.manifest_url == id {
                        a.enabled = !a.enabled;
                    }
                }
                let _ = moviebox_tui::config::save_addons(&list);
                list
            })
            .await
            .unwrap_or_default();
            emit(&tx, &ctx, EngineEvent::AddonsLoaded(addons));
        }

        EngineCommand::RemoveAddon { id } => {
            let addons = tokio::task::spawn_blocking(move || {
                let _guard = crate::services::addons_web::ADDONS_FILE_LOCK
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                let mut list = moviebox_tui::config::load_addons();
                list.retain(|a| a.manifest_url != id);
                let _ = moviebox_tui::config::save_addons(&list);
                list
            })
            .await
            .unwrap_or_default();
            emit(&tx, &ctx, EngineEvent::AddonsLoaded(addons));
            emit(&tx, &ctx, EngineEvent::Toast("Addon removed.".into()));
        }

        EngineCommand::StartAddonWebServer => {
            let (done_tx, mut done_rx) = unbounded_channel::<String>();
            match crate::services::addons_web::start_addon_web_server(done_tx).await {
                Ok(handle) => {
                    let url = handle.url.clone();
                    let token_preview = handle.token_preview.clone();
                    {
                        let mut guard = server_slot.lock().await;
                        if let Some(prev) = guard.take() {
                            prev.stop();
                        }
                        *guard = Some(handle);
                    }
                    emit(
                        &tx,
                        &ctx,
                        EngineEvent::AddonWebServerStarted { url, token_preview },
                    );
                    let tx_done = tx.clone();
                    let ctx_done = ctx.clone();
                    let slot_done = Arc::clone(&server_slot);
                    tokio::spawn(async move {
                        match done_rx.recv().await {
                            Some(name) => {
                                let addons = tokio::task::spawn_blocking(|| {
                                    let _guard = crate::services::addons_web::ADDONS_FILE_LOCK
                                        .lock()
                                        .unwrap_or_else(|e| e.into_inner());
                                    moviebox_tui::config::load_addons()
                                })
                                .await
                                .unwrap_or_default();
                                let _ = slot_done.lock().await.take();
                                emit(&tx_done, &ctx_done, EngineEvent::AddonsLoaded(addons));
                                emit(&tx_done, &ctx_done, EngineEvent::AddonWebServerStopped);
                                emit(
                                    &tx_done,
                                    &ctx_done,
                                    EngineEvent::Toast(format!("Installed from phone: {name}")),
                                );
                            }
                            None => {
                                let _ = slot_done.lock().await.take();
                                emit(&tx_done, &ctx_done, EngineEvent::AddonWebServerStopped);
                            }
                        }
                    });
                }
                Err(err) => emit(&tx, &ctx, EngineEvent::Toast(err)),
            }
        }

        EngineCommand::StopAddonWebServer => {
            let mut guard = server_slot.lock().await;
            if let Some(prev) = guard.take() {
                prev.stop();
            }
            emit(&tx, &ctx, EngineEvent::AddonWebServerStopped);
        }

        EngineCommand::InitLiveTv {
            req,
            saved_code,
            manually_set,
        } => {
            let (favorites, countries, detected_country) = tokio::join!(
                async {
                    tokio::task::spawn_blocking(crate::livetv::models::load_favorites)
                        .await
                        .unwrap_or_default()
                },
                crate::livetv::parsers::fetch_countries(),
                async {
                    if !manually_set {
                        crate::livetv::geo::detect_country_iso()
                            .await
                            .map(|iso| crate::livetv::geo::livetv_region_for_iso(&iso))
                    } else {
                        None
                    }
                },
            );
            let active_code = detected_country
                .as_ref()
                .map(|c| c.code.clone())
                .unwrap_or(saved_code);

            emit(
                &tx,
                &ctx,
                EngineEvent::LiveTvInitialized {
                    req,
                    countries,
                    favorites,
                    detected_country,
                },
            );

            match crate::livetv::parsers::fetch_channels_for_country(&active_code).await {
                Ok(channels) => {
                    emit(
                        &tx,
                        &ctx,
                        EngineEvent::LiveChannelsLoaded {
                            req,
                            country_code: active_code,
                            channels,
                        },
                    );
                }
                Err(error) => emit(&tx, &ctx, EngineEvent::LiveChannelsFailed { req, error }),
            }
        }

        EngineCommand::FetchLiveChannels { req, country_code } => {
            match crate::livetv::parsers::fetch_channels_for_country(&country_code).await {
                Ok(channels) => {
                    emit(
                        &tx,
                        &ctx,
                        EngineEvent::LiveChannelsLoaded {
                            req,
                            country_code,
                            channels,
                        },
                    );
                }
                Err(error) => emit(&tx, &ctx, EngineEvent::LiveChannelsFailed { req, error }),
            }
        }

        EngineCommand::PlayLiveChannel { channel, prefs } => {
            let seq = LIVE_PLAY_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            let tx_live = tx.clone();
            let ctx_live = ctx.clone();
            let proxy_live = Arc::clone(&proxy_slot);

            tokio::spawn(async move {
                // `attempt` is the retry budget for the current failure streak (1..=3). A stream
                // that played for a while before dying resets it, so mid-stream drops (expired
                // tokens, upstream resets) get fresh re-resolve attempts. `total` is a hard cap.
                let mut attempt = 0usize;
                let mut total = 0usize;
                loop {
                    attempt += 1;
                    total += 1;
                    if total > 12 {
                        return;
                    }
                    if LIVE_PLAY_SEQ.load(std::sync::atomic::Ordering::SeqCst) != seq {
                        return;
                    }
                    let (proxy_url, ch) =
                        match resolve_live_stream(&channel, attempt, &proxy_live).await {
                            Ok(v) => v,
                            Err(e) => {
                                emit(&tx_live, &ctx_live, EngineEvent::PlaybackResult(Err(e)));
                                return;
                            }
                        };

                    let title = ch.name.clone();
                    let prefs_attempt = prefs.clone();
                    let launch_res = tokio::task::spawn_blocking(move || {
                        let req = player::PlaybackLaunch {
                            url: &proxy_url,
                            subtitle_path: None,
                            headers: &[],
                            resume_seconds: None,
                            tracker: None,
                            max_height: None,
                            title: &title,
                            is_live: true,
                        };
                        player::launch_media_spawn(&prefs_attempt, &req)
                    })
                    .await
                    .unwrap_or_else(|e| Err(format!("Live TV player error: {e}")));

                    match launch_res {
                        Ok(spawned) => {
                            let msg = if attempt > 1 {
                                format!("{} (Attempt {attempt}/3)", spawned.message)
                            } else {
                                spawned.message.clone()
                            };
                            emit(&tx_live, &ctx_live, EngineEvent::PlaybackResult(Ok(msg)));

                            let (fail_tx, fail_rx) =
                                tokio::sync::oneshot::channel::<player::PlayerExit>();
                            spawned.watch_exit(move |exit| {
                                let _ = fail_tx.send(exit);
                            });

                            match fail_rx.await {
                                Ok(exit) if exit.failure.is_some() => {
                                    let reason = exit.failure.unwrap_or_default();
                                    if exit.elapsed >= std::time::Duration::from_secs(30) {
                                        // It was playing fine; this is a fresh mid-stream failure.
                                        attempt = 0;
                                    }
                                    if LIVE_PLAY_SEQ.load(std::sync::atomic::Ordering::SeqCst)
                                        != seq
                                    {
                                        return;
                                    }
                                    if attempt < 3 {
                                        let short: String = reason.chars().take(60).collect();
                                        emit(
                                            &tx_live,
                                            &ctx_live,
                                            EngineEvent::PlaybackResult(Ok(format!(
                                                "{} dropped ({short}); re-resolving ({}/3)…",
                                                ch.name,
                                                attempt + 1
                                            ))),
                                        );
                                        tokio::time::sleep(std::time::Duration::from_millis(3500))
                                            .await;
                                        continue;
                                    }
                                    emit(
                                        &tx_live,
                                        &ctx_live,
                                        EngineEvent::PlaybackResult(Err(format!(
                                            "Player failed ({}): {reason}",
                                            ch.name
                                        ))),
                                    );
                                    return;
                                }
                                _ => return,
                            }
                        }
                        Err(err) => {
                            emit(&tx_live, &ctx_live, EngineEvent::PlaybackResult(Err(err)));
                            return;
                        }
                    }
                }
            });
        }

        EngineCommand::ResolveLiveChannel {
            seq,
            channel,
            attempt,
        } => {
            let tx_live = tx.clone();
            let ctx_live = ctx.clone();
            let proxy_live = Arc::clone(&proxy_slot);
            tokio::spawn(async move {
                match resolve_live_stream(&channel, attempt, &proxy_live).await {
                    Ok((url, ch)) => emit(
                        &tx_live,
                        &ctx_live,
                        EngineEvent::LiveStreamResolved {
                            seq,
                            url,
                            title: ch.name,
                        },
                    ),
                    Err(error) => emit(
                        &tx_live,
                        &ctx_live,
                        EngineEvent::LiveStreamFailed { seq, error },
                    ),
                }
            });
        }

        EngineCommand::SaveLiveFavorites(favs) => {
            let _ = tokio::task::spawn_blocking(move || {
                crate::livetv::models::save_favorites(&favs);
            })
            .await;
        }

        EngineCommand::LoadStorageAndPlayers => {
            let (players, storage) = tokio::task::spawn_blocking(|| {
                let players = player::detected_player_choices();
                let storage = crate::platform::discover_download_locations(None);
                (players, storage)
            })
            .await
            .unwrap_or_default();
            emit(
                &tx,
                &ctx,
                EngineEvent::StorageAndPlayersLoaded { players, storage },
            );
        }

        EngineCommand::RunDohBenchmark => {
            let results = crate::livetv::doh::benchmark_providers().await;
            emit(&tx, &ctx, EngineEvent::DohBenchmarkDone(results));
        }

        EngineCommand::BackupNow => {
            let res = tokio::task::spawn_blocking(crate::services::backup::backup_now)
                .await
                .unwrap_or_else(|e| Err(format!("Backup task error: {e}")));
            match res {
                Ok((n, dir)) => emit(
                    &tx,
                    &ctx,
                    EngineEvent::Toast(format!("Backed up {n} files to {}", dir.display())),
                ),
                Err(e) => emit(&tx, &ctx, EngineEvent::Toast(e)),
            }
        }

        EngineCommand::RestoreNow => {
            let res = tokio::task::spawn_blocking(|| crate::services::backup::restore_now(true))
                .await
                .unwrap_or_else(|e| Err(format!("Restore task error: {e}")));
            match res {
                Ok((n, dir)) => {
                    emit(
                        &tx,
                        &ctx,
                        EngineEvent::Toast(format!("Restored {n} files from {}", dir.display())),
                    );
                    emit(&tx, &ctx, EngineEvent::Restored);
                    emit_library(&tx, &ctx).await;
                }
                Err(e) => emit(&tx, &ctx, EngineEvent::Toast(e)),
            }
        }

        EngineCommand::RunDiagnostics => {
            let lines = crate::services::diagnostics::run_self_test(&service).await;
            emit(&tx, &ctx, EngineEvent::DiagnosticsDone(lines));
        }

        EngineCommand::ExportDiagnostics(lines) => {
            let res = tokio::task::spawn_blocking(move || {
                crate::services::diagnostics::export_diagnostics(&lines)
            })
            .await
            .unwrap_or_else(|e| Err(format!("Export error: {e}")));
            match res {
                Ok(path) => emit(
                    &tx,
                    &ctx,
                    EngineEvent::Toast(format!("Diagnostics saved to {}", path.display())),
                ),
                Err(e) => emit(&tx, &ctx, EngineEvent::Toast(e)),
            }
        }

        EngineCommand::CheckUpdates { repo } => {
            let r = if repo.trim().is_empty() {
                None
            } else {
                Some(repo.as_str())
            };
            match crate::services::updater::check_latest_release(r).await {
                Ok(Some(info)) => emit(&tx, &ctx, EngineEvent::UpdateAvailable(info)),
                Ok(None) => emit(
                    &tx,
                    &ctx,
                    EngineEvent::UpdateStatus(format!(
                        "You are up to date (v{}).",
                        crate::services::updater::CURRENT_VERSION
                    )),
                ),
                Err(e) => emit(&tx, &ctx, EngineEvent::UpdateStatus(e)),
            }
        }

        EngineCommand::InstallUpdate(release) => {
            emit(
                &tx,
                &ctx,
                EngineEvent::UpdateStatus("Downloading & verifying SHA-256 checksum...".into()),
            );
            match crate::services::updater::download_and_verify(&release).await {
                Ok(path) => {
                    let msg = format!(
                        "Verified update saved to {}. Opening installer...",
                        path.display()
                    );
                    let p_open = path.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        let _ = crate::platform::open_path(&p_open.to_string_lossy());
                    })
                    .await;
                    emit(&tx, &ctx, EngineEvent::UpdateStatus(msg));
                }
                Err(err) => emit(&tx, &ctx, EngineEvent::UpdateStatus(err)),
            }
        }
    }
}
