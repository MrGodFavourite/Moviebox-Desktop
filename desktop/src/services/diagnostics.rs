//! Self-test and sanitized diagnostics export.

use std::path::PathBuf;

use moviebox_tui::service::MovieBoxService;

pub async fn run_self_test(service: &MovieBoxService) -> Vec<String> {
    let mut lines = Vec::new();
    lines.push(format!(
        "MovieBox Desktop v{} ({} / {})",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    ));

    if let Some(cfg_dir) = moviebox_tui::config::config_dir() {
        lines.push(format!("Config dir: {}", cfg_dir.display()));
    }
    if let Some(data_dir) = moviebox_tui::config::data_dir() {
        lines.push(format!("Data dir: {}", data_dir.display()));
    }

    let dl_dir = moviebox_tui::service::resolve_download_dir(None);
    let free = moviebox_tui::service::available_disk_bytes(&dl_dir)
        .map(crate::platform::format_bytes)
        .unwrap_or_else(|| "unknown".to_string());
    lines.push(format!(
        "Download dir: {} (free: {})",
        dl_dir.display(),
        free
    ));

    let players = moviebox_tui::player::detect();
    let player_labels: Vec<&str> = players.iter().map(|p| p.label()).collect();
    lines.push(format!(
        "Detected players: {}",
        if player_labels.is_empty() {
            "none".to_string()
        } else {
            player_labels.join(", ")
        }
    ));

    let prefs = crate::prefs::DesktopPrefs::load_default();
    let cfg = moviebox_tui::config::load();
    let addons = moviebox_tui::config::load_addons();
    let enabled_addons = addons.iter().filter(|a| a.enabled).count();
    lines.push(format!(
        "Configured player: {}",
        if prefs.player_id().trim().is_empty() {
            "auto"
        } else {
            prefs.player_id()
        }
    ));
    lines.push(format!(
        "Addons provider: {} ({} enabled / {} installed)",
        if cfg.addons_enabled {
            "enabled"
        } else {
            "disabled"
        },
        enabled_addons,
        addons.len()
    ));
    lines.push(format!(
        "DoH provider: {}",
        if prefs.doh_provider().trim().is_empty() {
            "cloudflare (default)"
        } else {
            prefs.doh_provider()
        }
    ));

    let report = service.client.run_self_test().await;
    lines.push(format!("MovieBox engine self-test: {report:?}"));

    lines
}

pub fn export_diagnostics(lines: &[String]) -> Result<PathBuf, String> {
    let dir = dirs::document_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(std::env::temp_dir);
    let path = dir.join("moviebox-diagnostics.txt");
    let body = lines.join("\n");
    moviebox_tui::cache::atomic_write_file(&path, body.as_bytes())
        .map_err(|e| format!("Failed to write diagnostics: {e}"))?;
    Ok(path)
}
