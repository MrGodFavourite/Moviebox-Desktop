use std::future::Future;

use tokio::sync::mpsc;

use crate::providers::models::RequestContext;
use crate::tui::{action::Action, state::AppState, theme::Theme};

mod addons;
mod download;
mod favorites;
mod keyboard;
mod mouse;
mod navigation;
mod playback;
mod requests;
mod run;
mod search;
mod system;
mod tv;

#[derive(Default)]
pub struct RequestTaskHandles {
    pub search: Option<tokio::task::JoinHandle<()>>,
    pub details: Option<tokio::task::JoinHandle<()>>,
    pub streams: Option<tokio::task::JoinHandle<()>>,
    pub suggest: Option<tokio::task::JoinHandle<()>>,
    pub homepage: Option<tokio::task::JoinHandle<()>>,
    pub download: Option<tokio::task::JoinHandle<()>>,
    pub stream_pool_init: Option<tokio::task::JoinHandle<()>>,
    pub episode_prefetch: Option<tokio::task::JoinHandle<()>>,
    pub playback_resolve: Option<tokio::task::JoinHandle<()>>,
}

impl RequestTaskHandles {
    pub fn cancel_search(&mut self) {
        if let Some(h) = self.search.take() {
            h.abort();
        }
    }

    pub fn cancel_details(&mut self) {
        if let Some(h) = self.details.take() {
            h.abort();
        }
    }

    pub fn cancel_streams(&mut self) {
        if let Some(h) = self.streams.take() {
            h.abort();
        }
    }

    pub fn cancel_suggest(&mut self) {
        if let Some(h) = self.suggest.take() {
            h.abort();
        }
    }

    pub fn cancel_homepage(&mut self) {
        if let Some(h) = self.homepage.take() {
            h.abort();
        }
    }
    pub fn cancel_download(&mut self) {
        if let Some(h) = self.download.take() {
            h.abort();
        }
    }

    pub fn cancel_stream_pool_init(&mut self) {
        if let Some(h) = self.stream_pool_init.take() {
            h.abort();
        }
    }

    pub fn cancel_episode_prefetch(&mut self) {
        if let Some(h) = self.episode_prefetch.take() {
            h.abort();
        }
    }

    pub fn cancel_playback_resolve(&mut self) {
        if let Some(h) = self.playback_resolve.take() {
            h.abort();
        }
    }

    pub fn spawn_search<F>(&mut self, future: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        self.cancel_search();
        self.search = Some(tokio::spawn(future));
    }

    pub fn spawn_details<F>(&mut self, future: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        self.cancel_details();
        self.details = Some(tokio::spawn(future));
    }

    pub fn spawn_streams<F>(&mut self, future: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        self.cancel_streams();
        self.streams = Some(tokio::spawn(future));
    }

    pub fn spawn_suggest<F>(&mut self, future: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        self.cancel_suggest();
        self.suggest = Some(tokio::spawn(future));
    }

    pub fn spawn_homepage<F>(&mut self, future: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        self.cancel_homepage();
        self.homepage = Some(tokio::spawn(future));
    }

    pub fn spawn_download<F>(&mut self, future: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        self.cancel_download();
        self.download = Some(tokio::spawn(future));
    }

    pub fn spawn_stream_pool_init<F>(&mut self, future: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        self.cancel_stream_pool_init();
        self.stream_pool_init = Some(tokio::spawn(future));
    }

    pub fn spawn_episode_prefetch<F>(&mut self, future: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        self.cancel_episode_prefetch();
        self.episode_prefetch = Some(tokio::spawn(future));
    }

    pub fn spawn_playback_resolve<F>(&mut self, future: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        self.cancel_playback_resolve();
        self.playback_resolve = Some(tokio::spawn(future));
    }

    pub fn cancel_all(&mut self) {
        self.cancel_search();
        self.cancel_details();
        self.cancel_streams();
        self.cancel_suggest();
        self.cancel_homepage();
        self.cancel_download();
        self.cancel_stream_pool_init();
        self.cancel_episode_prefetch();
        self.cancel_playback_resolve();
    }
}

pub struct App {
    state: AppState,
    theme: Theme,
    service: std::sync::Arc<crate::service::MovieBoxService>,
    action_sender: mpsc::UnboundedSender<Action>,
    action_receiver: mpsc::UnboundedReceiver<Action>,
    request_tasks: RequestTaskHandles,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    pub(super) fn notify_android_text_input(&self) {
        if std::env::var("MOVIEBOX_PLAYER").as_deref() == Ok("android") {
            use std::io::Write;
            let mut out = std::io::stdout();
            let _ = out.write_all(b"\x07");
            let _ = out.flush();
        }
    }

