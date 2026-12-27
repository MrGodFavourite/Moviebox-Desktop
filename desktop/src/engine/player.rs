//! External media player detection and launching (mpv, VLC, Celluloid, SMPlayer, Custom, Ask).
//! Delegates to `moviebox_tui::player` for mpv/VLC header, subtitle, resume, and IPC progress tracking,
//! while injecting Live TV mpv/FFmpeg flags (allowed_extensions=ALL, probe limits, reconnect, title).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static PLAYER_LOG_SEQ: AtomicU64 = AtomicU64::new(1);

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

/// Result of [`SpawnedPlayer::watch_exit`].
pub struct PlayerExit {
    pub elapsed: Duration,
    /// `Some(reason)` when the player exited abnormally.
    pub failure: Option<String>,
}

pub struct SpawnedPlayer {
    pub message: String,
    child: Child,
    log_path: Option<PathBuf>,
}

impl SpawnedPlayer {
    /// Blocks (on a helper thread) until the player exits, however long that takes, then reports
    /// how long it ran and whether it looked like a failure. Unlike `watch_quick_exit`, this also
    /// catches streams that die mid-playback (expired tokens, upstream drops).
    /// Exit code 0 (user closed the window / clean EOF), 4 (killed by signal) and "no code"
    /// (terminated externally) are not treated as failures.
    pub fn watch_exit(mut self, on_exit: impl FnOnce(PlayerExit) + Send + 'static) {
        std::thread::spawn(move || {
            let started = Instant::now();
            let status = loop {
                match self.child.try_wait() {
                    Ok(Some(status)) => break Some(status),
                    Ok(None) => std::thread::sleep(Duration::from_millis(250)),
                    Err(_) => break None,
                }
            };
            let failure = status.and_then(|st| match st.code() {
                Some(0) | Some(4) | None => None,
                Some(code) => Some(parse_quick_exit_reason(self.log_path.as_deref(), Some(code))),
            });
            if let Some(path) = &self.log_path {
                let _ = std::fs::remove_file(path);
            }
            on_exit(PlayerExit {
                elapsed: started.elapsed(),
                failure,
            });
        });
    }

    /// Watches the spawned player for up to `wait_timeout`. If it exits quickly with a
    /// non-zero status, parses its log (skipping generic `Exiting...` lines) and passes
    /// `Some(reason)` to `on_result`; otherwise passes `None` and reaps the child cleanly.
    pub fn watch_quick_exit(
        mut self,
        wait_timeout: Duration,
        on_result: impl FnOnce(Option<String>) + Send + 'static,
    ) {
        std::thread::spawn(move || {
            let deadline = Instant::now() + wait_timeout;
            let mut quick_exit_status = None;
            while Instant::now() < deadline {
                match self.child.try_wait() {
                    Ok(Some(status)) => {
                        quick_exit_status = Some(status);
                        break;
                    }
                    Ok(None) => std::thread::sleep(Duration::from_millis(120)),
                    Err(_) => break,
                }
            }

            if let Some(status) = quick_exit_status {
                let reason = if status.success() {
                    None
                } else {
                    Some(parse_quick_exit_reason(
                        self.log_path.as_deref(),
                        status.code(),
                    ))
                };
                if let Some(path) = &self.log_path {
                    let _ = std::fs::remove_file(path);
                }
                on_result(reason);
                return;
            }

            on_result(None);
            let _ = self.child.wait();
            if let Some(path) = &self.log_path {
                let _ = std::fs::remove_file(path);
            }
        });
    }
}

fn attach_player_log(cmd: &mut Command) -> Option<PathBuf> {
    let seq = PLAYER_LOG_SEQ.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "moviebox-player-{}-{seq}.log",
        std::process::id()
    ));
    if let Ok(out_file) = std::fs::File::create(&path) {
        if let Ok(err_file) = out_file.try_clone() {
            cmd.stdin(Stdio::null())
                .stdout(Stdio::from(out_file))
                .stderr(Stdio::from(err_file));
            return Some(path);
        }
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    None
}

