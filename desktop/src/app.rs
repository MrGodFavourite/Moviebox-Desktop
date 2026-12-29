//! Top-level eframe::App orchestrator.
//! Connects UI state, async EngineBridge, background ImageCache, keyboard/mouse input,
//! and all screen/overlay renderers (Home, Details, Quick Menu, Live TV, Modals).

use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{Key, Modifiers, ViewportCommand};
use moviebox_tui::providers::models::{MediaDetails, MediaType, ProviderKind, ProviderMediaId};

mod embedded_ui;

use crate::embedded::EmbeddedPlayer;
use crate::engine::{EngineBridge, EngineCommand, EngineEvent};
use crate::media::images::ImageCache;
use crate::prefs::DesktopPrefs;
use crate::state::details::{DetailsState, DetailsZone, FilterKind};
use crate::state::home::{
    HomeCard, TOP_FAVORITES, TOP_LIVE_TV, TOP_PROVIDER, TOP_SEARCH, TOP_SETTINGS,
};
use crate::state::menu::MenuItem;
use crate::state::settings::{ActiveModal, AddonServerInfo};
use crate::state::{AppState, Screen, UiIntent};
use crate::ui::canvas::Canvas;
use crate::ui::theme;

#[derive(Debug, Clone, Copy, Default)]
pub struct LaunchOptions {
    pub start_livetv: bool,
    pub start_menu: bool,
    pub start_addons_web: bool,
}

pub struct MovieBoxApp {
    state: AppState,
    engine: EngineBridge,
    images: ImageCache,
    livetv_initialized: bool,
    /// Latest request ids; replies carrying an older id are ignored.
    next_req: u64,
    home_req: u64,
    details_req: u64,
    live_req: u64,
    last_sync: Instant,
    /// A player launch is in progress; further Play requests are ignored.
    play_pending: bool,
    last_play: Option<Instant>,
    /// In-app Live TV player (only `Some` when built with `embedded-player` and libmpv started).
    embedded: Option<EmbeddedPlayer>,
    embed: Option<embedded_ui::EmbedSession>,
    /// Bumped on every embedded resolve request so stale replies are ignored.
    embed_seq: u64,
}

const SYNC_EVERY: Duration = Duration::from_secs(15);

impl MovieBoxApp {
    pub fn new(cc: &eframe::CreationContext<'_>, opts: LaunchOptions) -> std::io::Result<Self> {
        theme::install_theme(&cc.egui_ctx);

        let config = moviebox_tui::config::load();
        let prefs = DesktopPrefs::load_default();
        let mut state = AppState::new(config, prefs);
        let runtime = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()?,
        );
        let images = ImageCache::new(runtime);
        let engine = EngineBridge::start(cc.egui_ctx.clone());
        let embedded = match EmbeddedPlayer::create(cc.get_proc_address, &cc.egui_ctx) {
            Ok(p) => Some(p),
            Err(e) => {
                log::info!("embedded player unavailable, using external players: {e}");
                None
            }
        };

        state.home.loading = true;

        let mut app = Self {
            state,
            engine,
            images,
            livetv_initialized: false,
            next_req: 0,
            home_req: 0,
            details_req: 0,
            live_req: 0,
            last_sync: Instant::now(),
            play_pending: false,
            last_play: None,
            embedded,
            embed: None,
            embed_seq: 0,
        };

        let req = app.new_home_req();
        app.engine.send(EngineCommand::LoadInitial {
            req,
            provider: app.state.active_provider,
        });
        app.engine.send(EngineCommand::LoadStorageAndPlayers);
        app.engine.send(EngineCommand::LoadAddons);

        if opts.start_livetv {
            app.state.screen = Screen::LiveTv;
            app.init_livetv();
        } else if opts.start_addons_web {
            app.state.modals.active = ActiveModal::Addons;
            app.engine.send(EngineCommand::StartAddonWebServer);
        } else if opts.start_menu {
            app.state.menu.open_for_search("");
        }

