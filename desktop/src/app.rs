//! Top-level eframe::App orchestrator.
//! Connects UI state, async EngineBridge, background ImageCache, keyboard/mouse input,
//! and all screen/overlay renderers (Home, Details, Quick Menu, Live TV, Modals).

use eframe::egui;
use egui::{Key, Modifiers, ViewportCommand};
use moviebox_tui::providers::models::{MediaDetails, MediaType, ProviderKind, ProviderMediaId};

use crate::engine::{EngineBridge, EngineCommand, EngineEvent};
use crate::media::images::ImageCache;
use crate::prefs::DesktopPrefs;
use crate::state::details::DetailsState;
use crate::state::home::{HomeCard, HomeRow, TOP_FAVORITES, TOP_LIVE_TV, TOP_PROVIDER, TOP_SETTINGS};
use crate::state::menu::MenuItem;
use crate::state::settings::{ActiveModal, AddonServerInfo};
use crate::state::{AppState, Screen, UiIntent};
use crate::ui::canvas::Canvas;
use crate::ui::theme;

#[derive(Debug, Clone, Copy, Default)]
pub struct LaunchOptions {
    pub start_livetv: bool,
    pub start_menu: bool,
}

pub struct MovieBoxApp {
    state: AppState,
    engine: EngineBridge,
    images: ImageCache,
    livetv_initialized: bool,
}

