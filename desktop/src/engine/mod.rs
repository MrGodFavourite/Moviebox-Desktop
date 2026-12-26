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
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver, Sender};

use moviebox_tui::config::Config;
use moviebox_tui::favorites::{FavoriteItem, FavoritesManager};
use moviebox_tui::history::{HistoryManager, WatchHistoryItem};
use moviebox_tui::providers::addons::AddonClient;
use moviebox_tui::providers::addons::models::InstalledAddon;
use moviebox_tui::providers::models::{
    MediaDetails, ProviderKind, Release, ResolutionIntent, SubtitleOption,
};
use moviebox_tui::service::MovieBoxService;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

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
        provider: ProviderKind,
    },
    LoadHome {
        provider: ProviderKind,
    },
    Search {
        provider: ProviderKind,
        query: String,
    },
    Suggest {
        query: String,
    },
    FetchDetails {
        provider: ProviderKind,
        subject_id: String,
        season: usize,
        episode: usize,
    },
    FetchStreams {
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
    SaveConfig(Config),
    SavePrefs(DesktopPrefs),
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
        saved_code: String,
        manually_set: bool,
    },
    FetchLiveChannels {
        country_code: String,
    },
    PlayLiveChannel {
        channel: LiveChannel,
        prefs: DesktopPrefs,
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
        provider: ProviderKind,
        cards: Vec<HomeCard>,
    },
    HomeFailed {
        provider: ProviderKind,
        error: String,
    },
    SearchLoaded {
        provider: ProviderKind,
        query: String,
        cards: Vec<HomeCard>,
    },
    SearchFailed {
        error: String,
    },
    SuggestionsLoaded(Vec<String>),
    DetailsLoaded {
        details: MediaDetails,
        is_favorite: bool,
    },
    DetailsFailed {
        error: String,
    },
    StreamsLoaded {
        streams: Vec<Release>,
        subtitles: Vec<SubtitleOption>,
    },
    StreamsFailed {
        error: String,
    },
    PlaybackResult(Result<String, String>),
    DownloadProgress(String),
    DownloadFinished(Result<PathBuf, String>),
    FavoriteToggled {
        is_favorite: bool,
    },
    AddonsLoaded(Vec<InstalledAddon>),
    AddonWebServerStarted {
        url: String,
        token_preview: String,
    },
    AddonWebServerStopped,
    LiveTvInitialized {
        countries: Vec<CountryItem>,
        favorites: HashSet<String>,
        detected_country: Option<CountryItem>,
    },
    LiveChannelsLoaded {
        country_code: String,
        channels: Vec<LiveChannel>,
    },
    LiveChannelsFailed {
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

    while let Some(cmd) = cmd_rx.recv().await {
        let service = Arc::clone(&service);
        let tx = evt_tx.clone();
        let ctx = ctx.clone();
        let proxy_slot = Arc::clone(&livetv_proxy);
        let server_slot = Arc::clone(&addon_server);

        tokio::spawn(async move {
            handle_command(cmd, service, tx, ctx, proxy_slot, server_slot).await;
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
) {
    match cmd {
        EngineCommand::LoadInitial { provider } => {
            // Reconcile any mpv playback progress from previous sessions.
            let _ = tokio::task::spawn_blocking(|| {
                let mut h = HistoryManager::new();
                h.reconcile_pending_playback_states();
            })
            .await;

            let (cw, favs) = catalog::load_local_library().await;
            let history = tokio::task::spawn_blocking(|| {
                let h = HistoryManager::new();
                h.recent.into_iter().rev().take(60).collect::<Vec<_>>()
            })
            .await
            .unwrap_or_default();

            emit(
                &tx,
                &ctx,
                EngineEvent::LocalLibraryLoaded {
                    continue_watching: cw,
                    favorites: favs,
                    history,
                },
            );

            let home_evt = catalog::fetch_home(&service, provider).await;
            emit(&tx, &ctx, home_evt);
        }

        EngineCommand::LoadHome { provider } => {
            let home_evt = catalog::fetch_home(&service, provider).await;
            emit(&tx, &ctx, home_evt);
        }

        EngineCommand::Search { provider, query } => {
            match service.search_typed(provider, &query, 1).await {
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
                            poster_url: item.poster_url.as_deref().map(|u| {
                                moviebox_tui::service::upgrade_poster_url(u).into_owned()
                            }),
                            season: 0,
                            episode: 1,
                            progress: None,
                        })
                        .collect();
                    emit(
                        &tx,
                        &ctx,
                        EngineEvent::SearchLoaded {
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
                            error: e.user_message(provider),
                        },
                    );
                }
            }
        }

        EngineCommand::Suggest { query } => {
            if let Ok(suggestions) = service.suggest(&query).await {
                emit(&tx, &ctx, EngineEvent::SuggestionsLoaded(suggestions));
            }
        }

        EngineCommand::FetchDetails {
            provider,
            subject_id,
            season,
            episode,
        } => match playback::fetch_details(&service, provider, &subject_id).await {
            Ok(details) => {
                let d_clone = details.clone();
                let is_fav = tokio::task::spawn_blocking(move || {
                    let favs = FavoritesManager::new();
                    let item = FavoriteItem::from_details(d_clone.id.provider.cache_key(), &d_clone);
                    favs.is_favorite(&item.identity())
                })
                .await
                .unwrap_or(false);

                let eff_season = if season > 0 {
                    season
                } else if details.is_series() {
                    details.seasons.first().map(|s| s.number).unwrap_or(1)
                } else {
                    0
                };
                let eff_ep = episode.max(1);
                let sid = details.id.value.clone();
                let d_for_streams = details.clone();

                emit(
                    &tx,
                    &ctx,
                    EngineEvent::DetailsLoaded {
                        details,
                        is_favorite: is_fav,
                    },
                );

                match playback::fetch_streams(&service, &d_for_streams, &sid, eff_season, eff_ep)
                    .await
                {
                    Ok((streams, subtitles)) => {
                        emit(&tx, &ctx, EngineEvent::StreamsLoaded { streams, subtitles });
                    }
                    Err(error) => {
                        emit(&tx, &ctx, EngineEvent::StreamsFailed { error });
                    }
                }
            }
            Err(error) => emit(&tx, &ctx, EngineEvent::DetailsFailed { error }),
        },

        EngineCommand::FetchStreams {
            details,
            subject_id,
            season,
            episode,
        } => match playback::fetch_streams(&service, &details, &subject_id, season, episode).await {
            Ok((streams, subtitles)) => {
                emit(&tx, &ctx, EngineEvent::StreamsLoaded { streams, subtitles });
            }
            Err(error) => emit(&tx, &ctx, EngineEvent::StreamsFailed { error }),
        },

        EngineCommand::PlayRelease {
            details,
            release,
            subtitles,
            season,
            episode,
            prefs,
        } => {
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
                    let d_hist = details.clone();

                    // Look up resume position and record playback start in history.json.
                    let resume_seconds = tokio::task::spawn_blocking(move || {
                        let mut hist = HistoryManager::new();
                        let resume = hist
                            .get_item(&prov_key, &sid, season, episode)
                            .filter(|item| item.is_in_progress() && item.progress_seconds > 10)
                            .map(|item| item.progress_seconds);
                        let item = WatchHistoryItem::from_details(&prov_key, &d_hist, season, episode);
                        hist.record_start(&item, resume.unwrap_or(0));
                        resume
                    })
                    .await
                    .ok()
                    .flatten();

                    let launch_res = tokio::task::spawn_blocking(move || {
                        let prov = details.id.provider.cache_key();
                        let req = player::PlaybackLaunch {
                            url: &source.url,
                            subtitle_path: source.subtitle.as_deref(),
                            headers: &source.headers,
                            resume_seconds,
                            tracker: Some((prov, &details.id.value, season, episode)),
                            max_height: source.max_height,
                            title: &details.title,
                        };
                        player::launch_media(&prefs, &req)
                    })
                    .await
                    .unwrap_or_else(|e| Err(format!("Player spawn error: {e}")));

                    emit(&tx, &ctx, EngineEvent::PlaybackResult(launch_res));

                    // Refresh local Continue Watching row.
                    let (cw, favs) = catalog::load_local_library().await;
                    let history = tokio::task::spawn_blocking(|| {
                        let h = HistoryManager::new();
                        h.recent.into_iter().rev().take(60).collect::<Vec<_>>()
                    })
                    .await
                    .unwrap_or_default();
                    emit(
                        &tx,
                        &ctx,
                        EngineEvent::LocalLibraryLoaded {
                            continue_watching: cw,
                            favorites: favs,
                            history,
                        },
                    );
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
                cancel,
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

            emit(&tx, &ctx, EngineEvent::FavoriteToggled { is_favorite: is_fav });

            let (cw, favs) = catalog::load_local_library().await;
            let history = tokio::task::spawn_blocking(|| {
                let h = HistoryManager::new();
                h.recent.into_iter().rev().take(60).collect::<Vec<_>>()
            })
            .await
            .unwrap_or_default();
            emit(
                &tx,
                &ctx,
                EngineEvent::LocalLibraryLoaded {
                    continue_watching: cw,
                    favorites: favs,
                    history,
                },
            );
        }

        EngineCommand::ClearHistory => {
            let _ = tokio::task::spawn_blocking(|| {
                let mut h = HistoryManager::new();
                h.clear();
            })
            .await;
            let (cw, favs) = catalog::load_local_library().await;
            emit(
                &tx,
                &ctx,
                EngineEvent::LocalLibraryLoaded {
                    continue_watching: cw,
                    favorites: favs,
                    history: Vec::new(),
                },
            );
            emit(&tx, &ctx, EngineEvent::Toast("Watch history cleared.".into()));
        }

        EngineCommand::SaveConfig(cfg) => {
            let _ = tokio::task::spawn_blocking(move || {
                let _ = moviebox_tui::config::save(&cfg);
            })
            .await;
        }

        EngineCommand::SavePrefs(prefs) => {
            let _ = tokio::task::spawn_blocking(move || {
                let _ = prefs.save();
            })
            .await;
        }

        EngineCommand::LoadAddons => {
            let addons = tokio::task::spawn_blocking(moviebox_tui::config::load_addons)
                .await
                .unwrap_or_default();
            emit(&tx, &ctx, EngineEvent::AddonsLoaded(addons));
        }

        EngineCommand::InstallAddon { manifest_url } => {
            let normalized = AddonClient::normalize_manifest_url(&manifest_url);
            let client = AddonClient::new();
            match client.fetch_manifest(&normalized).await {
                Ok(manifest) => {
                    let name = manifest.name.clone();
                    let addons = tokio::task::spawn_blocking(move || {
                        let mut list = moviebox_tui::config::load_addons();
                        list.retain(|a| a.manifest_url != normalized && a.id != manifest.id);
                        list.push(InstalledAddon {
                            id: manifest.id.clone(),
                            name: manifest.name.clone(),
                            manifest_url: normalized,
                            manifest,
                            enabled: true,
                        });
                        let _ = moviebox_tui::config::save_addons(&list);
                        list
                    })
                    .await
                    .unwrap_or_default();
                    emit(&tx, &ctx, EngineEvent::AddonsLoaded(addons));
                    emit(&tx, &ctx, EngineEvent::Toast(format!("Installed addon: {name}")));
                }
                Err(err) => {
                    emit(&tx, &ctx, EngineEvent::Toast(format!("Addon install failed: {err}")));
                }
            }
        }

        EngineCommand::ToggleAddon { id } => {
            let addons = tokio::task::spawn_blocking(move || {
                let mut list = moviebox_tui::config::load_addons();
                for a in &mut list {
                    if a.id == id {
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
                let mut list = moviebox_tui::config::load_addons();
                list.retain(|a| a.id != id);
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
                    tokio::spawn(async move {
                        if let Some(name) = done_rx.recv().await {
                            let addons =
                                tokio::task::spawn_blocking(moviebox_tui::config::load_addons)
                                    .await
                                    .unwrap_or_default();
                            emit(&tx_done, &ctx_done, EngineEvent::AddonsLoaded(addons));
                            emit(&tx_done, &ctx_done, EngineEvent::AddonWebServerStopped);
                            emit(
                                &tx_done,
                                &ctx_done,
                                EngineEvent::Toast(format!("Installed from phone: {name}")),
                            );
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
            saved_code,
            manually_set,
        } => {
            let favorites =
                tokio::task::spawn_blocking(crate::livetv::models::load_favorites)
                    .await
                    .unwrap_or_default();
            let countries = crate::livetv::parsers::fetch_countries().await;
            let detected_country = if !manually_set {
                crate::livetv::geo::detect_country_iso()
                    .await
                    .map(|iso| crate::livetv::geo::livetv_region_for_iso(&iso))
            } else {
                None
            };
            let active_code = detected_country
                .as_ref()
                .map(|c| c.code.clone())
                .unwrap_or(saved_code);

            emit(
                &tx,
                &ctx,
                EngineEvent::LiveTvInitialized {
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
                            country_code: active_code,
                            channels,
                        },
                    );
                }
                Err(error) => emit(&tx, &ctx, EngineEvent::LiveChannelsFailed { error }),
            }
        }

        EngineCommand::FetchLiveChannels { country_code } => {
            match crate::livetv::parsers::fetch_channels_for_country(&country_code).await {
                Ok(channels) => {
                    emit(
                        &tx,
                        &ctx,
                        EngineEvent::LiveChannelsLoaded {
                            country_code,
                            channels,
                        },
                    );
                }
                Err(error) => emit(&tx, &ctx, EngineEvent::LiveChannelsFailed { error }),
            }
        }

        EngineCommand::PlayLiveChannel { mut channel, prefs } => {
            if channel.is_jiotv
                || channel.stream_url.to_ascii_lowercase().contains("jio.com")
                || channel.stream_url.to_ascii_lowercase().contains("bpk-tv")
            {
                crate::livetv::parsers::ensure_jiotv_headers(&mut channel).await;
            }
            let proxy_url = if channel.needs_proxy() {
                let mut guard = proxy_slot.lock().await;
                if guard.is_none() {
                    match LiveTvProxy::start().await {
                        Ok(p) => *guard = Some(p),
                        Err(e) => {
                            emit(&tx, &ctx, EngineEvent::PlaybackResult(Err(e)));
                            return;
                        }
                    }
                }
                guard
                    .as_ref()
                    .map(|p| p.register_channel(&channel))
                    .unwrap_or_else(|| channel.stream_url.clone())
            } else {
                channel.stream_url.clone()
            };

            let title = channel.name.clone();
            let launch_res = tokio::task::spawn_blocking(move || {
                let req = player::PlaybackLaunch {
                    url: &proxy_url,
                    subtitle_path: None,
                    headers: &[],
                    resume_seconds: None,
                    tracker: None,
                    max_height: None,
                    title: &title,
                };
                player::launch_media(&prefs, &req)
            })
            .await
            .unwrap_or_else(|e| Err(format!("Live TV player error: {e}")));

            emit(&tx, &ctx, EngineEvent::PlaybackResult(launch_res));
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
                let storage = crate::platform::discover_storage_choices();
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
                    let (cw, favs) = catalog::load_local_library().await;
                    let history = tokio::task::spawn_blocking(|| {
                        let h = HistoryManager::new();
                        h.recent.into_iter().rev().take(60).collect::<Vec<_>>()
                    })
                    .await
                    .unwrap_or_default();
                    emit(
                        &tx,
                        &ctx,
                        EngineEvent::LocalLibraryLoaded {
                            continue_watching: cw,
                            favorites: favs,
                            history,
                        },
                    );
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
                        let _ = crate::platform::open_path(&p_open);
                    })
                    .await;
                    emit(&tx, &ctx, EngineEvent::UpdateStatus(msg));
                }
                Err(err) => emit(&tx, &ctx, EngineEvent::UpdateStatus(err)),
            }
        }
    }
}