        Ok(app)
    }

    fn new_req(&mut self) -> u64 {
        self.next_req += 1;
        self.next_req
    }

    fn new_home_req(&mut self) -> u64 {
        self.home_req = self.new_req();
        self.home_req
    }

    fn claim_playback(&mut self) -> bool {
        let just_played = self
            .last_play
            .is_some_and(|t| t.elapsed() < Duration::from_secs(2));
        if self.play_pending || just_played {
            return false;
        }
        self.play_pending = true;
        self.last_play = Some(Instant::now());
        true
    }

    fn init_livetv(&mut self) {
        self.livetv_initialized = true;
        self.state.livetv.loading = true;
        self.live_req = self.new_req();
        self.engine.send(EngineCommand::InitLiveTv {
            req: self.live_req,
            saved_code: self.state.livetv.country_code.clone(),
            manually_set: self.state.prefs.livetv_user_manually_set(),
        });
    }

    fn load_home(&mut self) {
        self.state.home.loading = true;
        self.state.home.error = None;
        let req = self.new_home_req();
        self.engine.send(EngineCommand::LoadHome {
            req,
            provider: self.state.active_provider,
        });
    }

    fn search(&mut self, query: String) {
        self.state.menu.close();
        self.state.modals.active = ActiveModal::None;
        self.state.screen = Screen::Home;
        self.state.details = None;
        self.state.home.loading = true;
        let req = self.new_home_req();
        self.engine.send(EngineCommand::Search {
            req,
            provider: self.state.active_provider,
            query,
        });
    }

    fn fetch_streams(&mut self) {
        self.details_req = self.new_req();
        let req = self.details_req;
        if let Some(ds) = self.state.details.as_mut() {
            ds.clamp_indices();
            ds.loading_streams = true;
            ds.error = None;
            ds.streams.clear();
            ds.subtitles.clear();
            ds.stream_index = 0;
            self.engine.send(EngineCommand::FetchStreams {
                req,
                details: ds.details.clone(),
                subject_id: ds.active_subject_id().to_string(),
                season: ds.current_season_number(),
                episode: ds.current_episode_number(),
            });
        }
    }

    /// Reloads everything that a backup restore may have replaced on disk.
    fn reload_after_restore(&mut self) {
        self.state.config = moviebox_tui::config::load();
        self.state.prefs = DesktopPrefs::load_default();
        self.state.apply_prefs();
        self.state.active_provider = self.state.config.active_provider;
        self.state.search_active_query = None;
        self.state.home.clear_results();
        self.livetv_initialized = false;
        self.engine.send(EngineCommand::LoadAddons);
        self.load_home();
    }

    fn process_engine_events(&mut self) {
        for event in self.engine.drain_events() {
            match event {
                EngineEvent::LocalLibraryLoaded {
                    continue_watching,
                    favorites,
                    history,
                } => {
                    self.state.home.continue_watching = continue_watching;
                    self.state.home.favorites = favorites;
                    self.state.history_items = history;
                    self.state.home.settle();
                }
                EngineEvent::HomeLoaded {
                    req,
                    provider,
                    title,
                    cards,
                } => {
                    if req == self.home_req && provider == self.state.active_provider {
                        self.state.search_active_query = None;
                        self.state.home.query.clear();
                        self.state.home.results_title = title;
                        self.state.home.results = cards;
                        self.state.home.loading = false;
                        self.state.home.error = None;
                        self.state.home.settle();
                    }
                }
                EngineEvent::HomeFailed {
                    req,
                    provider,
                    error,
                } => {
                    if req == self.home_req && provider == self.state.active_provider {
                        self.state.home.clear_results();
                        self.state.home.loading = false;
                        self.state.home.error = Some(error);
                        self.state.home.settle();
                    }
                }
                EngineEvent::SearchLoaded {
                    req,
                    provider,
                    query,
                    cards,
                } => {
                    if req == self.home_req {
                        self.state.active_provider = provider;
                        self.state.search_active_query = Some(query.clone());
                        self.state.home.show_search(query, cards);
                    }
                }
                EngineEvent::SearchFailed { req, error } => {
                    if req == self.home_req {
                        self.state.home.loading = false;
                        self.state.show_toast(error);
                    }
                }
                EngineEvent::SuggestionsLoaded(query, list) => {
                    if query == self.state.menu.query.trim() {
                        self.state.menu.suggestions = list;
                    }
                }
                EngineEvent::DetailsLoaded {
                    req,
                    details,
                    is_favorite,
                } => {
                    if req == self.details_req
                        && let Some(ds) = self.state.details.as_mut()
                    {
                        ds.details = details;
                        ds.is_favorite = is_favorite;
                        ds.loading_details = false;
                        ds.select_current_dub();
                        ds.select_wanted_episode();
                        ds.clamp_indices();
                        ds.scroll_chips_to_focus = true;
                    }
                }
                EngineEvent::DetailsFailed { req, error } => {
                    if req == self.details_req {
                        if let Some(ds) = self.state.details.as_mut() {
                            ds.loading_details = false;
                            ds.loading_streams = false;
                            ds.error = Some(error.clone());
                        }
                        self.state.show_toast(error);
                    }
                }
                EngineEvent::StreamsPartial { req, streams } => {
                    if req == self.details_req
                        && let Some(ds) = self.state.details.as_mut()
                    {
                        ds.streams = streams;
                        ds.error = None;
                        ds.clamp_indices();
                    }
                }
                EngineEvent::StreamsLoaded {
                    req,
                    streams,
                    subtitles,
                } => {
                    if req == self.details_req
                        && let Some(ds) = self.state.details.as_mut()
                    {
                        ds.streams = streams;
                        ds.subtitles = subtitles;
                        ds.loading_streams = false;
                        ds.error = None;
                        ds.clamp_indices();
                    }
                }
                EngineEvent::StreamsFailed { req, error } => {
                    if req == self.details_req {
                        if let Some(ds) = self.state.details.as_mut() {
                            ds.loading_streams = false;
                            ds.error = Some(error.clone());
                        }
                        self.state.show_toast(error);
                    }
                }
                EngineEvent::PlaybackResult(res) => {
                    self.play_pending = false;
                    if let Some(ds) = self.state.details.as_mut() {
                        ds.resolving_playback = false;
                    }
                    match res {
                        Ok(msg) => self.state.show_toast(msg),
                        Err(err) => {
                            self.last_play = None;
                            self.state.show_toast(err);
                        }
                    }
                }
                EngineEvent::LiveStreamResolved { seq, url, .. } => {
                    self.on_live_stream_resolved(seq, url);
                }
                EngineEvent::LiveStreamFailed { seq, error } => {
                    self.on_live_stream_failed(seq, error);
                }
                EngineEvent::DownloadProgress(msg) => {
                    self.state.download_status = Some(msg);
                }
                EngineEvent::DownloadFinished(res) => {
                    self.state.download_status = None;
                    match res {
                        Ok(path) => self
                            .state
                            .show_toast(format!("Download complete: {}", path.display())),
                        Err(err) if err == "Cancelled." || err == "Download paused." => {
                            self.state.show_toast("Download cancelled.")
                        }
                        Err(err) => self.state.show_toast(format!("Download failed: {err}")),
                    }
                }
                EngineEvent::FavoriteToggled { is_favorite } => {
                    if let Some(ds) = self.state.details.as_mut() {
                        ds.is_favorite = is_favorite;
                    }
                    self.state.show_toast(if is_favorite {
                        "Added to Favorites"
                    } else {
                        "Removed from Favorites"
                    });
                }
                EngineEvent::Restored => self.reload_after_restore(),
                EngineEvent::AddonsLoaded(addons) => {
                    let has_enabled = addons.iter().any(|a| a.enabled);
                    self.state.modals.addons = addons;
                    if has_enabled && !self.state.config.addons_enabled {
                        self.state.config.addons_enabled = true;
                        self.engine
                            .send(EngineCommand::SaveConfig(self.state.config.clone()));
                    }
                }
                EngineEvent::AddonWebServerStarted { url, token_preview } => {
                    self.state.modals.addon_server = Some(AddonServerInfo { url, token_preview });
                }
                EngineEvent::AddonWebServerStopped => {
                    self.state.modals.addon_server = None;
                }
                EngineEvent::LiveTvInitialized {
                    req,
                    countries,
                    favorites,
                    detected_country,
                } => {
                    self.state.livetv.countries = countries;
                    self.state.livetv.favorite_keys = favorites;
                    if let Some(c) = detected_country.filter(|_| req == self.live_req) {
                        self.state.livetv.country_code = c.code;
                        self.state.livetv.country_name = c.name;
                        self.state.livetv.country_flag = c.flag;
                    }
                }
                EngineEvent::LiveChannelsLoaded {
                    req,
                    country_code,
                    channels,
                } => {
                    if req == self.live_req {
                        self.state.livetv.country_code = country_code;
                        self.state.livetv.channels = channels;
                        self.state.livetv.loading = false;
                        self.state.livetv.error = None;
                        self.state.livetv.clamp_focus();
                    }
                }
                EngineEvent::LiveChannelsFailed { req, error } => {
                    if req == self.live_req {
                        self.state.livetv.loading = false;
                        self.state.livetv.error = Some(error);
                    }
                }
                EngineEvent::StorageAndPlayersLoaded { players, storage } => {
                    self.state.modals.detected_players = players;
                    self.state.modals.storage_choices = storage;
                }
                EngineEvent::DohBenchmarkDone(results) => {
                    self.state.modals.doh_benchmark = results;
                    self.state.modals.doh_benchmarking = false;
                }
                EngineEvent::DiagnosticsDone(lines) => {
                    self.state.modals.diagnostics_lines = lines;
                    self.state.modals.running_diagnostics = false;
                }
                EngineEvent::UpdateAvailable(info) => {
                    self.state.modals.pending_update = Some(info);
                    self.state.modals.update_status = Some("New update available!".into());
                    self.state.modals.active = ActiveModal::UpdatePrompt;
                }
                EngineEvent::UpdateStatus(msg) => {
                    self.state.modals.update_status = Some(msg.clone());
                    if self.state.modals.active != ActiveModal::UpdatePrompt {
                        self.state.show_toast(msg);
                    }
                }
                EngineEvent::Toast(msg) => self.state.show_toast(msg),
            }
        }
    }

    fn handle_keyboard(&mut self, ctx: &egui::Context) -> UiIntent {
        let mut intent = UiIntent::None;
        let text_focused = ctx.wants_keyboard_input();

        ctx.input(|i| {
            // Global shortcuts (work anywhere)
            if i.key_pressed(Key::F11) {
                intent = UiIntent::ToggleFullscreen;
                return;
            }
            if i.key_pressed(Key::F10) {
                intent = UiIntent::OpenModal(ActiveModal::Settings);
                return;
            }
            if i.modifiers.matches_logically(Modifiers::CTRL) && i.key_pressed(Key::T) {
                intent = UiIntent::OpenLiveTv;
                return;
            }
            if i.modifiers.matches_logically(Modifiers::CTRL) && i.key_pressed(Key::P) {
                intent = UiIntent::OpenModal(ActiveModal::PlayerPicker);
                return;
            }
            if i.key_pressed(Key::Escape) {
                if self.state.modals.active != ActiveModal::None {
                    intent = UiIntent::CloseModal;
                } else if self.state.menu.open {
                    intent = UiIntent::CloseQuickMenu;
                } else if self.state.screen == Screen::LiveTv
                    && self.state.livetv.show_country_modal
                {
                    self.state.livetv.show_country_modal = false;
                } else if let Some(ds) = self
                    .state
                    .details
                    .as_mut()
                    .filter(|d| d.open_filter.is_some())
                {
                    ds.open_filter = None;
                } else if self.state.screen != Screen::Home
                    || self.state.search_active_query.is_some()
                {
                    intent = UiIntent::Back;
                }
                return;
            }

            if self.state.menu.open && self.state.modals.active == ActiveModal::None {
                let len = MenuItem::ALL.len();
                if i.key_pressed(Key::ArrowDown) {
                    self.state.menu.selected_side = (self.state.menu.selected_side + 1) % len;
                    return;
                }
                if i.key_pressed(Key::ArrowUp) {
                    self.state.menu.selected_side = (self.state.menu.selected_side + len - 1) % len;
                    return;
                }
                // Enter submits the typed search unless a side item was chosen.
                if i.key_pressed(Key::Enter)
                    && (!text_focused
                        || self.state.menu.query.trim().is_empty()
                        || self.state.menu.selected_side != 0)
                {
                    if let Some(&item) = MenuItem::ALL.get(self.state.menu.selected_side) {
                        intent = UiIntent::SelectMenuItem(item);
                    }
                    return;
                }
            }

            // Do not hijack typing keys while a text input has focus.
            if text_focused {
                return;
            }

            if i.key_pressed(Key::Backspace) {
                if self.state.modals.active != ActiveModal::None {
                    intent = UiIntent::CloseModal;
                } else if self.state.menu.open {
                    intent = UiIntent::CloseQuickMenu;
                } else if self.state.screen != Screen::Home
                    || self.state.search_active_query.is_some()
                {
                    intent = UiIntent::Back;
                }
                return;
            }

            if (i.key_pressed(Key::M) || i.key_pressed(Key::Slash))
                && self.state.modals.active == ActiveModal::None
            {
                if self.state.menu.open {
                    intent = UiIntent::CloseQuickMenu;
                } else {
                    intent = UiIntent::OpenQuickMenu;
                }
                return;
            }

            if self.state.menu.open {
                return;
            }

            if self.state.modals.active != ActiveModal::None {
                return;
            }

            if i.modifiers.is_none()
                && i.key_pressed(Key::X)
                && self.state.download_status.is_some()
            {
                intent = UiIntent::CancelDownload;
                return;
            }

            if i.key_pressed(Key::ArrowUp)
                || i.key_pressed(Key::ArrowDown)
                || i.key_pressed(Key::ArrowLeft)
                || i.key_pressed(Key::ArrowRight)
                || i.key_pressed(Key::PageUp)
                || i.key_pressed(Key::PageDown)
                || i.key_pressed(Key::Home)
                || i.key_pressed(Key::End)
                || i.key_pressed(Key::Tab)
            {
                self.state.keyboard_nav = true;
            }

            match self.state.screen {
                Screen::Home => {
                    if i.key_pressed(Key::ArrowLeft) {
                        self.state.home.move_left();
                    } else if i.key_pressed(Key::ArrowRight) {
                        self.state.home.move_right();
                    } else if i.key_pressed(Key::ArrowUp) {
                        self.state.home.move_up();
                    } else if i.key_pressed(Key::ArrowDown) {
                        self.state.home.move_down();
                    } else if i.key_pressed(Key::Enter) {
                        if self.state.home.focused_row.is_none() {
                            intent = match self.state.home.top_focus {
                                TOP_SEARCH => UiIntent::OpenQuickMenu,
                                TOP_PROVIDER => {
                                    UiIntent::SwitchProvider(self.state.next_provider())
                                }
                                TOP_LIVE_TV => UiIntent::OpenLiveTv,
                                TOP_FAVORITES => UiIntent::OpenFavorites,
                                TOP_SETTINGS => UiIntent::OpenModal(ActiveModal::Settings),
                                _ => UiIntent::None,
                            };
                        } else if let Some(card) = self.state.home.focused_card() {
                            intent = UiIntent::OpenCard(card);
                        }
                    } else if i.key_pressed(Key::F5) {
                        intent = UiIntent::ReloadHome;
                    }
                }
                Screen::Details => {
                    if let Some(ds) = self.state.details.as_mut() {
                        if i.key_pressed(Key::F5) {
                            intent = UiIntent::SelectEpisode(ds.episode_index);
                            return;
                        }
                        // Keyboard-only access to the buttons and filter pills above the list.
                        if i.modifiers.is_none() {
                            match ds.zone {
                                DetailsZone::Buttons => {
                                    if i.key_pressed(Key::ArrowLeft) {
                                        ds.button_index = ds.button_index.saturating_sub(1);
                                        return;
                                    } else if i.key_pressed(Key::ArrowRight) {
                                        ds.button_index = (ds.button_index + 1).min(3);
                                        return;
                                    } else if i.key_pressed(Key::ArrowDown) {
                                        ds.zone = DetailsZone::Filters;
                                        return;
                                    } else if i.key_pressed(Key::Enter) {
                                        intent = details_button_intent(ds);
                                        return;
                                    }
                                }
                                DetailsZone::Filters => {
                                    if i.key_pressed(Key::ArrowLeft) {
                                        ds.filter_index = ds.filter_index.saturating_sub(1);
                                        return;
                                    } else if i.key_pressed(Key::ArrowRight) {
                                        ds.filter_index = (ds.filter_index + 1).min(2);
                                        return;
                                    } else if i.key_pressed(Key::ArrowUp) {
                                        ds.zone = DetailsZone::Buttons;
                                        return;
                                    } else if i.key_pressed(Key::ArrowDown) {
                                        ds.zone = DetailsZone::Streams;
                                        ds.scroll_to_focus = true;
                                        return;
                                    } else if i.key_pressed(Key::Enter) {
                                        let idx = ds.filter_index;
                                        intent = details_filter_intent(ds, idx);
                                        return;
                                    }
                                }
                                DetailsZone::Streams => {
                                    if i.key_pressed(Key::ArrowUp) && ds.stream_index == 0 {
                                        ds.zone = DetailsZone::Filters;
                                        return;
                                    }
                                }
                            }
                        }
                        let vis_len = ds.filtered_stream_indices().len();
                        if i.key_pressed(Key::ArrowDown) && vis_len > 0 {
                            ds.stream_index = (ds.stream_index + 1).min(vis_len - 1);
                            ds.scroll_to_focus = true;
                        } else if i.key_pressed(Key::ArrowUp) && ds.stream_index > 0 {
                            ds.stream_index -= 1;
                            ds.scroll_to_focus = true;
                        } else if (i.key_pressed(Key::PageDown) || i.key_pressed(Key::End))
                            && vis_len > 0
                        {
                            let step = if i.key_pressed(Key::End) { vis_len } else { 8 };
                            ds.stream_index = (ds.stream_index + step).min(vis_len - 1);
                            ds.scroll_to_focus = true;
                        } else if i.key_pressed(Key::PageUp) || i.key_pressed(Key::Home) {
                            let step = if i.key_pressed(Key::Home) { vis_len } else { 8 };
                            ds.stream_index = ds.stream_index.saturating_sub(step);
                            ds.scroll_to_focus = true;
                        } else if i.key_pressed(Key::Enter) {
                            if let Some(rel) = ds.selected_release().cloned() {
                                intent = UiIntent::PlayRelease(rel);
                            }
                        } else if i.modifiers.is_none() {
                            let seasons = ds.details.seasons.len();
                            let episodes = ds
                                .details
                                .seasons
                                .get(ds.season_index)
                                .map(|s| s.episodes.len())
                                .unwrap_or(0);
                            let dubs = ds.details.dubs.len();
                            let next_filter = |kind: FilterKind, current: &Option<String>| {
                                let options = ds.filter_options(kind);
                                let pos = options
                                    .iter()
                                    .position(|(v, _, _)| v == current)
                                    .unwrap_or(0);
                                let value = options[(pos + 1) % options.len()].0.clone();
                                UiIntent::SetStreamFilter(kind, value)
                            };
                            if i.key_pressed(Key::ArrowLeft) && ds.episode_index > 0 {
                                intent = UiIntent::SelectEpisode(ds.episode_index - 1);
                            } else if i.key_pressed(Key::ArrowRight)
                                && ds.episode_index + 1 < episodes
                            {
                                intent = UiIntent::SelectEpisode(ds.episode_index + 1);
                            } else if i.key_pressed(Key::OpenBracket) && ds.season_index > 0 {
                                intent = UiIntent::SelectSeason(ds.season_index - 1);
                            } else if i.key_pressed(Key::CloseBracket)
                                && ds.season_index + 1 < seasons
                            {
                                intent = UiIntent::SelectSeason(ds.season_index + 1);
                            } else if i.key_pressed(Key::L) && dubs > 1 {
                                let next = if ds.language_index + 1 < dubs {
                                    ds.language_index + 1
                                } else {
                                    0
                                };
                                intent = UiIntent::SelectLanguage(next);
                            } else if i.key_pressed(Key::S) {
                                intent = next_filter(FilterKind::Source, &ds.filter.source);
                            } else if i.key_pressed(Key::Q) {
                                intent = next_filter(FilterKind::Quality, &ds.filter.quality);
                            } else if i.key_pressed(Key::K) {
                                intent = next_filter(FilterKind::Language, &ds.filter.language);
                            } else if i.key_pressed(Key::C) {
                                intent = UiIntent::ClearStreamFilters;
                            } else if i.key_pressed(Key::F) {
                                intent = UiIntent::ToggleFavoriteCurrent;
                            } else if i.key_pressed(Key::D) {
                                if let Some(rel) = ds.selected_release().cloned() {
                                    intent = UiIntent::DownloadRelease(rel);
                                }
                            }
                        }
                    }
                }
                Screen::LiveTv => {
                    if self.state.livetv.show_country_modal {
                        return;
                    }
                    let cols = self.state.livetv.grid_cols.max(1) as isize;
                    if i.key_pressed(Key::F5) {
                        intent = UiIntent::SelectLiveTvCountry(
                            self.state.livetv.country_code.clone(),
                            self.state.livetv.country_name.clone(),
                            self.state.livetv.country_flag.clone(),
                        );
                    } else if i.key_pressed(Key::ArrowLeft) {
                        self.state.livetv.move_grid(-1);
                    } else if i.key_pressed(Key::ArrowRight) {
                        self.state.livetv.move_grid(1);
                    } else if i.key_pressed(Key::ArrowUp) {
                        self.state.livetv.move_grid(-cols);
                    } else if i.key_pressed(Key::ArrowDown) {
                        self.state.livetv.move_grid(cols);
                    } else if i.key_pressed(Key::PageUp) {
                        self.state.livetv.move_grid(-3 * cols);
                    } else if i.key_pressed(Key::PageDown) {
                        self.state.livetv.move_grid(3 * cols);
                    } else if i.key_pressed(Key::Home) {
                        self.state.livetv.move_grid(-(i32::MAX as isize));
                    } else if i.key_pressed(Key::End) {
                        self.state.livetv.move_grid(i32::MAX as isize);
                    } else if i.key_pressed(Key::OpenBracket) {
                        self.state.livetv.cycle_category(false);
                    } else if i.key_pressed(Key::CloseBracket) {
                        self.state.livetv.cycle_category(true);
                    } else if i.key_pressed(Key::Enter) {
                        let filtered = self.state.livetv.filtered_indices();
                        if let Some(&idx) = filtered.get(self.state.livetv.focused_index) {
                            if let Some(ch) = self.state.livetv.channels.get(idx).cloned() {
                                intent = UiIntent::PlayLiveChannel(ch);
                            }
                        }
                    }
                }
            }
        });

        intent
    }

    fn apply_intent(&mut self, ctx: &egui::Context, intent: UiIntent) {
        match intent {
            UiIntent::None => {}
            UiIntent::Back => {
                if self.state.screen == Screen::Details {
                    self.state.screen = self.state.previous_screen;
                    self.state.details = None;
                } else if self.state.screen == Screen::LiveTv {
                    self.state.screen = Screen::Home;
                } else if self.state.search_active_query.is_some() {
                    self.state.search_active_query = None;
                    self.state.menu.query.clear();
                    self.state.home.clear_results();
                    self.load_home();
                }
            }
            UiIntent::ReloadHome => {
                self.state.search_active_query = None;
                self.state.menu.query.clear();
                self.load_home();
            }
            UiIntent::SwitchProvider(next) => {
                self.state.active_provider = next;
                self.state.config.active_provider = next;
                self.state.search_active_query = None;
                self.state.menu.query.clear();
                self.state.home.clear_results();
                self.engine
                    .send(EngineCommand::SaveConfig(self.state.config.clone()));
                self.load_home();
            }
            UiIntent::OpenCard(card) => {
                self.open_details_for_card(card);
            }
            UiIntent::OpenQuickMenu => {
                let q = self.state.search_active_query.clone().unwrap_or_default();
                self.state.menu.open_for_search(&q);
            }
            UiIntent::CloseQuickMenu => {
                self.state.menu.close();
            }
            UiIntent::SelectMenuItem(item) => {
                self.state.menu.close();
                match item {
                    MenuItem::Search => {
                        self.state.menu.open_for_search("");
                    }
                    MenuItem::Browse => {
                        self.state.modals.active = ActiveModal::BrowsePresets;
                    }
                    MenuItem::Favorite => {
                        if let Some(ds) = &self.state.details {
                            self.engine.send(EngineCommand::ToggleFavorite {
                                details: ds.details.clone(),
                            });
                        } else {
                            self.apply_intent(ctx, UiIntent::OpenFavorites);
                        }
                    }
                    MenuItem::Download => {
                        self.state.modals.active = ActiveModal::DownloadFolder;
                    }
                    MenuItem::History => {
                        self.state.modals.active = ActiveModal::History;
                    }
                    MenuItem::LiveTv => {
                        self.apply_intent(ctx, UiIntent::OpenLiveTv);
                    }
                    MenuItem::Addons => {
                        self.engine.send(EngineCommand::LoadAddons);
                        self.state.modals.active = ActiveModal::Addons;
                    }
                    MenuItem::Settings => {
                        self.state.modals.active = ActiveModal::Settings;
                    }
                }
            }
            UiIntent::SearchQueryChanged(q) => {
                self.state.menu.selected_side = 0;
                if q.trim().len() >= 2 {
                    self.engine.send(EngineCommand::Suggest {
                        query: q.trim().to_string(),
                    });
                } else {
                    self.state.menu.suggestions.clear();
                }
            }
            UiIntent::SubmitSearch(q) => self.search(q),
            UiIntent::BrowsePreset(query) => self.search(query),
            UiIntent::OpenLiveTv => {
                self.state.menu.close();
                self.state.modals.active = ActiveModal::None;
                self.state.details = None;
                self.state.screen = Screen::LiveTv;
                if !self.livetv_initialized {
                    self.init_livetv();
                }
            }
            UiIntent::OpenFavorites => {
                if self.state.home.favorites.is_empty() {
                    self.state
                        .show_toast("No Favorites yet — open any title and click Favorite.");
                    return;
                }
                self.state.details = None;
                self.state.screen = Screen::Home;
                if self.state.search_active_query.take().is_some() {
                    self.state.home.clear_results();
                    self.load_home();
                }
                let _ = self.state.home.focus_favorites();
            }
            UiIntent::OpenModal(modal) => {
                self.state.menu.close();
                self.state.revert_modal_drafts();
                self.state.modals.pending_confirm = None;
                self.state.modals.active = modal;
                if modal == ActiveModal::Addons {
                    self.engine.send(EngineCommand::LoadAddons);
                } else if matches!(
                    modal,
                    ActiveModal::PlayerPicker | ActiveModal::DownloadFolder
                ) {
                    self.engine.send(EngineCommand::LoadStorageAndPlayers);
                }
            }
            UiIntent::CloseModal => {
                if self.state.modals.active == ActiveModal::Addons
                    && self.state.modals.addon_server.is_some()
                {
                    self.engine.send(EngineCommand::StopAddonWebServer);
                }
                self.state.modals.pending_confirm = None;
                self.state.modals.pending_playback = None;
                self.state.modals.active = ActiveModal::None;
                self.state.revert_modal_drafts();
            }
            UiIntent::ToggleFullscreen => {
                self.state.is_fullscreen = !self.state.is_fullscreen;
                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.state.is_fullscreen));
            }
            UiIntent::SelectSeason(idx) => {
                if let Some(ds) = self.state.details.as_mut() {
                    ds.season_index = idx;
                    ds.episode_index = 0;
                    ds.scroll_chips_to_focus = true;
                }
                self.fetch_streams();
            }
            UiIntent::SelectEpisode(idx) => {
                if let Some(ds) = self.state.details.as_mut() {
                    ds.episode_index = idx;
                    ds.scroll_chips_to_focus = true;
                }
                self.fetch_streams();
            }
            UiIntent::SelectLanguage(idx) => {
                if let Some(ds) = self.state.details.as_mut() {
                    ds.language_index = idx;
                    ds.scroll_chips_to_focus = true;
                }
                self.fetch_streams();
            }
            UiIntent::SetStreamFilter(kind, val) => {
                if let Some(ds) = self.state.details.as_mut() {
                    match kind {
                        crate::state::details::FilterKind::Source => ds.filter.source = val,
                        crate::state::details::FilterKind::Quality => ds.filter.quality = val,
                        crate::state::details::FilterKind::Language => ds.filter.language = val,
                    }
                    ds.stream_index = 0;
                    ds.clamp_indices();
                }
            }
            UiIntent::ClearStreamFilters => {
                if let Some(ds) = self.state.details.as_mut() {
                    ds.filter.clear();
                    ds.stream_index = 0;
                }
            }
            UiIntent::ToggleFavoriteCurrent => {
                if let Some(ds) = &self.state.details {
                    self.engine.send(EngineCommand::ToggleFavorite {
                        details: ds.details.clone(),
                    });
                }
            }
            UiIntent::PlayRelease(release) => {
                if self.state.details.is_none() {
                    return;
                }
                if self
                    .state
                    .prefs
                    .player_id()
                    .trim()
                    .eq_ignore_ascii_case("ask")
                {
                    self.state.modals.pending_playback =
                        Some(crate::state::settings::PendingPlayback::Release(release));
                    if self.state.modals.detected_players.is_empty() {
                        self.engine.send(EngineCommand::LoadStorageAndPlayers);
                    }
                    self.state.modals.active = ActiveModal::AskPlayer;
                    return;
                }
                let prefs = self.state.prefs.clone();
                self.dispatch_play_release(release, prefs);
            }
            UiIntent::DownloadRelease(mut release) => {
                if self.state.download_status.is_some() {
                    self.state
                        .show_toast("A download is already running (X cancels it).");
                } else if let Some(ds) = self.state.details.as_ref() {
                    if release.language.is_none() {
                        release.language = ds
                            .details
                            .dubs
                            .get(ds.language_index)
                            .map(|d| d.language.clone());
                    }
                    let details = ds.details.clone();
                    let s = ds.current_season_number();
                    let e = ds.current_episode_number();
                    self.state.download_status = Some("Starting download...".into());
                    self.engine.send(EngineCommand::DownloadRelease {
                        details,
                        release,
                        season: s,
                        episode: e,
                        custom_dir: self.state.prefs.download_dir().to_string(),
                    });
                }
            }
            UiIntent::CancelDownload => {
                self.engine.send(EngineCommand::CancelDownload);
            }
            UiIntent::SelectLiveTvCountry(code, name, flag) => {
                self.state.livetv.country_code = code.clone();
                self.state.livetv.country_name = name.clone();
                self.state.livetv.country_flag = flag.clone();
                self.state.livetv.selected_category = "All".to_string();
                self.state.livetv.focused_index = 0;
                self.state.livetv.error = None;
                self.state.livetv.loading = true;

                let prefs = &mut self.state.prefs;
                prefs.set_str("livetv_country_code", code.clone());
                prefs.set_str("livetv_country_name", name);
                prefs.set_str("livetv_country_flag", flag);
                prefs.set_bool("livetv_user_manually_set", true);
                self.live_req = self.new_req();
                self.engine.send(EngineCommand::FetchLiveChannels {
                    req: self.live_req,
                    country_code: code,
                });
            }
            UiIntent::PlayLiveChannel(channel) => {
                if self.embedded_enabled() {
                    self.start_embedded(channel);
                    return;
                }
                if self
                    .state
                    .prefs
                    .player_id()
                    .trim()
                    .eq_ignore_ascii_case("ask")
                {
                    self.state.modals.pending_playback = Some(
                        crate::state::settings::PendingPlayback::LiveChannel(channel),
                    );
                    if self.state.modals.detected_players.is_empty() {
                        self.engine.send(EngineCommand::LoadStorageAndPlayers);
                    }
                    self.state.modals.active = ActiveModal::AskPlayer;
                    return;
                }
                let prefs = self.state.prefs.clone();
                self.dispatch_play_live_channel(channel, prefs);
            }
            UiIntent::ToggleLiveFavorite(ch) => {
                let key = ch.identity_key();
                if self.state.livetv.favorite_keys.contains(&key) {
                    self.state.livetv.favorite_keys.remove(&key);
                } else {
                    self.state.livetv.favorite_keys.insert(key);
                }
                self.state.livetv.clamp_focus();
                self.engine.send(EngineCommand::SaveLiveFavorites(
                    self.state.livetv.favorite_keys.clone(),
                ));
            }
            UiIntent::SavePlayerChoice(player_id, custom_cmd) => {
                self.state.prefs.set_str("player_id", player_id);
                self.state.prefs.set_str("custom_player_cmd", custom_cmd);
                self.state.modals.active = ActiveModal::None;
                self.state.show_toast("Player preference saved.");
            }
            UiIntent::ConfirmAskPlayer(player_id) => {
                self.state.modals.active = ActiveModal::None;
                if let Some(pending) = self.state.modals.pending_playback.take() {
                    let one_shot_prefs = self.state.prefs.with_player_override(player_id);
                    match pending {
                        crate::state::settings::PendingPlayback::Release(release) => {
                            self.dispatch_play_release(release, one_shot_prefs);
                        }
                        crate::state::settings::PendingPlayback::LiveChannel(channel) => {
                            self.dispatch_play_live_channel(channel, one_shot_prefs);
                        }
                    }
                }
            }
            UiIntent::SaveDownloadDir(dir) => {
                self.state.prefs.set_str("download_dir", dir);
                self.state.modals.active = ActiveModal::None;
                self.state.show_toast("Download folder saved.");
            }
            UiIntent::OpenDownloadFolder => {
                let saved = self.state.prefs.download_dir().trim();
                let custom = (!saved.is_empty()).then(|| std::path::PathBuf::from(saved));
                let dir = moviebox_tui::service::resolve_download_dir(custom.as_deref());
                let _ = std::fs::create_dir_all(&dir);
                if let Err(e) = crate::platform::open_path(&dir.to_string_lossy()) {
                    self.state.show_toast(e);
                }
            }
            UiIntent::InstallAddonUrl(url) => {
                self.state.show_toast("Fetching addon manifest...");
                self.engine
                    .send(EngineCommand::InstallAddon { manifest_url: url });
            }
            UiIntent::ToggleAddon(id) => {
                self.engine.send(EngineCommand::ToggleAddon { id });
            }
            UiIntent::RemoveAddon(id) => {
                self.engine.send(EngineCommand::RemoveAddon { id });
            }
            UiIntent::StartAddonWebServer => {
                self.engine.send(EngineCommand::StartAddonWebServer);
            }
            UiIntent::StopAddonWebServer => {
                self.engine.send(EngineCommand::StopAddonWebServer);
            }
            UiIntent::SaveDohSettings(provider, custom_url) => {
                crate::livetv::doh::set_active(&provider, &custom_url);
                moviebox_tui::net::set_runtime_doh_config(&provider, &custom_url);
                self.state.prefs.set_str("doh_provider", provider);
                self.state.prefs.set_str("doh_custom_url", custom_url);
                self.state.modals.active = ActiveModal::None;
                self.state.show_toast("DNS-over-HTTPS settings saved.");
            }
            UiIntent::RunDohBenchmark => {
                self.state.modals.doh_benchmarking = true;
                self.engine.send(EngineCommand::RunDohBenchmark);
            }
            UiIntent::BackupDataNow => {
                self.engine.send(EngineCommand::BackupNow);
            }
            UiIntent::RestoreDataNow => {
                self.engine.send(EngineCommand::RestoreNow);
            }
            UiIntent::RunDiagnostics => {
                self.state.modals.active = ActiveModal::Diagnostics;
                self.state.modals.running_diagnostics = true;
                self.engine.send(EngineCommand::RunDiagnostics);
            }
            UiIntent::ExportDiagnostics => {
                self.engine.send(EngineCommand::ExportDiagnostics(
                    self.state.modals.diagnostics_lines.clone(),
                ));
            }
            UiIntent::CheckForUpdates => {
                self.state.modals.active = ActiveModal::UpdatePrompt;
                self.state.modals.update_status = Some("Checking GitHub Releases...".into());
                self.engine.send(EngineCommand::CheckUpdates {
                    repo: self.state.prefs.update_repo().to_string(),
                });
            }
            UiIntent::InstallPendingUpdate => {
                if let Some(rel) = self.state.modals.pending_update.clone() {
                    self.engine.send(EngineCommand::InstallUpdate(rel));
                }
            }
            UiIntent::ClearWatchHistory => {
                self.engine.send(EngineCommand::ClearHistory);
            }
            UiIntent::RemoveHistory(provider, id) => {
                self.state
                    .home
                    .continue_watching
                    .retain(|c| !(c.provider == provider && c.id == id));
                self.state.home.settle();
                self.engine
                    .send(EngineCommand::RemoveHistory(provider, id));
            }
            UiIntent::OpenHistoryItem(item) => {
                self.state.modals.active = ActiveModal::None;
                let provider =
                    ProviderKind::parse(&item.provider).unwrap_or(ProviderKind::MovieBox);
                let card = HomeCard {
                    id: item.subject_id,
                    provider,
                    title: item.title,
                    year: item.release_year,
                    duration: None,
                    rating: None,
                    media_type: if item.stype == 2 {
                        MediaType::Series
                    } else {
                        MediaType::Movie
                    },
                    poster_url: item.cover_url,
                    season: item.season,
                    episode: item.episode.max(1),
                    progress: None,
                };
                self.open_details_for_card(card);
            }
            UiIntent::SaveConfig => {
                let enabled = self.state.enabled_providers();
                let mut switched = false;
                if !enabled.contains(&self.state.active_provider) {
                    let fallback = enabled[0];
                    self.state.active_provider = fallback;
                    self.state.config.active_provider = fallback;
                    self.state.search_active_query = None;
                    self.state.home.clear_results();
                    switched = true;
                }
                self.engine
                    .send(EngineCommand::SaveConfig(self.state.config.clone()));
                if switched {
                    self.load_home();
                }
            }
        }
    }

    fn dispatch_play_release(
        &mut self,
        release: moviebox_tui::providers::models::Release,
        prefs: crate::prefs::DesktopPrefs,
    ) {
        if self.state.details.is_none() || !self.claim_playback() {
            return;
        }
        if let Some(ds) = self.state.details.as_mut() {
            ds.resolving_playback = true;
            let details = ds.details.clone();
            let subs = ds.subtitles.clone();
            let s = ds.current_season_number();
            let e = ds.current_episode_number();
            self.state
                .show_toast("Resolving stream & starting player...");
            self.engine.send(EngineCommand::PlayRelease {
                details,
                release,
                subtitles: subs,
                season: s,
                episode: e,
                prefs,
            });
        }
    }

    fn dispatch_play_live_channel(
        &mut self,
        channel: crate::livetv::models::LiveChannel,
        prefs: crate::prefs::DesktopPrefs,
    ) {
        if !self.claim_playback() {
            return;
        }
        self.state
            .show_toast(format!("Starting {}...", channel.name));
        self.engine
            .send(EngineCommand::PlayLiveChannel { channel, prefs });
    }

    fn open_details_for_card(&mut self, card: HomeCard) {
        let placeholder = MediaDetails {
            id: ProviderMediaId {
                provider: card.provider,
                value: card.id.clone(),
            },
            title: card.title.clone(),
            media_type: card.media_type,
            year: if card.year.is_empty() {
                None
            } else {
                Some(card.year.clone())
            },
            description: None,
            tagline: None,
            imdb_rating: card.rating.clone(),
            director: None,
            stars: None,
            prints: None,
            audios: None,
            poster_url: card.poster_url.clone(),
            duration: card.duration.clone(),
            genres: Vec::new(),
            seasons: Vec::new(),
            dubs: Vec::new(),
        };
        if self.state.screen != Screen::Details {
            self.state.previous_screen = self.state.screen;
        }
        let is_series = card.media_type == MediaType::Series;
        let init_season = if is_series { card.season } else { 0 };
        let init_episode = if is_series { card.episode.max(1) } else { 0 };
        let fallback_details = placeholder.clone();
        let mut details = DetailsState::new(placeholder, false);
        details.want_season = init_season;
        details.want_episode = init_episode;
        self.state.details = Some(details);
        self.state.screen = Screen::Details;
        self.details_req = self.new_req();
        self.engine.send(EngineCommand::FetchDetails {
            req: self.details_req,
            provider: card.provider,
            subject_id: card.id,
            season: init_season,
            episode: init_episode,
            fallback_details,
        });
    }
}