fn parse_quick_exit_reason(log_path: Option<&Path>, exit_code: Option<i32>) -> String {
    let mut reason = match exit_code {
        Some(c) => format!("exit code {c}"),
        None => "terminated unexpectedly".to_string(),
    };
    if let Some(path) = log_path {
        if let Ok(content) = std::fs::read_to_string(path) {
            let lines: Vec<&str> = content
                .lines()
                .map(str::trim)
                .filter(|ln| !ln.is_empty() && !ln.starts_with("CMD:"))
                .collect();
            let mut matched: Option<&str> = None;
            for ln in lines.iter().rev() {
                let low = ln.to_ascii_lowercase();
                if low.starts_with("exiting") {
                    continue;
                }
                if [
                    "error",
                    "failed",
                    "403",
                    "404",
                    "410",
                    "427",
                    "timed out",
                    "denied",
                    "invalid",
                    "unable",
                ]
                .iter()
                .any(|k| low.contains(k))
                {
                    matched = Some(*ln);
                    break;
                }
            }
            if let Some(ln) = matched.or_else(|| lines.last().copied()) {
                reason = ln.chars().take(140).collect();
            }
        }
    }
    if reason.contains("427") {
        reason.push_str(" (If Cloudflare WARP is active, run: warp-cli disconnect)");
    }
    reason
}

/// Launches the selected player cleanly in a detached process without blocking the UI.
#[allow(dead_code)]
pub fn launch_media(prefs: &DesktopPrefs, req: &PlaybackLaunch<'_>) -> Result<String, String> {
    let spawned = launch_media_spawn(prefs, req)?;
    let msg = spawned.message.clone();
    spawned.watch_quick_exit(Duration::from_secs(1), |_| {});
    Ok(msg)
}

