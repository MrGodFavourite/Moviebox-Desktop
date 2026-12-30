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
    CancelDownload,
    // Live TV actions
    SelectLiveTvCountry(String, String, String),
    PlayLiveChannel(LiveChannel),
    ToggleLiveFavorite(LiveChannel),
    // Settings / Addons / Services actions
    SavePlayerChoice(String, String),
    ConfirmAskPlayer(String),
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
    RemoveHistory(ProviderKind, String),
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
    pub download_status: Option<String>,
    /// True only while navigating with keyboard arrows/keys; cleared on mouse move/click.
    pub keyboard_nav: bool,
}

impl AppState {
    pub fn new(config: Config, prefs: DesktopPrefs) -> Self {
        let active_provider = config.active_provider;
        let mut state = Self {
            screen: Screen::Home,
            previous_screen: Screen::Home,
            config,
            prefs,
            active_provider,
            home: HomeState::default(),
            details: None,
            menu: QuickMenuState::default(),
            livetv: LiveTvState::default(),
            modals: ModalsState::default(),
            history_items: Vec::new(),
            toast: None,
            is_fullscreen: false,
            search_active_query: None,
            download_status: None,
            keyboard_nav: false,
        };
        state.apply_prefs();
        state
    }

    /// Copies saved preferences into the Live TV and modal state.
    pub fn apply_prefs(&mut self) {
        self.home.hide_history = self.prefs.get_bool("hide_continue_watching", false);
        let prefs = &self.prefs;
        let non_empty = |v: &str, fallback: &str| {
            if v.trim().is_empty() {
                fallback.to_string()
            } else {
                v.to_string()
            }
        };
        self.livetv.country_code =
            non_empty(prefs.livetv_country_code(), &self.livetv.country_code);
        self.livetv.country_name =
            non_empty(prefs.livetv_country_name(), &self.livetv.country_name);
        self.livetv.country_flag =
            non_empty(prefs.livetv_country_flag(), &self.livetv.country_flag);
        let default_player = match moviebox_tui::player::detect().first() {
            Some(moviebox_tui::player::PlayerKind::Mpv) => "mpv",
            Some(moviebox_tui::player::PlayerKind::Vlc) => "vlc",
            _ => "auto",
        };
        self.modals.selected_player = non_empty(prefs.player_id(), default_player);
        self.modals.custom_player_cmd = prefs.custom_player_cmd().to_string();
        self.modals.custom_download_dir = prefs.download_dir().to_string();
        self.modals.doh_provider = non_empty(prefs.doh_provider(), "cloudflare");
        self.modals.doh_custom_url = prefs.doh_custom_url().to_string();
        crate::livetv::doh::set_active(&self.modals.doh_provider, &self.modals.doh_custom_url);
        moviebox_tui::net::set_runtime_doh_config(
            &self.modals.doh_provider,
            &self.modals.doh_custom_url,
        );
    }

    /// Drops settings edited in a dialog but never saved, so the UI shows what is in use.
    pub fn revert_modal_drafts(&mut self) {
        let saved_player = self.prefs.player_id().to_string();
        self.modals.selected_player = if saved_player.trim().is_empty() {
            match moviebox_tui::player::detect().first() {
                Some(moviebox_tui::player::PlayerKind::Mpv) => "mpv",
                Some(moviebox_tui::player::PlayerKind::Vlc) => "vlc",
                _ => "auto",
            }
            .to_string()
        } else {
            saved_player
        };
        self.modals.custom_player_cmd = self.prefs.custom_player_cmd().to_string();
        self.modals.custom_download_dir = self.prefs.download_dir().to_string();
        let doh = self.prefs.doh_provider();
        self.modals.doh_provider = if doh.trim().is_empty() {
            "cloudflare".to_string()
        } else {
            doh.to_string()
        };
        self.modals.doh_custom_url = self.prefs.doh_custom_url().to_string();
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
        if self.config.anifam_enabled {
            out.push(ProviderKind::AniFam);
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