impl eframe::App for MovieBoxApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.process_engine_events();
        self.images.poll(ctx);
        self.state.clear_expired_toast();
        if self.last_sync.elapsed() >= SYNC_EVERY {
            self.last_sync = Instant::now();
            self.engine.send(EngineCommand::SyncProgress);
        }
        ctx.request_repaint_after(SYNC_EVERY);

        let pointer_active = ctx.input(|i| {
            i.pointer.primary_clicked()
                || i.pointer.secondary_clicked()
                || i.pointer.delta().length_sq() > 4.0
        });
        if pointer_active {
            self.state.keyboard_nav = false;
        }

        self.tick_embedded(ctx);
        if self.embed.is_some() {
            self.handle_embedded_keys(ctx);
        } else {
            let kb_intent = self.handle_keyboard(ctx);
            if !matches!(kb_intent, UiIntent::None) {
                self.apply_intent(ctx, kb_intent);
            }
        }

        let mut ui_intent = UiIntent::None;

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(theme::BG_BLACK))
            .show(ctx, |ui| {
                if self.embed.is_some() {
                    self.render_embedded(ui);
                    return;
                }
                let avail = ui.available_rect_before_wrap();
                let canvas = Canvas::fit(avail);

                // Screens sit to the right of the navigation rail; overlays cover both.
                let mut content = avail;
                content.min.x += crate::ui::topbar::RAIL_W;
                let page = Canvas::fit(content);

                // Keep wheel input for the overlay, not the screen behind it.
                let overlay = self.state.menu.open || self.state.modals.active != ActiveModal::None;
                let held_scroll = if overlay {
                    ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta))
                } else {
                    egui::Vec2::ZERO
                };

                // Base screen. Each screen clips itself to the page beside the rail.
                let full_clip = ui.clip_rect();
                let screen_intent = match self.state.screen {
                    Screen::Home => {
                        crate::ui::home::render(ui, &page, &mut self.state, &mut self.images)
                    }
                    Screen::Details => {
                        crate::ui::details::render(ui, &page, &mut self.state, &mut self.images)
                    }
                    Screen::LiveTv => {
                        crate::ui::livetv::render(ui, &page, &mut self.state, &mut self.images)
                    }
                };
                ui.set_clip_rect(full_clip);
                if !matches!(screen_intent, UiIntent::None) {
                    ui_intent = screen_intent;
                }

                ui.input_mut(|i| i.smooth_scroll_delta += held_scroll);

                // Quick Menu overlay
                if self.state.menu.open {
                    let menu_intent = crate::ui::menu::render(ui, &canvas, &mut self.state);
                    if !matches!(menu_intent, UiIntent::None) {
                        ui_intent = menu_intent;
                    }
                }

                // Modal overlay
                if self.state.modals.active != ActiveModal::None {
                    let modal_intent = crate::ui::modals::render(ui, &canvas, &mut self.state);
                    if !matches!(modal_intent, UiIntent::None) {
                        ui_intent = modal_intent;
                    }
                }

                // Toast notification banner (bottom-right, fluid desktop coordinates)
                if let Some(toast) = &self.state.toast {
                    let toast_w = (canvas.width() - 48.0).clamp(240.0, 420.0);
                    // Wrap long errors instead of cutting them off after one line.
                    let mut job = egui::text::LayoutJob::simple(
                        toast.message.clone(),
                        theme::font_medium(13.0),
                        theme::ON_SURFACE,
                        toast_w - 32.0,
                    );
                    job.wrap.max_rows = 3;
                    let galley = ui.painter().layout_job(job);
                    let toast_h = galley.size().y + 24.0;
                    let toast_rect = egui::Rect::from_min_size(
                        egui::Pos2::new(
                            canvas.bounds.max.x - toast_w - 24.0,
                            canvas.bounds.max.y - toast_h - 40.0,
                        ),
                        egui::Vec2::new(toast_w, toast_h),
                    );
                    canvas.draw_panel(
                        ui.painter(),
                        toast_rect,
                        theme::RADIUS_CARD,
                        theme::SURFACE_CONTAINER_HIGHEST,
                        Some((1.0, theme::PRIMARY)),
                    );
                    ui.painter().galley(
                        toast_rect.min + egui::Vec2::new(16.0, 12.0),
                        galley,
                        theme::ON_SURFACE,
                    );
                    ctx.request_repaint_after(std::time::Duration::from_millis(250));
                }
            });

        if !matches!(ui_intent, UiIntent::None) {
            self.apply_intent(ctx, ui_intent);
        }
    }
}