    pub fn new() -> Self {
        let (action_sender, action_receiver) = mpsc::unbounded_channel();
        let mut state = AppState::default();

        let config = crate::tui::config::load();
        state.auto_update = config.auto_update;
        state.last_update_check = config.last_update_check;
        state.moviebox_enabled = config.moviebox_enabled;
        state.moviebox_region = config.moviebox_region;
        state.moviebox_extended_compat = config.moviebox_extended_compat;
        state.fourkhdhub_enabled = config.fourkhdhub_enabled;
        state.dramachi_enabled = config.dramachi_enabled;
        state.bdix_circleftp_enabled = config.bdix_circleftp_enabled;
        state.bdix_dhakaflix_enabled = config.bdix_dhakaflix_enabled;
        state.bdix_probed = config.bdix_probed;
        state.streaming_enabled = config.streaming_enabled;
        state.tv_enabled = config.tv_enabled;
        state.addons_enabled = config.addons_enabled;
        if !state.streaming_enabled && !state.tv_enabled {
            state.streaming_enabled = true;
        }
        let provider_was_sanitized = !state.provider_enabled(config.active_provider)
            && config.active_provider != crate::providers::models::ProviderKind::Addons;
        state.active_provider = if provider_was_sanitized {
            state
                .available_providers()
                .into_iter()
                .next()
                .unwrap_or(crate::providers::models::ProviderKind::MovieBox)
        } else {
            config.active_provider
        };

        match config.active_mode.as_str() {
            "tv" if state.tv_enabled => {
                state.set_mode(crate::tui::state::AppMode::Tv);
            }
            _ => {
                if state.streaming_enabled {
                    state.set_mode(crate::tui::state::AppMode::Streaming);
                } else if state.tv_enabled {
                    state.set_mode(crate::tui::state::AppMode::Tv);
                } else {
                    state.set_mode(crate::tui::state::AppMode::Streaming);
                }
            }
        }
        if !state.addons_enabled
            && state.active_provider == crate::providers::models::ProviderKind::Addons
        {
            state.active_provider = crate::providers::models::ProviderKind::MovieBox;
        }
        state.active_theme_kind = config.active_theme;
        state.default_player = config.default_player;
        state.vlc_path = config.vlc_path;
        state.mpv_path = config.mpv_path;
        state.iina_path = config.iina_path;
        state.download_dir = config.download_dir.map(std::path::PathBuf::from);
        state.installed_addons = crate::config::load_addons();

        let env_theme = std::env::var("MOVIEBOX_THEME")
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        let migrate_theme = std::env::var("MOVIEBOX_MIGRATE_THEME")
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        let default_theme = std::env::var("MOVIEBOX_DEFAULT_THEME")
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        let config_theme = if state.active_theme_kind.is_empty() {
            None
        } else {
            Some(state.active_theme_kind.clone())
        };
        let did_migrate_theme = migrate_theme.is_some() && env_theme.is_none();
        let theme = match env_theme.or(migrate_theme).or(config_theme).or(default_theme) {
            Some(explicit) => {
                state.theme_is_auto = false;
                let theme_kind = crate::tui::theme::ThemeKind::parse(&explicit);
                state.active_theme_kind = theme_kind.as_str().to_string();
                crate::tui::theme::Theme::from_kind(theme_kind)
            }
            None => {
                state.theme_is_auto = true;
                state.active_theme_kind.clear();
                crate::tui::theme::Theme::detect()
            }
        };

        let service = std::sync::Arc::new(crate::service::MovieBoxService::new());
        if service.fourk_client.is_none() {
            log::warn!("4KHDHub client unavailable; provider will be disabled");
        }

        let mut app = Self {
            theme,
            state,
            service,
            action_sender,
            action_receiver,
            request_tasks: RequestTaskHandles::default(),
        };
        if did_migrate_theme {
            app.persist_config();
        }
        if app.state.is_tv_mode {
            app.load_tv_playlists_from_config();
            app.reload_tv_playlists();
        }
        app.load_installed_addons_from_config();
        if provider_was_sanitized {
            app.persist_config();
        }
        app
    }

    pub fn state(&self) -> &AppState {
        &self.state
    }

    pub fn state_mut(&mut self) -> &mut AppState {
        &mut self.state
    }

    fn request_context(&self) -> RequestContext {
        RequestContext {
            provider: self.state.active_provider,
            generation: self.state.provider_generation,
        }
    }

    fn context_is_current(&self, context: RequestContext) -> bool {
        context.provider == self.state.active_provider
            && context.generation == self.state.provider_generation
    }

    fn details_context_is_current(&self, context: RequestContext, subject_id: &str) -> bool {
        context.generation == self.state.provider_generation
            && (context.provider == self.state.active_provider
                || context.provider == self.provider_for_subject(subject_id))
    }

