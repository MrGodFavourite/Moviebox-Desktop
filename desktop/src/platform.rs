//! Cross-platform OS helpers for Linux and Windows (no Python, no GTK, no shell wrappers).

use std::net::{IpAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Detects the primary non-loopback IPv4 address for LAN services (e.g. phone addon installer).
pub fn detect_lan_ipv4() -> String {
    if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
        if sock.connect("1.1.1.1:80").is_ok() {
            if let Ok(local) = sock.local_addr() {
                if let IpAddr::V4(v4) = local.ip() {
                    if !v4.is_loopback() && !v4.is_unspecified() {
                        return v4.to_string();
                    }
                }
            }
        }
    }
    "127.0.0.1".to_string()
}

/// Opens a local folder or URL using the OS desktop handler.
pub fn open_path(target: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        Command::new("explorer")
            .arg(target)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to open {target}: {e}"))
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(target)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to open {target}: {e}"))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Command::new("xdg-open")
            .arg(target)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to open {target}: {e}"))
    }
}

#[derive(Debug, Clone)]
pub struct StorageChoice {
    pub label: String,
    pub path: PathBuf,
    pub free_bytes: Option<u64>,
}

/// Lists default download directory plus mounted removable/external drives on Linux and Windows.
pub fn discover_download_locations(current: Option<&Path>) -> Vec<StorageChoice> {
    let mut out = Vec::new();

    if let Some(cur) = current {
        out.push(StorageChoice {
            label: format!("Current: {}", cur.display()),
            path: cur.to_path_buf(),
            free_bytes: moviebox_tui::service::available_disk_bytes(cur),
        });
    }

    let default_dir = moviebox_tui::service::resolve_download_dir(None);
    if !out.iter().any(|c| c.path == default_dir) {
        out.push(StorageChoice {
            label: "Default Downloads/MovieBox".to_string(),
            path: default_dir.clone(),
            free_bytes: moviebox_tui::service::available_disk_bytes(&default_dir),
        });
    }

    #[cfg(target_os = "linux")]
    {
        for root in ["/media", "/run/media", "/mnt"] {
            let root_path = Path::new(root);
            let Ok(entries) = std::fs::read_dir(root_path) else {
                continue;
            };
            for entry in entries.flatten() {
                let p = entry.path();
                if !p.is_dir() {
                    continue;
                }
                // Handle /media/<user>/<drive> and /mnt/<drive>.
                if let Ok(sub) = std::fs::read_dir(&p) {
                    let mut found_child = false;
                    for child in sub.flatten() {
                        let cp = child.path();
                        if cp.is_dir() && is_writable_dir(&cp) {
                            found_child = true;
                            let target = cp.join("MovieBox");
                            if !out.iter().any(|c| c.path == target) {
                                let name = cp
                                    .file_name()
                                    .map(|n| n.to_string_lossy().into_owned())
                                    .unwrap_or_else(|| cp.display().to_string());
                                out.push(StorageChoice {
                                    label: format!("Drive: {name}"),
                                    free_bytes: moviebox_tui::service::available_disk_bytes(&cp),
                                    path: target,
                                });
                            }
                        }
                    }
                    if !found_child && is_writable_dir(&p) {
                        let target = p.join("MovieBox");
                        if !out.iter().any(|c| c.path == target) {
                            let name = p
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_else(|| p.display().to_string());
                            out.push(StorageChoice {
                                label: format!("Mount: {name}"),
                                free_bytes: moviebox_tui::service::available_disk_bytes(&p),
                                path: target,
                            });
                        }
                    }
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        for letter in b'D'..=b'Z' {
            let drive = format!("{}:\\", letter as char);
            let p = PathBuf::from(&drive);
            if p.is_dir() && is_writable_dir(&p) {
                let target = p.join("MovieBox");
                if !out.iter().any(|c| c.path == target) {
                    out.push(StorageChoice {
                        label: format!("Drive {}:", letter as char),
                        free_bytes: moviebox_tui::service::available_disk_bytes(&p),
                        path: target,
                    });
                }
            }
        }
    }

    out
}

fn is_writable_dir(dir: &Path) -> bool {
    let probe = dir.join(format!(".mb_write_probe_{}", std::process::id()));
    if std::fs::write(&probe, b"ok").is_ok() {
        let _ = std::fs::remove_file(&probe);
        true
    } else {
        false
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.0} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}