impl MovieBoxApp {
    pub fn new(cc: &eframe::CreationContext<'_>, opts: LaunchOptions) -> Self {
        theme::install_theme(&cc.egui_ctx);

        let config = moviebox_tui::config::load();
        let prefs = DesktopPrefs::load();
        let mut state = AppState::new(config, prefs);
        let engine = EngineBridge::start(cc.egui_ctx.clone());
        let images = ImageCache::new(cc.egui_ctx.clone());

        state.home.loading = true;
        engine.send(EngineCommand::LoadInitial {
            provider: state.active_provider,
        });
        engine.send(EngineCommand::LoadStorageAndPlayers);
        engine.send(EngineCommand::LoadAddons);

        let mut livetv_initialized = false;
        if opts.start_livetv {
            state.screen = Screen::LiveTv;
            state.livetv.loading = true;
            livetv_initialized = true;
            engine.send(EngineCommand::InitLiveTv {
                saved_code: state.livetv.country_code.clone(),
                manually_set: state.prefs.livetv_user_manually_set,
            });
        } else if opts.start_menu {
            state.menu.open_for_search("");
        }

        Self {
            state,
            engine,
            images,
            livetv_initialized,
        }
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
                    self.state.home.rebuild_rows();
                }
                EngineEvent::HomeLoaded { provider, cards } => {
                    if provider == self.state.active_provider {
                        self.state.search_active_query = None;
                        self.state.home.trending = cards;
                        self.state.home.loading = false;
                        self.state.home.error = None;
                        self.state.home.rebuild_rows();
                    }
                }
                EngineEvent::HomeFailed { provider, error } => {
                    if provider == self.state.active_provider {
                        self.state.home.loading = false;
                        self.state.home.error = Some(error);
                        self.state.home.rebuild_rows();
                    }
                }
                EngineEvent::SearchLoaded {
                    provider,
                    query,
                    cards,
                } => {
                    self.state.active_provider = provider;
                    self.state.search_active_query = Some(query.clone());
                    self.state.home.loading = false;
                    self.state.home.error = None;
                    self.state.home.rows = vec![HomeRow {
                        title: format!("Search: \"{query}\" ({})", cards.len()),
                        cards,
                    }];
                    self.state.home.focused_row = 0;
                    self.state.home.focused_col = 0;
                    self.state.home.row_scroll_x = vec![0.0];
                    self.state.screen = Screen::Home;
                }
                EngineEvent::SearchFailed { error } => {
                    self.state.home.loading = false;
                    self.state.show_toast(error);
                }
                EngineEvent::SuggestionsLoaded(list) => {
                    self.state.menu.suggestions = list;
                }
                EngineEvent::DetailsLoaded {
                    details,
                    is_favorite,
                } => {
                    if let Some(ds) = self.state.details.as_mut() {
                        ds.details = details;
                        ds.is_favorite = is_favorite;
                        ds.loading_details = false;
                        ds.clamp_indices();
                    } else {
                        let mut ds = DetailsState::new(details, is_favorite);
                        ds.loading_details = false;
                        self.state.details = Some(ds);
                    }
                }
                EngineEvent::DetailsFailed { error } => {
                    if let Some(ds) = self.state.details.as_mut() {
                        ds.loading_details = false;
                        ds.loading_streams = false;
                        ds.error = Some(error.clone());
                    }
                    self.state.show_toast(error);
                }
                EngineEvent::StreamsLoaded { streams, subtitles } => {
                    if let Some(ds) = self.state.details.as_mut() {
                        ds.streams = streams;
                        ds.subtitles = subtitles;
                        ds.loading_streams = false;
                        ds.error = None;
                        ds.clamp_indices();
                    }
                }
                EngineEvent::StreamsFailed { error } => {
                    if let Some(ds) = self.state.details.as_mut() {
                        ds.loading_streams = false;
                        ds.error = Some(error.clone());
                    }
                    self.state.show_toast(error);
                }
                EngineEvent::PlaybackResult(res) => {
                    if let Some(ds) = self.state.details.as_mut() {
                        ds.resolving_playback = false;
                    }
                    match res {
                        Ok(msg) => self.state.show_toast(msg),
                        Err(err) => self.state.show_toast(err),
                    }
                }
                EngineEvent::DownloadProgress(msg) => {
                    if let Some(ds) = self.state.details.as_mut() {
                        ds.download_status = Some(msg);
                    }
                }
                EngineEvent::DownloadFinished(res) => {
                    if let Some(ds) = self.state.details.as_mut() {
                        ds.download_status = None;
                    }
                    match res {
                        Ok(path) => self
                            .state
                            .show_toast(format!("Download complete: {}", path.display())),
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
                EngineEvent::AddonsLoaded(addons) => {
                    self.state.modals.addons = addons;
                }
                EngineEvent::AddonWebServerStarted { url, token_preview } => {
                    self.state.modals.addon_server = Some(AddonServerInfo { url, token_preview });
                }
                EngineEvent::AddonWebServerStopped => {
                    self.state.modals.addon_server = None;
                }
                EngineEvent::LiveTvInitialized {
                    countries,
                    favorites,
                    detected_country,
                } => {
                    self.state.livetv.countries = countries;
                    self.state.livetv.favorite_keys = favorites;
                    if let Some(c) = detected_country {
                        self.state.livetv.country_code = c.code.clone();
                        self.state.livetv.country_name = c.name.clone();
                        self.state.livetv.country_flag = c.flag.clone();
                    }
                }
                EngineEvent::LiveChannelsLoaded {
                    country_code,
                    channels,
                } => {
                    self.state.livetv.country_code = country_code;
                    self.state.livetv.channels = channels;
                    self.state.livetv.loading = false;
                    self.state.livetv.error = None;
                    self.state.livetv.clamp_focus();
                }
                EngineEvent::LiveChannelsFailed { error } => {
                    self.state.livetv.loading = false;
                    self.state.livetv.error = Some(error);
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
                } else if self.state.screen != Screen::Home {
                    intent = UiIntent::Back;
                }
                return;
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
                } else if self.state.screen != Screen::Home {
                    intent = UiIntent::Back;
                }
                return;
            }

            if i.key_pressed(Key::M) || i.key_pressed(Key::Slash) {
                if self.state.modals.active == ActiveModal::None {
                    if self.state.menu.open {
                        intent = UiIntent::CloseQuickMenu;
                    } else {
                        intent = UiIntent::OpenQuickMenu;
                    }
                    return;
                }
            }

            // If Quick Menu is open, arrows navigate side items
            if self.state.menu.open {
                if i.key_pressed(Key::ArrowDown) {
                    self.state.menu.selected_side =
                        (self.state.menu.selected_side + 1) % MenuItem::ALL.len();
                } else if i.key_pressed(Key::ArrowUp) {
                    self.state.menu.selected_side = if self.state.menu.selected_side == 0 {
                        MenuItem::ALL.len() - 1
                    } else {
                        self.state.menu.selected_side - 1
                    };
                } else if i.key_pressed(Key::Enter) {
                    if let Some(&item) = MenuItem::ALL.get(self.state.menu.selected_side) {
                        intent = UiIntent::SelectMenuItem(item);
                    }
                }
                return;
            }

