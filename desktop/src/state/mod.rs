//! Pure UI state layer (no network I/O, no egui painting).

pub mod details;
pub mod home;
pub mod livetv;
pub mod menu;
pub mod settings;

use std::time::{Duration, Instant};

use moviebox_tui::config::Config;
use moviebox_tui::history::WatchHistoryItem;
use moviebox_tui::providers::models::{ProviderKind, Release};

use crate::livetv::models::LiveChannel;
use crate::prefs::DesktopPrefs;
use crate::state::details::{DetailsState, FilterKind};
use crate::state::home::{HomeCard, HomeState};
use crate::state::livetv::LiveTvState;
use crate::state::menu::{MenuItem, QuickMenuState};
use crate::state::settings::{ActiveModal, ModalsState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Home,
    Details,
    LiveTv,
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub message: String,
    pub expires_at: Instant,
}

impl Toast {
    pub fn new(message: impl Into<String>, ttl: Duration) -> Self {
        Self {
            message: message.into(),
            expires_at: Instant::now() + ttl,
        }
    }

    pub fn is_expired(&self) -> bool {
        Instant::now() >= self.expires_at
    }
}

/// High-level actions emitted by keyboard/mouse interaction on the UI.
#[derive(Debug, Clone)]
pub enum UiIntent {
    None,
    Back,
    ReloadHome,
    SwitchProvider(ProviderKind),
    OpenCard(HomeCard),
    OpenQuickMenu,
    CloseQuickMenu,
    SelectMenuItem(MenuItem),
    SearchQueryChanged(String),
    SubmitSearch(String),
    BrowsePreset(String),
    OpenLiveTv,
    OpenFavorites,
    OpenModal(ActiveModal),
    CloseModal,
    ToggleFullscreen,
    // Details actions
    SelectSeason(usize),
    SelectEpisode(usize),
    SelectLanguage(usize),
    SetStreamFilter(FilterKind, Option<String>),
    ClearStreamFilters,
    ToggleFavoriteCurrent,
    PlayRelease(Release),
    DownloadRelease(Release),
    // Live TV actions
    SelectLiveTvCountry(String, String, String),
    PlayLiveChannel(LiveChannel),
    ToggleLiveFavorite(LiveChannel),
    RefreshLiveChannels,
    // Settings / Addons / Services actions
    SavePlayerChoice(String, String),
    SaveDownloadDir(String),
    OpenDownloadFolder,
    InstallAddonUrl(String),
    ToggleAddon(String),
    RemoveAddon(String),
    StartAddonWebServer,
    StopAddonWebServer,
    SaveDohSettings(String, String),
    RunDohBenchmark,
    BackupDataNow,
    RestoreDataNow,
    RunDiagnostics,
    ExportDiagnostics,
    CheckForUpdates,
    InstallPendingUpdate,
    ClearWatchHistory,
    OpenHistoryItem(WatchHistoryItem),
    SaveConfig,
}

pub struct AppState {
    pub screen: Screen,
    pub previous_screen: Screen,
    pub config: Config,
    pub prefs: DesktopPrefs,
    pub active_provider: ProviderKind,
    pub home: HomeState,
    pub details: Option<DetailsState>,
    pub menu: QuickMenuState,
    pub livetv: LiveTvState,
    pub modals: ModalsState,
    pub history_items: Vec<WatchHistoryItem>,
    pub toast: Option<Toast>,
    pub is_fullscreen: bool,
    pub search_active_query: Option<String>,
}

impl AppState {
    pub fn new(config: Config, prefs: DesktopPrefs) -> Self {
        let active_provider = config.active_provider;
        let mut livetv = LiveTvState::default();
        if !prefs.livetv_country_code.trim().is_empty() {
            livetv.country_code = prefs.livetv_country_code.clone();
        }
        if !prefs.livetv_country_name.trim().is_empty() {
            livetv.country_name = prefs.livetv_country_name.clone();
        }
        if !prefs.livetv_country_flag.trim().is_empty() {
            livetv.country_flag = prefs.livetv_country_flag.clone();
        }

        let mut modals = ModalsState::default();
        modals.selected_player = if prefs.player_id.trim().is_empty() {
            "mpv".to_string()
        } else {
            prefs.player_id.clone()
        };
        modals.custom_player_cmd = prefs.custom_player_cmd.clone();
        modals.custom_download_dir = prefs.download_dir.clone();
        modals.doh_provider = if prefs.doh_provider.trim().is_empty() {
            "system".to_string()
        } else {
            prefs.doh_provider.clone()
        };
        modals.doh_custom_url = prefs.doh_custom_url.clone();

        Self {
            screen: Screen::Home,
            previous_screen: Screen::Home,
            config,
            prefs,
            active_provider,
            home: HomeState::default(),
            details: None,
            menu: QuickMenuState::default(),
            livetv,
            modals,
            history_items: Vec::new(),
            toast: None,
            is_fullscreen: false,
            search_active_query: None,
        }
    }

    pub fn show_toast(&mut self, message: impl Into<String>) {
        self.toast = Some(Toast::new(message, Duration::from_secs(4)));
    }

    pub fn clear_expired_toast(&mut self) -> bool {
        if let Some(toast) = &self.toast {
            if toast.is_expired() {
                self.toast = None;
                return true;
            }
        }
        false
    }

    pub fn enabled_providers(&self) -> Vec<ProviderKind> {
        let mut out = Vec::new();
        if self.config.moviebox_enabled {
            out.push(ProviderKind::MovieBox);
        }
        if self.config.fourkhdhub_enabled {
            out.push(ProviderKind::FourKHdHub);
        }
        if self.config.dramachi_enabled {
            out.push(ProviderKind::Dramachi);
        }
        if self.config.mxplayer_enabled {
            out.push(ProviderKind::MxPlayer);
        }
        if self.config.addons_enabled {
            out.push(ProviderKind::Addons);
        }
        if self.config.bdix_circleftp_enabled {
            out.push(ProviderKind::BdixCircleFtp);
        }
        if self.config.bdix_dhakaflix_enabled {
            out.push(ProviderKind::BdixDhakaFlix);
        }
        if out.is_empty() {
            out.push(ProviderKind::MovieBox);
        }
        out
    }

    pub fn next_provider(&self) -> ProviderKind {
        let providers = self.enabled_providers();
        let idx = providers
            .iter()
            .position(|&p| p == self.active_provider)
            .unwrap_or(0);
        providers[(idx + 1) % providers.len()]
    }
}