    fn persist_config(&self) {
        let active_mode = match self.state.mode() {
            crate::tui::state::AppMode::Tv => "tv",
            crate::tui::state::AppMode::Streaming => "streaming",
        };
        let config = crate::tui::config::Config {
            auto_update: self.state.auto_update,
            last_update_check: self.state.last_update_check,
            active_mode: active_mode.to_string(),
            active_provider: self.state.active_provider,
            active_theme: self.state.active_theme_kind.clone(),
            moviebox_enabled: self.state.moviebox_enabled,
            moviebox_region: self.state.moviebox_region.clone(),
            moviebox_extended_compat: self.state.moviebox_extended_compat,
            fourkhdhub_enabled: self.state.fourkhdhub_enabled,
            dramachi_enabled: self.state.dramachi_enabled,
            bdix_circleftp_enabled: self.state.bdix_circleftp_enabled,
            bdix_dhakaflix_enabled: self.state.bdix_dhakaflix_enabled,
            bdix_probed: self.state.bdix_probed,
            streaming_enabled: self.state.streaming_enabled,
            tv_enabled: self.state.tv_enabled,
            addons_enabled: self.state.addons_enabled,
            default_player: self.state.default_player.clone(),
            download_dir: self
                .state
                .download_dir
                .as_ref()
                .map(|p| p.to_string_lossy().to_string()),
            vlc_path: self.state.vlc_path.clone(),
            mpv_path: self.state.mpv_path.clone(),
            iina_path: self.state.iina_path.clone(),
        };
        crate::tui::config::save(&config);
    }

    fn save_installed_addons(&self) {
        crate::config::save_addons(&self.state.installed_addons);
    }

    fn load_installed_addons_from_config(&mut self) {
        self.state.installed_addons = crate::config::load_addons();
    }

    pub(super) fn save_tv_playlists(&self) {
        let Some(path) = crate::config::tv_path() else {
            return;
        };
        let mut cfg = self.state.tv_config.clone();
        cfg.version = crate::providers::tv::TvConfig::CURRENT_VERSION;
        cfg.playlists = self.state.tv_playlists.clone();
        let Ok(json) = serde_json::to_string_pretty(&cfg) else {
            return;
        };
        tokio::task::spawn_blocking(move || {
            if let Some(app_dir) = path.parent()
                && std::fs::create_dir_all(app_dir).is_err()
            {
                return;
            }
            if let Err(error) = crate::cache::atomic_write_file(&path, json.as_bytes()) {
                log::warn!("failed to save tv playlists: {error}");
            }
        });
    }

    pub(super) fn load_tv_playlists_from_config(&mut self) {
        self.state.tv_playlists.clear();
        let Some(path) = crate::config::tv_path() else {
            let mut cfg = crate::providers::tv::TvConfig::default();
            cfg.ensure_default_seeded();
            self.state.tv_playlists = cfg.playlists.clone();
            self.state.tv_config = cfg;
            return;
        };
        let mut needs_save = false;
        let mut cfg = if path.exists() {
            match std::fs::read_to_string(&path) {
                Ok(content) => {
                    let was_legacy = content.trim_start().starts_with('[');
                    match crate::providers::tv::TvConfig::parse_or_migrate(&content) {
                        Ok(parsed) => {
                            if was_legacy {
                                needs_save = true;
                            }
                            parsed
                        }
                        Err(e) => {
                            let stamp = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap_or_default()
                                .as_secs();
                            let corrupt_path = path.with_extension(format!("corrupt.{stamp}"));
                            log::error!(
                                "failed to parse tv playlists from {} ({e}), rotating to {}",
                                crate::logging::sanitize_path(&path),
                                crate::logging::sanitize_path(&corrupt_path)
                            );
                            let _ = std::fs::rename(&path, corrupt_path);
                            needs_save = true;
                            crate::providers::tv::TvConfig::default()
                        }
                    }
                }
                Err(e) => {
                    log::warn!(
                        "failed to read tv playlists from {}: {e}",
                        crate::logging::sanitize_path(&path)
                    );
                    crate::providers::tv::TvConfig::default()
                }
            }
        } else {
            needs_save = true;
            crate::providers::tv::TvConfig::default()
        };

        if cfg.ensure_default_seeded() {
            needs_save = true;
        }
        self.state.tv_playlists = cfg.playlists.clone();
        self.state.tv_config = cfg;
        if needs_save {
            self.save_tv_playlists();
        }
    }

    pub(super) fn reload_tv_playlists(&mut self) {
        self.reload_tv_playlists_force(false);
    }

