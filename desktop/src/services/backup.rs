//! Off-thread backup and restore of MovieBox user data to `~/Documents/MovieBox-backup/`.

use std::path::PathBuf;

const BACKUP_FILES: &[(&str, &str)] = &[
    ("config", "addons_config.json"),
    ("config", "config.json"),
    ("config", "tv_config.json"),
    ("config", "addons_seeded.json"),
    ("config", "desktop_prefs.json"),
    ("data", "favorites.json"),
    ("data", "history.json"),
    ("data", "livetv_favorites.json"),
];

pub fn backup_dir() -> PathBuf {
    let base = dirs::document_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(std::env::temp_dir);
    base.join("MovieBox-backup")
}

fn resolve_local(bucket: &str, filename: &str) -> Option<PathBuf> {
    let base = if bucket == "config" {
        moviebox_tui::config::config_dir()?
    } else {
        moviebox_tui::config::data_dir()?
    };
    Some(base.join(filename))
}

pub fn backup_now() -> Result<(usize, PathBuf), String> {
    let dst = backup_dir();
    std::fs::create_dir_all(&dst).map_err(|e| format!("Cannot create backup dir: {e}"))?;

    let mut copied = 0usize;
    for &(bucket, filename) in BACKUP_FILES {
        let Some(src) = resolve_local(bucket, filename) else {
            continue;
        };
        if let Ok(bytes) = std::fs::read(&src) {
            if !bytes.is_empty()
                && moviebox_tui::cache::atomic_write_file(&dst.join(filename), &bytes).is_ok()
            {
                copied += 1;
            }
        }
    }
    Ok((copied, dst))
}

pub fn restore_now(force: bool) -> Result<(usize, PathBuf), String> {
    let src_dir = backup_dir();
    if !src_dir.is_dir() {
        return Err(format!("No backup folder found at {}", src_dir.display()));
    }

    let mut restored = 0usize;
    for &(bucket, filename) in BACKUP_FILES {
        let src = src_dir.join(filename);
        let Ok(bytes) = std::fs::read(&src) else {
            continue;
        };
        if bytes.is_empty() {
            continue;
        }
        let Some(dst) = resolve_local(bucket, filename) else {
            continue;
        };
        let needs_write = force
            || !dst.is_file()
            || std::fs::metadata(&dst)
                .map(|m| m.len() == 0)
                .unwrap_or(true);
        if needs_write {
            if let Some(parent) = dst.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if moviebox_tui::cache::atomic_write_file(&dst, &bytes).is_ok() {
                restored += 1;
            }
        }
    }
    Ok((restored, src_dir))
}