/// Action for the focused Play / Favorite / Download / Player button.
fn details_button_intent(ds: &DetailsState) -> UiIntent {
    match ds.button_index {
        0 => ds
            .selected_release()
            .cloned()
            .map(UiIntent::PlayRelease)
            .unwrap_or(UiIntent::None),
        1 => UiIntent::ToggleFavoriteCurrent,
        2 => ds
            .selected_release()
            .cloned()
            .map(UiIntent::DownloadRelease)
            .unwrap_or(UiIntent::None),
        3 => UiIntent::OpenModal(ActiveModal::PlayerPicker),
        _ => UiIntent::None,
    }
}

/// Cycles the Source / Quality / Language filter at `index` to its next value.
fn details_filter_intent(ds: &DetailsState, index: usize) -> UiIntent {
    let (kind, current) = match index {
        0 => (FilterKind::Source, &ds.filter.source),
        1 => (FilterKind::Quality, &ds.filter.quality),
        _ => (FilterKind::Language, &ds.filter.language),
    };
    let options = ds.filter_options(kind);
    if options.is_empty() {
        return UiIntent::None;
    }
    let pos = options
        .iter()
        .position(|(v, _, _)| v == current)
        .unwrap_or(0);
    UiIntent::SetStreamFilter(kind, options[(pos + 1) % options.len()].0.clone())
}
