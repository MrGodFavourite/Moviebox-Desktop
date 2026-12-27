//! Drawing layer: fluid desktop canvas, theme tokens, vector icons, shared top navigation bar,
//! and screens.

pub mod canvas;
pub mod details;
pub mod home;
pub mod icons;
pub mod livetv;
pub mod menu;
pub mod modals;
pub mod theme;
pub mod topbar;

/// Display name for the saved player id; `None` means "ask every time".
pub fn player_label(raw: &str) -> Option<String> {
    let raw = raw.trim();
    match raw.to_ascii_lowercase().as_str() {
        "ask" => None,
        "" | "auto" => Some("mpv".to_string()),
        "vlc" => Some("VLC".to_string()),
        "custom" => Some("custom player".to_string()),
        _ => Some(raw.to_string()),
    }
}
