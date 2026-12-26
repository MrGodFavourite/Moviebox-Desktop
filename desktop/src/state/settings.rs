//! Settings, Addons, Player Picker, DoH, Download Folder, Backup, Updater, and Diagnostics modal state.

use moviebox_tui::providers::addons::models::InstalledAddon;
use moviebox_tui::providers::models::Release;

use crate::livetv::models::LiveChannel;
use crate::platform::StorageChoice;
use crate::services::updater::ReleaseInfo;

#[derive(Debug, Clone)]
pub enum PendingPlayback {
    Release(Release),
    LiveChannel(LiveChannel),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActiveModal {
    #[default]
    None,
    Settings,
    Addons,
    PlayerPicker,
    AskPlayer,
    DownloadFolder,
    DohSettings,
    History,
    BrowsePresets,
    Diagnostics,
    UpdatePrompt,
}

#[derive(Debug, Clone)]
pub struct AddonServerInfo {
    pub url: String,
    pub token_preview: String,
}

#[derive(Debug, Clone, Default)]
pub struct ModalsState {
    pub active: ActiveModal,
    /// Destructive action waiting for a second click.
    pub pending_confirm: Option<(&'static str, std::time::Instant)>,
    // Addons
    pub addons: Vec<InstalledAddon>,
    pub new_addon_url: String,
    pub addon_server: Option<AddonServerInfo>,
    // Player picker
    pub selected_player: String,
    pub custom_player_cmd: String,
    pub detected_players: Vec<(String, String)>,
    pub pending_playback: Option<PendingPlayback>,
    // Download folder
    pub storage_choices: Vec<StorageChoice>,
    pub custom_download_dir: String,
    // DoH
    pub doh_provider: String,
    pub doh_custom_url: String,
    pub doh_benchmark: Vec<(String, Option<u128>)>,
    pub doh_benchmarking: bool,
    // Diagnostics & Self-test
    pub diagnostics_lines: Vec<String>,
    pub running_diagnostics: bool,
    // Updater
    pub pending_update: Option<ReleaseInfo>,
    pub update_status: Option<String>,
}
