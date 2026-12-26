//! GitHub Releases auto-updater with mandatory SHA-256 checksum verification.
//!
//! Refuses to install any downloaded package unless `SHA256SUMS.txt` is present
//! on the release and its hex SHA-256 digest matches the downloaded bytes.

use std::path::PathBuf;
use std::time::Duration;

use sha2::{Digest, Sha256};

pub const DEFAULT_UPDATE_REPO: &str = "MrGodFavourite/Moviebox-Desktop";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone)]
pub struct ReleaseAsset {
    pub name: String,
    pub download_url: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone)]
pub struct ReleaseInfo {
    pub tag_name: String,
    pub title: String,
    pub notes: String,
    pub asset: ReleaseAsset,
    pub checksums_url: Option<String>,
}

pub async fn check_latest_release(repo: Option<&str>) -> Result<Option<ReleaseInfo>, String> {
    let repo_name = repo
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_UPDATE_REPO);
    let url = format!("https://api.github.com/repos/{repo_name}/releases/latest");

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent(format!("MovieBox-Desktop/{CURRENT_VERSION}"))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let resp = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("Update check failed: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("GitHub API HTTP {}", resp.status().as_u16()));
    }

    let data: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("Invalid release JSON: {e}"))?;

    let tag = data
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let title = data
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or(&tag)
        .trim()
        .to_string();
    let notes = data
        .get("body")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();

    let mut checksums_url = None;
    let mut candidates = Vec::new();
    if let Some(assets) = data.get("assets").and_then(|v| v.as_array()) {
        for item in assets {
            let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let dl = item
                .get("browser_download_url")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let size = item.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
            if name.eq_ignore_ascii_case("SHA256SUMS.txt")
                || name.eq_ignore_ascii_case("SHA256SUMS")
            {
                checksums_url = Some(dl.to_string());
                continue;
            }
            if is_matching_platform_asset(name) && dl.starts_with("https://") {
                candidates.push(ReleaseAsset {
                    name: name.to_string(),
                    download_url: dl.to_string(),
                    size_bytes: size,
                });
            }
        }
    }

    let Some(asset) = select_best_asset(candidates) else {
        return Ok(None);
    };

    if !is_newer(&tag, CURRENT_VERSION) {
        return Ok(None);
    }

    Ok(Some(ReleaseInfo {
        tag_name: tag,
        title,
        notes,
        asset,
        checksums_url,
    }))
}

fn version_parts(version: &str) -> [u64; 3] {
    let mut out = [0u64; 3];
    for (slot, part) in out
        .iter_mut()
        .zip(version.trim().trim_start_matches('v').split('.'))
    {
        let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
        *slot = digits.parse().unwrap_or(0);
    }
    out
}

fn is_newer(candidate: &str, current: &str) -> bool {
    version_parts(candidate) > version_parts(current)
}

fn is_matching_platform_asset(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    #[cfg(target_os = "windows")]
    {
        lower.ends_with("windows-x64-setup.exe") || lower.ends_with("windows-x64.zip")
    }
    #[cfg(not(target_os = "windows"))]
    {
        lower.ends_with(".deb") || lower.ends_with(".tar.gz")
    }
}

fn select_best_asset(assets: Vec<ReleaseAsset>) -> Option<ReleaseAsset> {
    #[cfg(target_os = "windows")]
    {
        assets
            .iter()
            .find(|a| a.name.to_ascii_lowercase().ends_with("-setup.exe"))
            .or_else(|| assets.first())
            .cloned()
    }
    #[cfg(not(target_os = "windows"))]
    {
        let prefer_deb = std::path::Path::new("/etc/debian_version").is_file();
        let preferred_ext = if prefer_deb { ".deb" } else { ".tar.gz" };
        assets
            .iter()
            .find(|a| a.name.to_ascii_lowercase().ends_with(preferred_ext))
            .or_else(|| assets.first())
            .cloned()
    }
}

/// Downloads the release asset and verifies its SHA-256 digest against `SHA256SUMS.txt`.
pub async fn download_and_verify(release: &ReleaseInfo) -> Result<PathBuf, String> {
    let checksums_url = release
        .checksums_url
        .as_deref()
        .filter(|u| u.starts_with("https://"))
        .ok_or_else(|| {
            "Release is missing SHA256SUMS.txt; refusing to install unverified update.".to_string()
        })?;

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(180))
        .user_agent(format!("MovieBox-Desktop/{CURRENT_VERSION}"))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let sums_text = client
        .get(checksums_url)
        .send()
        .await
        .map_err(|e| format!("Failed to fetch checksums: {e}"))?
        .error_for_status()
        .map_err(|e| format!("Checksums HTTP error: {e}"))?
        .text()
        .await
        .map_err(|e| format!("Failed to read checksums: {e}"))?;

    let expected_hex = parse_sha256_for_file(&sums_text, &release.asset.name).ok_or_else(|| {
        format!(
            "No SHA-256 entry for '{}' in SHA256SUMS.txt; aborting update.",
            release.asset.name
        )
    })?;

    let bytes = client
        .get(&release.asset.download_url)
        .send()
        .await
        .map_err(|e| format!("Failed to download update: {e}"))?
        .error_for_status()
        .map_err(|e| format!("Download HTTP error: {e}"))?
        .bytes()
        .await
        .map_err(|e| format!("Failed to read update bytes: {e}"))?;

    let actual_hex = sha256_hex(&bytes);
    if !actual_hex.eq_ignore_ascii_case(&expected_hex) {
        return Err(format!(
            "SHA-256 checksum mismatch for {} (expected {}, got {}).",
            release.asset.name, expected_hex, actual_hex
        ));
    }

    let safe_name = moviebox_tui::download::safe_file_stem(&release.asset.name);
    let ext = std::path::Path::new(&release.asset.name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("bin");
    let dest = std::env::temp_dir().join(format!("{safe_name}.{ext}"));
    moviebox_tui::cache::atomic_write_file(&dest, &bytes)
        .map_err(|e| format!("Failed to write verified update: {e}"))?;
    Ok(dest)
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

pub fn parse_sha256_for_file(sums_text: &str, filename: &str) -> Option<String> {
    for line in sums_text.lines() {
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(name_raw) = parts.next() else {
            continue;
        };
        let clean_name = name_raw.trim_start_matches('*');
        let base_name = std::path::Path::new(clean_name)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(clean_name);
        if base_name == filename && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sha256sums_lines() {
        let sample = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  dist/moviebox-desktop-amd64.deb\n\
                      0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef *moviebox-desktop-windows-x64-setup.exe\n";
        assert_eq!(
            parse_sha256_for_file(sample, "moviebox-desktop-amd64.deb").as_deref(),
            Some("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")
        );
        assert_eq!(
            parse_sha256_for_file(sample, "moviebox-desktop-windows-x64-setup.exe").as_deref(),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
        );
        assert_eq!(parse_sha256_for_file(sample, "missing.deb"), None);
    }

    #[test]
    fn only_newer_versions_are_offered() {
        assert!(is_newer("v2.1.0", "2.0.0"));
        assert!(!is_newer("v2.0.0", "2.0.0"));
        assert!(!is_newer("v1.9.9", "2.0.0"));
    }

    #[test]
    fn computes_known_sha256() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }
}
