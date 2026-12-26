//! External media player detection and launching (mpv, VLC, Celluloid, SMPlayer, Custom, Ask).
//! Delegates to `moviebox_tui::player` for mpv/VLC header, subtitle, resume, and IPC progress tracking,
//! while injecting Live TV mpv/FFmpeg flags (allowed_extensions=ALL, probe limits, reconnect, title).

use std::ffi::OsString;
use std::process::{Command, Stdio};

use moviebox_tui::player::{self, PlayerKind};

use crate::prefs::DesktopPrefs;

/// Returns `(player_id, display_label)` entries for the Player Picker modal.
pub fn detected_player_choices() -> Vec<(String, String)> {
    let mut choices = Vec::new();
    let detected = player::detect();

    if detected.contains(&PlayerKind::Mpv) {
        choices.push((
            "mpv".to_string(),
            "mpv (Recommended — Resume & Subtitles)".to_string(),
        ));
    }
    if detected.contains(&PlayerKind::Vlc) {
        choices.push(("vlc".to_string(), "VLC Media Player".to_string()));
    }
    #[cfg(not(target_os = "windows"))]
    {
        if which_exists("celluloid") {
            choices.push(("celluloid".to_string(), "Celluloid".to_string()));
        }
        if which_exists("smplayer") {
            choices.push(("smplayer".to_string(), "SMPlayer".to_string()));
        }
    }

    choices.push(("ask".to_string(), "Ask Every Time".to_string()));
    choices.push(("custom".to_string(), "Custom Player Command".to_string()));
    choices
}

#[cfg(not(target_os = "windows"))]
fn which_exists(bin: &str) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path_var).any(|dir| {
        let candidate = dir.join(bin);
        candidate.is_file()
    })
}

pub struct PlaybackLaunch<'a> {
    pub url: &'a str,
    pub subtitle_path: Option<&'a str>,
    pub headers: &'a [(String, String)],
    pub resume_seconds: Option<u64>,
    pub tracker: Option<(&'a str, &'a str, usize, usize)>,
    pub max_height: Option<u64>,
    pub title: &'a str,
    pub is_live: bool,
}

/// Inserts extra player flags right before the `--` URL separator (or before the final arg)
/// while preserving the executable, existing arguments, and environment variables.
fn inject_args_before_url(base: &Command, extra: &[String]) -> Command {
    if extra.is_empty() {
        let mut rebuilt = Command::new(base.get_program());
        for (k, v) in base.get_envs() {
            if let Some(val) = v {
                rebuilt.env(k, val);
            } else {
                rebuilt.env_remove(k);
            }
        }
        rebuilt.args(base.get_args());
        return rebuilt;
    }

    let orig_args: Vec<OsString> = base.get_args().map(|a| a.to_os_string()).collect();
    let split_idx = orig_args
        .iter()
        .position(|a| a == "--" || a == "@@")
        .unwrap_or_else(|| orig_args.len().saturating_sub(1));

    let mut rebuilt = Command::new(base.get_program());
    for (k, v) in base.get_envs() {
        if let Some(val) = v {
            rebuilt.env(k, val);
        } else {
            rebuilt.env_remove(k);
        }
    }
    rebuilt.args(&orig_args[..split_idx]);
    for arg in extra {
        rebuilt.arg(arg);
    }
    rebuilt.args(&orig_args[split_idx..]);
    rebuilt
}