            if self.state.modals.active != ActiveModal::None {
                return;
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
                        if self.state.home.in_top_bar {
                            intent = match self.state.home.top_bar_index {
                                TOP_PROVIDER => {
                                    UiIntent::SwitchProvider(self.state.next_provider())
                                }
                                TOP_LIVE_TV => UiIntent::OpenLiveTv,
                                TOP_FAVORITES => UiIntent::OpenFavorites,
                                TOP_SETTINGS => UiIntent::OpenModal(ActiveModal::Settings),
                                _ => UiIntent::None,
                            };
                        } else if let Some(card) = self.state.home.focused_card().cloned() {
                            intent = UiIntent::OpenCard(card);
                        }
                    } else if i.key_pressed(Key::F5) {
                        intent = UiIntent::ReloadHome;
                    }
                }
                Screen::Details => {
                    if let Some(ds) = self.state.details.as_mut() {
                        let vis_len = ds.filtered_stream_indices().len();
                        if i.key_pressed(Key::ArrowDown) && vis_len > 0 {
                            ds.stream_index = (ds.stream_index + 1).min(vis_len - 1);
                        } else if i.key_pressed(Key::ArrowUp) && ds.stream_index > 0 {
                            ds.stream_index -= 1;
                        } else if i.key_pressed(Key::Enter) {
                            if let Some(rel) = ds.selected_release().cloned() {
                                intent = UiIntent::PlayRelease(rel);
                            }
                        }
                    }
                }
                Screen::LiveTv => {
                    if self.state.livetv.show_country_modal {
                        return;
                    }
                    if i.key_pressed(Key::ArrowLeft) {
                        self.state.livetv.move_grid(-1);
                    } else if i.key_pressed(Key::ArrowRight) {
                        self.state.livetv.move_grid(1);
                    } else if i.key_pressed(Key::ArrowUp) {
                        self.state.livetv.move_grid(-5);
                    } else if i.key_pressed(Key::ArrowDown) {
                        self.state.livetv.move_grid(5);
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
                    self.state.home.rebuild_rows();
                }
            }
            UiIntent::ReloadHome => {
                self.state.home.loading = true;
                self.state.home.error = None;
                self.engine.send(EngineCommand::LoadHome {
                    provider: self.state.active_provider,
                });
            }
            UiIntent::SwitchProvider(next) => {
                self.state.active_provider = next;
                self.state.config.active_provider = next;
                self.state.home.loading = true;
                self.state.home.error = None;
                self.engine
                    .send(EngineCommand::SaveConfig(self.state.config.clone()));
                self.engine.send(EngineCommand::LoadHome { provider: next });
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
                if q.trim().len() >= 2 {
                    self.engine.send(EngineCommand::Suggest {
                        query: q.trim().to_string(),
                    });
                } else {
                    self.state.menu.suggestions.clear();
                }
            }
            UiIntent::SubmitSearch(q) => {
                self.state.menu.close();
                self.state.modals.active = ActiveModal::None;
                self.state.home.loading = true;
                self.engine.send(EngineCommand::Search {
                    provider: self.state.active_provider,
                    query: q,
                });
            }
            UiIntent::BrowsePreset(query) => {
                self.state.menu.close();
                self.state.modals.active = ActiveModal::None;
                self.state.home.loading = true;
                self.engine.send(EngineCommand::Search {
                    provider: self.state.active_provider,
                    query,
                });
            }
            UiIntent::OpenLiveTv => {
                self.state.menu.close();
                self.state.modals.active = ActiveModal::None;
                self.state.screen = Screen::LiveTv;
                if !self.livetv_initialized {
                    self.livetv_initialized = true;
                    self.state.livetv.loading = true;
                    self.engine.send(EngineCommand::InitLiveTv {
                        saved_code: self.state.livetv.country_code.clone(),
                        manually_set: self.state.prefs.livetv_user_manually_set,
                    });
                }
            }
            UiIntent::OpenFavorites => {
                self.state.screen = Screen::Home;
                if let Some(pos) = self
                    .state
                    .home
                    .rows
                    .iter()
                    .position(|r| r.title == "Favorites")
                {
                    self.state.home.in_top_bar = false;
                    self.state.home.focused_row = pos;
                    self.state.home.focused_col = 0;
                } else {
                    self.state
                        .show_toast("No Favorites yet — open any title and click Favorite.");
                }
            }
            UiIntent::OpenModal(modal) => {
                self.state.menu.close();
                self.state.modals.active = modal;
                if modal == ActiveModal::Addons {
                    self.engine.send(EngineCommand::LoadAddons);
                } else if matches!(modal, ActiveModal::PlayerPicker | ActiveModal::DownloadFolder) {
                    self.engine.send(EngineCommand::LoadStorageAndPlayers);
                }
            }
            UiIntent::CloseModal => {
                if self.state.modals.active == ActiveModal::Addons
                    && self.state.modals.addon_server.is_some()
                {
                    self.engine.send(EngineCommand::StopAddonWebServer);
                }
                self.state.modals.active = ActiveModal::None;
            }
            UiIntent::ToggleFullscreen => {
                self.state.is_fullscreen = !self.state.is_fullscreen;
                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.state.is_fullscreen));
            }
            UiIntent::SelectSeason(idx) => {
                if let Some(ds) = self.state.details.as_mut() {
                    ds.season_index = idx;
                    ds.episode_index = 0;
                    ds.loading_streams = true;
                    ds.clamp_indices();
                    let details = ds.details.clone();
                    let sid = ds.active_subject_id().to_string();
                    let s = ds.current_season_number();
                    let e = ds.current_episode_number();
                    self.engine.send(EngineCommand::FetchStreams {
                        details,
                        subject_id: sid,
                        season: s,
                        episode: e,
                    });
                }
            }
            UiIntent::SelectEpisode(idx) => {
                if let Some(ds) = self.state.details.as_mut() {
                    ds.episode_index = idx;
                    ds.loading_streams = true;
                    ds.clamp_indices();
                    let details = ds.details.clone();
                    let sid = ds.active_subject_id().to_string();
                    let s = ds.current_season_number();
                    let e = ds.current_episode_number();
                    self.engine.send(EngineCommand::FetchStreams {
                        details,
                        subject_id: sid,
                        season: s,
                        episode: e,
                    });
                }
            }
            UiIntent::SelectLanguage(idx) => {
                if let Some(ds) = self.state.details.as_mut() {
                    ds.language_index = idx;
                    ds.loading_streams = true;
                    ds.clamp_indices();
                    let details = ds.details.clone();
                    let sid = ds.active_subject_id().to_string();
                    let s = ds.current_season_number();
                    let e = ds.current_episode_number();
                    self.engine.send(EngineCommand::FetchStreams {
                        details,
                        subject_id: sid,
                        season: s,
                        episode: e,
                    });
                }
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
                if let Some(ds) = self.state.details.as_mut() {
                    ds.resolving_playback = true;
                    let details = ds.details.clone();
                    let subs = ds.subtitles.clone();
                    let s = ds.current_season_number();
                    let e = ds.current_episode_number();
                    self.state.show_toast("Resolving stream & starting player...");
                    self.engine.send(EngineCommand::PlayRelease {
                        details,
                        release,
                        subtitles: subs,
                        season: s,
                        episode: e,
                        prefs: self.state.prefs.clone(),
                    });
                }
            }
            UiIntent::DownloadRelease(release) => {
                if let Some(ds) = self.state.details.as_mut() {
                    let details = ds.details.clone();
                    let s = ds.current_season_number();
                    let e = ds.current_episode_number();
                    ds.download_status = Some("Starting download...".into());
                    self.engine.send(EngineCommand::DownloadRelease {
                        details,
                        release,
                        season: s,
                        episode: e,
                        custom_dir: self.state.prefs.download_dir.clone(),
                    });
                }
            }
            UiIntent::SelectLiveTvCountry(code, name, flag) => {
                self.state.livetv.country_code = code.clone();
                self.state.livetv.country_name = name.clone();
                self.state.livetv.country_flag = flag.clone();
                self.state.livetv.selected_category = "All".to_string();
                self.state.livetv.focused_index = 0;
                self.state.livetv.loading = true;

                self.state.prefs.livetv_country_code = code.clone();
                self.state.prefs.livetv_country_name = name;
                self.state.prefs.livetv_country_flag = flag;
                self.state.prefs.livetv_user_manually_set = true;
                self.engine
                    .send(EngineCommand::SavePrefs(self.state.prefs.clone()));
                self.engine
                    .send(EngineCommand::FetchLiveChannels { country_code: code });
            }
            UiIntent::PlayLiveChannel(channel) => {
                self.state
                    .show_toast(format!("Starting {}...", channel.name));
                self.engine.send(EngineCommand::PlayLiveChannel {
                    channel,
                    prefs: self.state.prefs.clone(),
                });
            }
            UiIntent::ToggleLiveFavorite(ch) => {
                let key = ch.identity_key();
                if self.state.livetv.favorite_keys.contains(&key) {
                    self.state.livetv.favorite_keys.remove(&key);
                } else {
                    self.state.livetv.favorite_keys.insert(key);
                }
                self.engine.send(EngineCommand::SaveLiveFavorites(
                    self.state.livetv.favorite_keys.clone(),
                ));
            }
            UiIntent::RefreshLiveChannels => {
                self.state.livetv.loading = true;
                self.engine.send(EngineCommand::FetchLiveChannels {
                    country_code: self.state.livetv.country_code.clone(),
                });
            }
            UiIntent::SavePlayerChoice(player_id, custom_cmd) => {
                self.state.prefs.player_id = player_id;
                self.state.prefs.custom_player_cmd = custom_cmd;
                self.engine
                    .send(EngineCommand::SavePrefs(self.state.prefs.clone()));
                self.state.modals.active = ActiveModal::None;
                self.state.show_toast("Player preference saved.");
            }
            UiIntent::SaveDownloadDir(dir) => {
                self.state.prefs.download_dir = dir;
                self.engine
                    .send(EngineCommand::SavePrefs(self.state.prefs.clone()));
                self.state.modals.active = ActiveModal::None;
                self.state.show_toast("Download folder saved.");
            }
            UiIntent::OpenDownloadFolder => {
                let custom = if self.state.prefs.download_dir.trim().is_empty() {
                    None
                } else {
                    Some(std::path::PathBuf::from(self.state.prefs.download_dir.trim()))
                };
                let dir = moviebox_tui::service::resolve_download_dir(custom.as_deref());
                let _ = std::fs::create_dir_all(&dir);
                if let Err(e) = crate::platform::open_path(&dir) {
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
                self.state.prefs.doh_provider = provider;
                self.state.prefs.doh_custom_url = custom_url;
                self.engine
                    .send(EngineCommand::SavePrefs(self.state.prefs.clone()));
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
                    repo: self.state.prefs.update_repo.clone(),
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
            UiIntent::OpenHistoryItem(item) => {
                self.state.modals.active = ActiveModal::None;
                let provider = ProviderKind::parse(&item.provider).unwrap_or(ProviderKind::MovieBox);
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
                self.engine
                    .send(EngineCommand::SaveConfig(self.state.config.clone()));
            }
        }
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
        self.state.previous_screen = self.state.screen;
        self.state.details = Some(DetailsState::new(placeholder, false));
        self.state.screen = Screen::Details;
        self.engine.send(EngineCommand::FetchDetails {
            provider: card.provider,
            subject_id: card.id,
            season: card.season,
            episode: card.episode.max(1),
        });
    }
}