/// Launches the selected player with log capture so callers can detect quick exits (e.g. HTTP 403/427).
pub fn launch_media_spawn(
    prefs: &DesktopPrefs,
    req: &PlaybackLaunch<'_>,
) -> Result<SpawnedPlayer, String> {
    let preferred = prefs.player_id().trim().to_ascii_lowercase();

    let warning = match (!req.headers.is_empty(), req.resume_seconds.is_some()) {
        (true, true) => " (this player ignores resume position and stream headers)",
        (true, false) => " (this player ignores stream headers)",
        (false, true) => " (this player ignores resume position)",
        (false, false) => "",
    };

    if preferred == "custom" {
        return launch_custom(prefs.custom_player_cmd(), req.url, req.subtitle_path).map(|mut sp| {
            sp.message.push_str(warning);
            sp
        });
    }

    if preferred == "celluloid" || preferred == "smplayer" {
        return launch_generic_binary(&preferred, req.url, req.subtitle_path).map(|mut sp| {
            sp.message.push_str(warning);
            sp
        });
    }

    let detected = player::detect();
    let fallback_player = || {
        detected
            .iter()
            .copied()
            .find(|k| matches!(k, PlayerKind::Mpv | PlayerKind::Vlc | PlayerKind::Iina))
            .ok_or_else(|| {
                "No supported media player (mpv or VLC) found. Install mpv or VLC, or configure a custom player in Settings.".to_string()
            })
    };
    let (kind, fallback_note) = match preferred.as_str() {
        "mpv" => {
            if detected.contains(&PlayerKind::Mpv) {
                (PlayerKind::Mpv, "")
            } else {
                (
                    fallback_player()?,
                    " (mpv not found; fell back to available player)",
                )
            }
        }
        "vlc" => {
            if detected.contains(&PlayerKind::Vlc) {
                (PlayerKind::Vlc, "")
            } else {
                (
                    fallback_player()?,
                    " (VLC not found; fell back to available player)",
                )
            }
        }
        _ => (fallback_player()?, ""),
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

    let mut cmd = if kind == PlayerKind::Mpv && req.is_live {
        // Build a clean Live TV mpv command without VOD-only flags from moviebox_tui::player
        // (--stream-buffer-size=4M, --demuxer-max-back-bytes=100M, --cache-pause=yes,
        // --stream-lavf-o=..., --ytdl=yes/--force-seekable=yes, --hls-bitrate=max),
        // while preserving the detected mpv binary and any Flatpak wrapper prefix.
        let orig_args: Vec<OsString> = base_cmd.get_args().map(|a| a.to_os_string()).collect();
        let wrapper_prefix_len = orig_args
            .iter()
            .position(|a| a == "--geometry=50%:50%")
            .unwrap_or(0);
        let mut live_cmd = Command::new(base_cmd.get_program());
        for (k, v) in base_cmd.get_envs() {
            if let Some(val) = v {
                live_cmd.env(k, val);
            } else {
                live_cmd.env_remove(k);
            }
        }
        live_cmd.args(&orig_args[..wrapper_prefix_len]);
        if !req.title.trim().is_empty() {
            live_cmd.arg(format!("--force-media-title={}", req.title.trim()));
        }
        for flag in [
            "--demuxer-lavf-probesize=2097152",
            "--demuxer-lavf-analyzeduration=5",
            "--ytdl=no",
            "--hwdec=auto-safe",
            "--framedrop=vo",
            "--demuxer-lavf-o-add=allowed_extensions=ALL",
            "--demuxer-lavf-o-add=extension_picky=0",
            "--demuxer-lavf-o-add=fflags=+discardcorrupt",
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
            live_cmd.arg(flag);
        }
        live_cmd.arg("--").arg(req.url);
        live_cmd
    } else {
        let mut extra_args: Vec<String> = Vec::new();
        match kind {
            PlayerKind::Mpv => {
                if !req.title.trim().is_empty() {
                    extra_args.push(format!("--force-media-title={}", req.title.trim()));
                }
                // Override tiny user mpv.conf probe limits so HLS/DASH/proxied streams open reliably.
                extra_args.push("--demuxer-lavf-probesize=2097152".to_string());
                extra_args.push("--demuxer-lavf-analyzeduration=3".to_string());
            }
            PlayerKind::Vlc => {
                if !req.title.trim().is_empty() {
                    extra_args.push(format!("--meta-title={}", req.title.trim()));
                }
            }
            _ => {}
        }
        inject_args_before_url(&base_cmd, &extra_args)
    };
    player::configure_detached_process(&mut cmd);
    let log_path = attach_player_log(&mut cmd);

    let child = cmd
        .spawn()
        .map_err(|e| format!("Failed to start {}: {e}", kind.label()))?;

    Ok(SpawnedPlayer {
        message: format!("Playing '{}' in {}{fallback_note}", req.title, kind.label()),
        child,
        log_path,
    })
}

fn launch_generic_binary(
    bin: &str,
    url: &str,
    subtitle: Option<&str>,
) -> Result<SpawnedPlayer, String> {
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
    let log_path = attach_player_log(&mut cmd);
    let child = cmd
        .spawn()
        .map_err(|e| format!("Failed to start {bin}: {e}"))?;
    Ok(SpawnedPlayer {
        message: format!("Playing in {bin}"),
        child,
        log_path,
    })
}

fn launch_custom(
    template: &str,
    url: &str,
    subtitle: Option<&str>,
) -> Result<SpawnedPlayer, String> {
    let trimmed = template.trim();
    if trimmed.is_empty() {
        return Err("Custom player command is empty. Set it in Settings -> Player.".to_string());
    }
    let parts = split_shell_words(trimmed);
    let Some((program, rest)) = parts.split_first() else {
        return Err("Invalid custom player command.".to_string());
    };
    let mut cmd = Command::new(program);
    let built_args = expand_custom_args(rest, url, subtitle);
    cmd.args(&built_args);
    player::configure_detached_process(&mut cmd);
    let log_path = attach_player_log(&mut cmd);
    let child = cmd
        .spawn()
        .map_err(|e| format!("Failed to start custom player '{program}': {e}"))?;
    Ok(SpawnedPlayer {
        message: format!("Playing in {program}"),
        child,
        log_path,
    })
}

fn expand_custom_args(rest: &[String], url: &str, subtitle: Option<&str>) -> Vec<String> {
    let mut built_args: Vec<String> = Vec::new();
    let mut url_injected = false;
    for arg in rest {
        if arg.contains("{url}") {
            built_args.push(arg.replace("{url}", url));
            url_injected = true;
        } else if arg.contains("{sub}") {
            if let Some(sub) = subtitle {
                built_args.push(arg.replace("{sub}", sub));
            } else if arg == "{sub}"
                && built_args.last().is_some_and(|prev| prev.starts_with('-'))
            {
                // Drop orphaned preceding subtitle flag (e.g. `--sub-file` or `-sub`).
                built_args.pop();
            }
        } else {
            built_args.push(arg.clone());
        }
    }
    if !url_injected {
        built_args.push(url.to_string());
    }
    built_args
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