    pub(super) fn reload_tv_playlists_force(&mut self, force_refresh: bool) {
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return;
        };
        self.state.tv_generation = self.state.tv_generation.wrapping_add(1);
        let generation = self.state.tv_generation;
        let playlists = self.state.tv_playlists.clone();
        let sender = self.action_sender.clone();
        let run_health = self.state.tv_config.hide_dead_streams;
        handle.spawn(async move {
            let parser = crate::providers::tv::M3UParser::new();
            let futs = playlists.iter().map(|source| {
                let parser = &parser;
                let url = source.url.clone();
                let label = source.display_label();
                async move {
                    let res = parser
                        .fetch_playlist_with_options(&url, &label, force_refresh)
                        .await
                        .map_err(|e| e.to_string());
                    (url, res)
                }
            });
            let results = futures::future::join_all(futs).await;
            let mut all_channels = Vec::new();
            let mut failed = 0usize;
            for (source, res) in results {
                match res {
                    Ok(channels) => all_channels.extend(channels),
                    Err(error) => {
                        failed += 1;
                        let safe_source = crate::logging::sanitize_url(&source);
                        log::warn!("tv playlist failed ({safe_source}): {error}");
                    }
                }
            }
            let deduped = crate::providers::tv::deduplicate_channels(all_channels);
            let urls_for_health: Vec<String> = if run_health {
                deduped.iter().take(200).map(|c| c.stream_url.clone()).collect()
            } else {
                Vec::new()
            };
            sender
                .send(Action::TvChannelsLoaded(generation, deduped, failed))
                .ok();
            if !urls_for_health.is_empty() {
                let health = crate::providers::tv::health::check_streams_health(urls_for_health).await;
                sender
                    .send(Action::TvHealthCheckComplete(health.into_iter().collect()))
                    .ok();
            }
        });
    }

    pub(super) fn spawn_tv_countries_fetch(&self) {
        if self.state.tv_countries_loaded {
            return;
        }
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let sender = self.action_sender.clone();
        handle.spawn(async move {
            if let Ok(countries) = crate::providers::tv::presets::fetch_iptv_countries().await {
                if !countries.is_empty() {
                    sender.send(Action::TvCountriesLoaded(countries)).ok();
                }
            }
        });
    }

    fn tv_manager_activate(&mut self) {
        use crate::tui::state::{TvManagerRow, TvPresetPickerMode};
        let Some(row) = self
            .state
            .tv_manager_rows()
            .get(self.state.tv_manager_selected)
            .copied()
        else {
            return;
        };
        match row {
            TvManagerRow::Playlist(index) => {
                self.action_sender
                    .send(Action::TvPlaylistRemove(index))
                    .ok();
            }
            TvManagerRow::BrowseLanguages => {
                self.state.tv_preset_picker_mode = TvPresetPickerMode::Languages;
                self.state.tv_preset_selected = 0;
            }
            TvManagerRow::BrowseCountries => {
                self.state.tv_preset_picker_mode = TvPresetPickerMode::Countries;
                self.state.tv_preset_selected = 0;
                self.spawn_tv_countries_fetch();
            }
            TvManagerRow::RefreshAll => {
                self.state.tv_config_popup = false;
                self.action_sender.send(Action::TvForceRefreshPlaylists).ok();
            }
            TvManagerRow::ToggleHealthCheck => {
                self.state.tv_config.hide_dead_streams = !self.state.tv_config.hide_dead_streams;
                self.save_tv_playlists();
                let label = if self.state.tv_config.hide_dead_streams {
                    "Dead stream filter enabled. Checking streams in background..."
                } else {
                    "Dead stream filter disabled."
                };
                self.state.set_status_default(label);
                if self.state.tv_config.hide_dead_streams {
                    self.reload_tv_playlists_force(false);
                } else if self.state.is_tv_mode {
                    let q = if self.state.search_query.trim().is_empty() {
                        "/list".to_string()
                    } else {
                        self.state.search_query.trim().to_string()
                    };
                    let lq = q.to_lowercase();
                    self.apply_tv_search_results(&q, &lq);
                }
            }
            TvManagerRow::AddPlaylist => {
                self.action_sender.send(Action::TvInputToggle(false)).ok();
            }
        }
    }

    fn addon_manager_activate(&mut self) {
        use crate::tui::state::AddonManagerRow;
        let Some(row) = self
            .state
            .addon_manager_rows()
            .get(self.state.addon_manager_selected)
            .copied()
        else {
            return;
        };
        match row {
            AddonManagerRow::Addon(index) => {
                self.action_sender
                    .send(Action::AddonToggleEnabled(index))
                    .ok();
            }
            AddonManagerRow::AddUrl => {
                self.action_sender.send(Action::AddonInputToggle(true)).ok();
            }
        }
    }
}