impl eframe::App for MovieBoxApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.process_engine_events();
        self.images.poll_decoded(ctx);
        self.state.clear_expired_toast();

        let kb_intent = self.handle_keyboard(ctx);
        if !matches!(kb_intent, UiIntent::None) {
            self.apply_intent(ctx, kb_intent);
        }

        let mut ui_intent = UiIntent::None;

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(theme::BG_BLACK))
            .show(ctx, |ui| {
                let avail = ui.available_rect_before_wrap();
                let canvas = Canvas::fit(avail);

                // Base screen
                let screen_intent = match self.state.screen {
                    Screen::Home => crate::ui::home::render(ui, &canvas, &mut self.state, &self.images),
                    Screen::Details => {
                        crate::ui::details::render(ui, &canvas, &mut self.state, &self.images)
                    }
                    Screen::LiveTv => {
                        crate::ui::livetv::render(ui, &canvas, &mut self.state, &self.images)
                    }
                };
                if !matches!(screen_intent, UiIntent::None) {
                    ui_intent = screen_intent;
                }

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

                // Toast notification banner (bottom-right)
                if let Some(toast) = &self.state.toast {
                    let toast_rect = canvas.rect(1700.0, 1280.0, 810.0, 68.0);
                    canvas.draw_panel(
                        ui.painter(),
                        toast_rect,
                        16.0,
                        theme::PANEL,
                        Some((2.0, theme::FOCUS_CYAN)),
                    );
                    canvas.draw_text_ellipsis(
                        ui.painter(),
                        toast_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        &toast.message,
                        theme::font_medium(canvas.s(24.0)),
                        theme::TEXT_WHITE,
                        760.0,
                    );
                    ctx.request_repaint_after(std::time::Duration::from_millis(250));
                }
            });

        if !matches!(ui_intent, UiIntent::None) {
            self.apply_intent(ctx, ui_intent);
        }
    }
}