/// Launches the selected player cleanly in a detached process without blocking the UI.
pub fn launch_media(prefs: &DesktopPrefs, req: &PlaybackLaunch<'_>) -> Result<String, String> {
    let preferred = prefs.player_id().trim().to_ascii_lowercase();

    let warning = match (!req.headers.is_empty(), req.resume_seconds.is_some()) {
        (true, true) => " (this player ignores resume position and stream headers)",
        (true, false) => " (this player ignores stream headers)",
        (false, true) => " (this player ignores resume position)",
        (false, false) => "",
    };

    if preferred == "custom" {
        return launch_custom(prefs.custom_player_cmd(), req.url, req.subtitle_path)
            .map(|msg| format!("{msg}{warning}"));
    }

    if preferred == "celluloid" || preferred == "smplayer" {
        return launch_generic_binary(&preferred, req.url, req.subtitle_path)
            .map(|msg| format!("{msg}{warning}"));
    }

    let kind = match preferred.as_str() {
        "mpv" => PlayerKind::Mpv,
        "vlc" => PlayerKind::Vlc,
        _ => {
            let detected = player::detect();
            detected
                .into_iter()
                .find(|k| matches!(k, PlayerKind::Mpv | PlayerKind::Vlc | PlayerKind::Iina))
                .ok_or_else(|| {
                    "No supported media player (mpv or VLC) found. Install mpv or configure a custom player in Settings.".to_string()
                })?
        }
    };

    let base_cmd = player::command(
        kind,
        req.url,
        req.subtitle_path,
        req.headers,
        None,
        req.resume_seconds,
        req.tracker,
        req.max_height,
    );

    let mut extra_args: Vec<String> = Vec::new();
    match kind {
        PlayerKind::Mpv => {
            if !req.title.trim().is_empty() {
                extra_args.push(format!("--force-media-title={}", req.title.trim()));
            }
            // Override tiny user mpv.conf probe limits so HLS/DASH/proxied streams open reliably.
            extra_args.push("--demuxer-lavf-probesize=2097152".to_string());
            extra_args.push(format!(
                "--demuxer-lavf-analyzeduration={}",
                if req.is_live { "5" } else { "3" }
            ));
            if req.is_live {
                for flag in [
                    "--ytdl=no",
                    "--hwdec=auto-safe",
                    "--framedrop=vo",
                    "--demuxer-lavf-o-add=allowed_extensions=ALL",
                    "--alang=hi,hin,en,eng",
                    "--network-timeout=25",
                    "--cache=yes",
                    "--cache-secs=30",
                    "--demuxer-readahead-secs=20",
                    "--demuxer-max-bytes=48MiB",
                    "--force-seekable=no",
                    "--stream-lavf-o-add=reconnect=1",
                    "--stream-lavf-o-add=reconnect_streamed=1",
                    "--stream-lavf-o-add=reconnect_on_network_error=1",
                    "--stream-lavf-o-add=reconnect_delay_max=5",
                ] {
                    extra_args.push(flag.to_string());
                }
            }
        }
        PlayerKind::Vlc => {
            if !req.title.trim().is_empty() {
                extra_args.push(format!("--meta-title={}", req.title.trim()));
            }
        }
        _ => {}
    }

    let mut cmd = inject_args_before_url(&base_cmd, &extra_args);
    player::configure_detached_process(&mut cmd);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    let child = cmd
        .spawn()
        .map_err(|e| format!("Failed to start {}: {e}", kind.label()))?;
    reap(child);

    Ok(format!("Playing '{}' in {}", req.title, kind.label()))
}

/// Waits on the player in the background so it does not linger as a zombie.
fn reap(mut child: std::process::Child) {
    std::thread::spawn(move || {
        let _ = child.wait();
    });
}

fn launch_generic_binary(bin: &str, url: &str, subtitle: Option<&str>) -> Result<String, String> {
    let mut cmd = Command::new(bin);
    if bin == "celluloid" {
        if let Some(sub) = subtitle {
            cmd.arg(format!("--mpv-sub-file={sub}"));
        }
        cmd.arg(url);
    } else if bin == "smplayer" {
        if let Some(sub) = subtitle {
            cmd.arg("-sub").arg(sub);
        }
        cmd.arg(url);
    } else {
        cmd.arg(url);
    }
    player::configure_detached_process(&mut cmd);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let child = cmd
        .spawn()
        .map_err(|e| format!("Failed to start {bin}: {e}"))?;
    reap(child);
    Ok(format!("Playing in {bin}"))
}

fn launch_custom(template: &str, url: &str, subtitle: Option<&str>) -> Result<String, String> {
    let trimmed = template.trim();
    if trimmed.is_empty() {
        return Err("Custom player command is empty. Set it in Settings -> Player.".to_string());
    }
    let parts = split_shell_words(trimmed);
    let Some((program, rest)) = parts.split_first() else {
        return Err("Invalid custom player command.".to_string());
    };
    let mut cmd = Command::new(program);
    let mut url_injected = false;
    for arg in rest {
        if arg.contains("{url}") {
            cmd.arg(arg.replace("{url}", url));
            url_injected = true;
        } else if arg.contains("{sub}") {
            if let Some(sub) = subtitle {
                cmd.arg(arg.replace("{sub}", sub));
            }
        } else {
            cmd.arg(arg);
        }
    }
    if !url_injected {
        cmd.arg(url);
    }
    player::configure_detached_process(&mut cmd);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let child = cmd
        .spawn()
        .map_err(|e| format!("Failed to start custom player '{program}': {e}"))?;
    reap(child);
    Ok(format!("Playing in {program}"))
}

fn split_shell_words(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for ch in input.chars() {
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => cur.push(ch),
            None if ch == '\'' || ch == '"' => quote = Some(ch),
            None if ch.is_whitespace() => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            None => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_shell_words_handles_quotes() {
        let parts = split_shell_words(r#""/opt/My Player/mpv" --fs "{url}""#);
        assert_eq!(parts, vec!["/opt/My Player/mpv", "--fs", "{url}"]);
    }

    #[test]
    fn injects_live_flags_before_double_dash() {
        let mut base = Command::new("mpv");
        base.arg("--fs").arg("--").arg("http://127.0.0.1:9999/p/1/abc");
        let rebuilt = inject_args_before_url(&base, &["--ytdl=no".to_string()]);
        let args: Vec<String> = rebuilt
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            vec!["--fs", "--ytdl=no", "--", "http://127.0.0.1:9999/p/1/abc"]
        );
    }
}
