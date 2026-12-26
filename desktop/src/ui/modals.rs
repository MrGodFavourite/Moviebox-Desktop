//! Modal dialogs for Settings, Addons & Phone Pairing, Player Picker, Download Folder,
//! DNS-over-HTTPS, Watch History, Browse Presets, Diagnostics, and Checksum-Verified Updater.

use egui::{Color32, Sense, Ui, Vec2};

use crate::livetv::doh::DOH_PROVIDERS;
use crate::platform::format_bytes;
use crate::state::settings::ActiveModal;
use crate::state::{AppState, UiIntent};
use crate::ui::canvas::{Canvas, DESIGN_H, DESIGN_W};
use crate::ui::theme;

const BROWSE_PRESETS: &[(&str, &str)] = &[
    ("Action", "Action"),
    ("Sci-Fi", "Sci-Fi"),
    ("Thriller", "Thriller"),
    ("Anime", "Anime"),
    ("Comedy", "Comedy"),
    ("Horror", "Horror"),
    ("Drama", "Drama"),
    ("Documentary", "Documentary"),
    ("K-Drama", "Korean Drama"),
    ("2026 Releases", "2026"),
];

pub fn render(ui: &mut Ui, canvas: &Canvas, state: &mut AppState) -> UiIntent {
    let active = state.modals.active;
    if active == ActiveModal::None {
        return UiIntent::None;
    }

    let mut intent = UiIntent::None;
    let painter = &ui.painter().clone();

    // Dimmed backdrop
    painter.rect_filled(
        canvas.bounds,
        egui::CornerRadius::ZERO,
        Color32::from_rgba_premultiplied(0, 0, 0, 200),
    );
    let bg_resp = ui.interact(
        canvas.bounds,
        ui.id().with("modal_backdrop"),
        Sense::click(),
    );
    if bg_resp.clicked() {
        intent = UiIntent::CloseModal;
    }

    let modal_w = 1440.0;
    let modal_h = 1200.0;
    let modal_rect = canvas.rect(
        (DESIGN_W - modal_w) * 0.5,
        (DESIGN_H - modal_h) * 0.5,
        modal_w,
        modal_h,
    );
    canvas.draw_panel(
        painter,
        modal_rect,
        24.0,
        theme::PANEL,
        Some((2.0, theme::LINE)),
    );

    // Swallow clicks on blank dialog space so they do not close it.
    ui.interact(modal_rect, ui.id().with("modal_block"), Sense::click());

    let inner = modal_rect.shrink(canvas.s(36.0));
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
        // Title bar
        let title = match active {
            ActiveModal::None => "",
            ActiveModal::Settings => "Settings",
            ActiveModal::Addons => "Addons & Sources",
            ActiveModal::PlayerPicker => "Video Player",
            ActiveModal::AskPlayer => "Choose Video Player",
            ActiveModal::DownloadFolder => "Download Folder",
            ActiveModal::DohSettings => "DNS-over-HTTPS (DoH)",
            ActiveModal::History => "Watch History",
            ActiveModal::BrowsePresets => "Browse Categories",
            ActiveModal::Diagnostics => "Diagnostics & Self-Test",
            ActiveModal::UpdatePrompt => "Software Update",
        };
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(title)
                    .font(theme::font_bold(canvas.s(36.0)))
                    .color(theme::TEXT_WHITE),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if action_btn(ui, canvas, "Close (Esc)", false) {
                    intent = UiIntent::CloseModal;
                }
            });
        });
        ui.add_space(canvas.s(20.0));

        egui::ScrollArea::vertical()
            .id_salt(("modal_scroll", active as u8))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let sub = match active {
                    ActiveModal::Settings => render_settings(ui, canvas, state),
                    ActiveModal::Addons => render_addons(ui, canvas, state),
                    ActiveModal::PlayerPicker => render_player_picker(ui, canvas, state),
                    ActiveModal::AskPlayer => render_ask_player(ui, canvas, state),
                    ActiveModal::DownloadFolder => render_download_folder(ui, canvas, state),
                    ActiveModal::DohSettings => render_doh(ui, canvas, state),
                    ActiveModal::History => render_history(ui, canvas, state),
                    ActiveModal::BrowsePresets => render_browse(ui, canvas),
                    ActiveModal::Diagnostics => render_diagnostics(ui, canvas, state),
                    ActiveModal::UpdatePrompt => render_updater(ui, canvas, state),
                    ActiveModal::None => UiIntent::None,
                };
                if !matches!(sub, UiIntent::None) {
                    intent = sub;
                }
            });
    });

    intent
}

fn render_settings(ui: &mut Ui, canvas: &Canvas, state: &mut AppState) -> UiIntent {
    let mut intent = UiIntent::None;

    section_heading(ui, canvas, "Playback & Storage");
    ui.horizontal_wrapped(|ui| {
        if action_btn(
            ui,
            canvas,
            &format!("Player: {}", state.modals.selected_player),
            false,
        ) {
            intent = UiIntent::OpenModal(ActiveModal::PlayerPicker);
        }
        if action_btn(ui, canvas, "Download Folder", false) {
            intent = UiIntent::OpenModal(ActiveModal::DownloadFolder);
        }
        if action_btn(ui, canvas, "Open Downloads", false) {
            intent = UiIntent::OpenDownloadFolder;
        }
        if action_btn(
            ui,
            canvas,
            if state.is_fullscreen {
                "Exit Fullscreen (F11)"
            } else {
                "Fullscreen (F11)"
            },
            false,
        ) {
            intent = UiIntent::ToggleFullscreen;
        }
    });

    ui.add_space(canvas.s(22.0));
    section_heading(ui, canvas, "Enabled Providers");
    ui.spacing_mut().icon_width = canvas.s(36.0);
    ui.spacing_mut().interact_size.y = canvas.s(52.0);
    ui.style_mut().override_font_id = Some(theme::font_medium(canvas.s(28.0)));
    let mut changed = false;
    changed |= ui
        .checkbox(&mut state.config.moviebox_enabled, "MovieBox")
        .changed();
    changed |= ui
        .checkbox(&mut state.config.fourkhdhub_enabled, "4KHDHub")
        .changed();
    changed |= ui
        .checkbox(&mut state.config.dramachi_enabled, "Dramachi")
        .changed();
    changed |= ui
        .checkbox(&mut state.config.mxplayer_enabled, "MX Player")
        .changed();
    changed |= ui
        .checkbox(&mut state.config.addons_enabled, "Stremio Addons")
        .changed();
    changed |= ui
        .checkbox(&mut state.config.bdix_circleftp_enabled, "CircleFTP (BDIX)")
        .changed();
    changed |= ui
        .checkbox(&mut state.config.bdix_dhakaflix_enabled, "DhakaFlix (BDIX)")
        .changed();
    if changed {
        intent = UiIntent::SaveConfig;
    }
    ui.style_mut().override_font_id = None;

    ui.add_space(canvas.s(22.0));
    section_heading(ui, canvas, "Network, Addons & Maintenance");
    ui.horizontal_wrapped(|ui| {
        if action_btn(ui, canvas, "Addons & Sources", false) {
            intent = UiIntent::OpenModal(ActiveModal::Addons);
        }
        if action_btn(
            ui,
            canvas,
            &format!("DNS-over-HTTPS ({})", state.modals.doh_provider),
            false,
        ) {
            intent = UiIntent::OpenModal(ActiveModal::DohSettings);
        }
        if action_btn(ui, canvas, "Backup User Data", false) {
            intent = UiIntent::BackupDataNow;
        }
        if confirm_btn(ui, canvas, state, "restore", "Restore Backup") {
            intent = UiIntent::RestoreDataNow;
        }
        if action_btn(ui, canvas, "Diagnostics / Self-Test", false) {
            intent = UiIntent::RunDiagnostics;
        }
        if action_btn(ui, canvas, "Check for Updates", false) {
            intent = UiIntent::CheckForUpdates;
        }
    });

    intent
}

fn render_addons(ui: &mut Ui, canvas: &Canvas, state: &mut AppState) -> UiIntent {
    let mut intent = UiIntent::None;

    if !state.config.addons_enabled {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new(
                    "Addons search is currently disabled in Settings -> Enabled Providers.",
                )
                .font(theme::font_medium(canvas.s(22.0)))
                .color(theme::FOCUS_CYAN),
            );
            if action_btn(ui, canvas, "Enable Addons in Search", true) {
                state.config.addons_enabled = true;
                intent = UiIntent::SaveConfig;
            }
        });
        ui.add_space(canvas.s(14.0));
    }

    section_heading(ui, canvas, "Install Stremio Addon by Manifest URL");
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut state.modals.new_addon_url)
                .hint_text("https://example.com/manifest.json")
                .font(theme::font_regular(canvas.s(24.0)))
                .desired_width(ui.available_width() - canvas.s(180.0)),
        );
        if action_btn(ui, canvas, "Install", true) && !state.modals.new_addon_url.trim().is_empty()
        {
            let url = state.modals.new_addon_url.trim().to_string();
            state.modals.new_addon_url.clear();
            intent = UiIntent::InstallAddonUrl(url);
        }
    });

    ui.add_space(canvas.s(20.0));
    section_heading(ui, canvas, "Add from Phone (One-Time Token LAN Server)");
    if let Some(info) = &state.modals.addon_server {
        ui.label(
            egui::RichText::new("Open this one-time URL on your phone (same Wi-Fi):")
                .font(theme::font_regular(canvas.s(22.0)))
                .color(theme::TEXT_MUTED),
        );
        ui.add_space(canvas.s(6.0));
        ui.label(
            egui::RichText::new(&info.url)
                .font(theme::font_bold(canvas.s(24.0)))
                .color(theme::FOCUS_CYAN),
        );
        ui.label(
            egui::RichText::new(format!(
                "Token prefix: {}... (expires after 1 install or 10 minutes)",
                info.token_preview
            ))
            .font(theme::font_regular(canvas.s(20.0)))
            .color(theme::TEXT_MUTED),
        );
        ui.add_space(canvas.s(8.0));
        ui.horizontal(|ui| {
            if action_btn(ui, canvas, "Copy URL", false) {
                ui.ctx().copy_text(info.url.clone());
            }
            if action_btn(ui, canvas, "Stop Server", false) {
                intent = UiIntent::StopAddonWebServer;
            }
        });
    } else if action_btn(ui, canvas, "Start Phone Pairing Server", false) {
        intent = UiIntent::StartAddonWebServer;
    }

    ui.add_space(canvas.s(24.0));
    section_heading(
        ui,
        canvas,
        &format!("Installed Addons ({})", state.modals.addons.len()),
    );
    if state.modals.addons.is_empty() {
        ui.label(
            egui::RichText::new("No Stremio addons installed yet.")
                .font(theme::font_regular(canvas.s(22.0)))
                .color(theme::TEXT_MUTED),
        );
    } else {
        for addon in state.modals.addons.clone() {
            ui.horizontal(|ui| {
                let status = if addon.enabled { "Enabled" } else { "Disabled" };
                ui.label(
                    egui::RichText::new(format!("{}  [{}]", addon.name, status))
                        .font(theme::font_medium(canvas.s(24.0)))
                        .color(if addon.enabled {
                            theme::TEXT_WHITE
                        } else {
                            theme::TEXT_MUTED
                        }),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if action_btn(ui, canvas, "Remove", false) {
                        intent = UiIntent::RemoveAddon(addon.manifest_url.clone());
                    }
                    if action_btn(
                        ui,
                        canvas,
                        if addon.enabled { "Disable" } else { "Enable" },
                        false,
                    ) {
                        intent = UiIntent::ToggleAddon(addon.manifest_url.clone());
                    }
                });
            });
            ui.add_space(canvas.s(8.0));
        }
    }

    intent
}

fn render_player_picker(ui: &mut Ui, canvas: &Canvas, state: &mut AppState) -> UiIntent {
    let mut intent = UiIntent::None;

    section_heading(ui, canvas, "Choose Default Video Player");
    for (id, label) in state.modals.detected_players.clone() {
        let active = state.modals.selected_player.eq_ignore_ascii_case(&id);
        let btn = egui::Button::new(
            egui::RichText::new(&label)
                .font(theme::font_medium(canvas.s(24.0)))
                .color(if active {
                    theme::BG_BLACK
                } else {
                    theme::TEXT_WHITE
                }),
        )
        .fill(if active {
            theme::FOCUS_CYAN
        } else {
            theme::CHIP
        })
        .min_size(Vec2::new(ui.available_width(), canvas.s(54.0)))
        .corner_radius(canvas.radius(12.0));
        if ui.add(btn).clicked() {
            state.modals.selected_player = id;
        }
        ui.add_space(canvas.s(8.0));
    }

    ui.add_space(canvas.s(14.0));
    section_heading(
        ui,
        canvas,
        "Custom Player Command (optional, supports {url} and {sub})",
    );
    ui.add(
        egui::TextEdit::singleline(&mut state.modals.custom_player_cmd)
            .hint_text("mpv --fs \"{url}\"")
            .font(theme::font_regular(canvas.s(24.0)))
            .desired_width(ui.available_width()),
    );
    ui.add_space(canvas.s(16.0));
    if action_btn(ui, canvas, "Save Player Preference", true) {
        intent = UiIntent::SavePlayerChoice(
            state.modals.selected_player.clone(),
            state.modals.custom_player_cmd.clone(),
        );
    }

    intent
}

fn render_ask_player(ui: &mut Ui, canvas: &Canvas, state: &mut AppState) -> UiIntent {
    let mut intent = UiIntent::None;

    section_heading(ui, canvas, "Pick a player for this playback");
    let choices: Vec<(String, String)> = state
        .modals
        .detected_players
        .iter()
        .filter(|(id, _)| !id.eq_ignore_ascii_case("ask"))
        .cloned()
        .collect();

    if choices.is_empty() {
        ui.label(
            egui::RichText::new("Detecting installed players...")
                .font(theme::font_regular(canvas.s(24.0)))
                .color(theme::TEXT_MUTED),
        );
        return intent;
    }

    for (id, label) in choices {
        let btn = egui::Button::new(
            egui::RichText::new(label)
                .font(theme::font_medium(canvas.s(24.0)))
                .color(theme::TEXT_WHITE),
        )
        .fill(theme::CHIP)
        .min_size(Vec2::new(ui.available_width(), canvas.s(54.0)))
        .corner_radius(canvas.radius(12.0));
        if ui.add(btn).clicked() {
            intent = UiIntent::ConfirmAskPlayer(id);
        }
        ui.add_space(canvas.s(8.0));
    }

    intent
}

fn render_download_folder(ui: &mut Ui, canvas: &Canvas, state: &mut AppState) -> UiIntent {
    let mut intent = UiIntent::None;

    section_heading(ui, canvas, "Detected Local & Removable Drives");
    for choice in state.modals.storage_choices.clone() {
        let free = choice
            .free_bytes
            .map(format_bytes)
            .unwrap_or_else(|| "unknown free".to_string());
        let path_str = choice.path.to_string_lossy().into_owned();
        let active = state.modals.custom_download_dir == path_str;
        let btn = egui::Button::new(
            egui::RichText::new(format!("{}  —  {} ({free} free)", choice.label, path_str))
                .font(theme::font_medium(canvas.s(22.0)))
                .color(if active {
                    theme::BG_BLACK
                } else {
                    theme::TEXT_WHITE
                }),
        )
        .fill(if active {
            theme::FOCUS_CYAN
        } else {
            theme::CHIP
        })
        .min_size(Vec2::new(ui.available_width(), canvas.s(52.0)))
        .corner_radius(canvas.radius(12.0));
        if ui.add(btn).clicked() {
            state.modals.custom_download_dir = path_str;
        }
        ui.add_space(canvas.s(8.0));
    }

    ui.add_space(canvas.s(14.0));
    section_heading(ui, canvas, "Custom Download Path");
    ui.add(
        egui::TextEdit::singleline(&mut state.modals.custom_download_dir)
            .hint_text("Leave blank for default Downloads/MovieBox")
            .font(theme::font_regular(canvas.s(24.0)))
            .desired_width(ui.available_width()),
    );
    ui.add_space(canvas.s(16.0));
    ui.horizontal(|ui| {
        if action_btn(ui, canvas, "Save Folder", true) {
            intent = UiIntent::SaveDownloadDir(state.modals.custom_download_dir.clone());
        }
        if action_btn(ui, canvas, "Open Folder", false) {
            intent = UiIntent::OpenDownloadFolder;
        }
    });

    intent
}

fn render_doh(ui: &mut Ui, canvas: &Canvas, state: &mut AppState) -> UiIntent {
    let mut intent = UiIntent::None;

    section_heading(ui, canvas, "Select DNS-over-HTTPS Provider");
    for prov in DOH_PROVIDERS {
        let active = state.modals.doh_provider.eq_ignore_ascii_case(prov.id);
        let latency = state
            .modals
            .doh_benchmark
            .iter()
            .find(|(id, _)| id == prov.id)
            .and_then(|(_, ms)| *ms)
            .map(|ms| format!("  ({ms} ms)"))
            .unwrap_or_default();
        let btn = egui::Button::new(
            egui::RichText::new(format!("{}{latency}", prov.label))
                .font(theme::font_medium(canvas.s(24.0)))
                .color(if active {
                    theme::BG_BLACK
                } else {
                    theme::TEXT_WHITE
                }),
        )
        .fill(if active {
            theme::FOCUS_CYAN
        } else {
            theme::CHIP
        })
        .min_size(Vec2::new(ui.available_width(), canvas.s(52.0)))
        .corner_radius(canvas.radius(12.0));
        if ui.add(btn).clicked() {
            state.modals.doh_provider = prov.id.to_string();
        }
        ui.add_space(canvas.s(8.0));
    }

    ui.add_space(canvas.s(12.0));
    section_heading(ui, canvas, "Custom DoH Endpoint (https://... only)");
    ui.add(
        egui::TextEdit::singleline(&mut state.modals.doh_custom_url)
            .hint_text("https://dns.example.com/dns-query")
            .font(theme::font_regular(canvas.s(23.0)))
            .desired_width(ui.available_width()),
    );
    ui.add_space(canvas.s(16.0));
    ui.horizontal(|ui| {
        if action_btn(ui, canvas, "Save DoH Settings", true) {
            intent = UiIntent::SaveDohSettings(
                state.modals.doh_provider.clone(),
                state.modals.doh_custom_url.clone(),
            );
        }
        let bench_label = if state.modals.doh_benchmarking {
            "Benchmarking..."
        } else {
            "Benchmark Latency"
        };
        if action_btn(ui, canvas, bench_label, false) && !state.modals.doh_benchmarking {
            intent = UiIntent::RunDohBenchmark;
        }
    });

    intent
}

fn render_history(ui: &mut Ui, canvas: &Canvas, state: &mut AppState) -> UiIntent {
    let mut intent = UiIntent::None;

    if state.history_items.is_empty() {
        ui.label(
            egui::RichText::new("Your watch history is empty.")
                .font(theme::font_regular(canvas.s(26.0)))
                .color(theme::TEXT_MUTED),
        );
        return intent;
    }

    if confirm_btn(ui, canvas, state, "clear_history", "Clear Watch History") {
        return UiIntent::ClearWatchHistory;
    }
    ui.add_space(canvas.s(14.0));

    for item in state.history_items.clone() {
        let ep = if item.stype == 2 && item.season > 0 {
            format!("  S{:02}E{:02}", item.season, item.episode.max(1))
        } else {
            String::new()
        };
        let pct = item
            .progress_percentage()
            .map(|p| format!("  ({:.0}%)", p))
            .unwrap_or_default();
        let label = format!("{}{ep}{pct}  —  {}", item.title, item.provider);
        let btn = egui::Button::new(
            egui::RichText::new(label)
                .font(theme::font_medium(canvas.s(23.0)))
                .color(theme::TEXT_WHITE),
        )
        .fill(theme::CHIP)
        .min_size(Vec2::new(ui.available_width(), canvas.s(54.0)))
        .corner_radius(canvas.radius(12.0));
        if ui.add(btn).clicked() {
            intent = UiIntent::OpenHistoryItem(item);
        }
        ui.add_space(canvas.s(8.0));
    }

    intent
}

fn render_browse(ui: &mut Ui, canvas: &Canvas) -> UiIntent {
    let mut intent = UiIntent::None;
    ui.horizontal_wrapped(|ui| {
        for &(label, query) in BROWSE_PRESETS {
            if action_btn(ui, canvas, label, false) {
                intent = UiIntent::BrowsePreset(query.to_string());
            }
        }
    });
    intent
}

fn render_diagnostics(ui: &mut Ui, canvas: &Canvas, state: &mut AppState) -> UiIntent {
    let mut intent = UiIntent::None;
    if state.modals.running_diagnostics {
        ui.label(
            egui::RichText::new("Running MovieBox self-test...")
                .font(theme::font_medium(canvas.s(26.0)))
                .color(theme::FOCUS_CYAN),
        );
    } else {
        for line in &state.modals.diagnostics_lines {
            ui.label(
                egui::RichText::new(line)
                    .font(theme::font_regular(canvas.s(22.0)))
                    .color(theme::TEXT_WHITE),
            );
        }
        ui.add_space(canvas.s(16.0));
        ui.horizontal(|ui| {
            if action_btn(ui, canvas, "Re-Run Self-Test", false) {
                intent = UiIntent::RunDiagnostics;
            }
            if action_btn(ui, canvas, "Export to Documents", true) {
                intent = UiIntent::ExportDiagnostics;
            }
        });
    }
    intent
}

fn render_updater(ui: &mut Ui, canvas: &Canvas, state: &mut AppState) -> UiIntent {
    let mut intent = UiIntent::None;
    if let Some(status) = &state.modals.update_status {
        ui.label(
            egui::RichText::new(status)
                .font(theme::font_medium(canvas.s(24.0)))
                .color(theme::FOCUS_CYAN),
        );
        ui.add_space(canvas.s(12.0));
    }
    if let Some(rel) = &state.modals.pending_update {
        ui.label(
            egui::RichText::new(format!("{} ({})", rel.title, rel.tag_name))
                .font(theme::font_bold(canvas.s(30.0)))
                .color(theme::TEXT_WHITE),
        );
        ui.label(
            egui::RichText::new(format!(
                "Package: {} ({})  •  SHA-256 verification: {}",
                rel.asset.name,
                format_bytes(rel.asset.size_bytes),
                if rel.checksums_url.is_some() {
                    "Available"
                } else {
                    "Missing (blocked)"
                }
            ))
            .font(theme::font_regular(canvas.s(22.0)))
            .color(theme::TEXT_MUTED),
        );
        if !rel.notes.is_empty() {
            ui.add_space(canvas.s(12.0));
            ui.label(
                egui::RichText::new(&rel.notes)
                    .font(theme::font_regular(canvas.s(21.0)))
                    .color(theme::TEXT_MUTED),
            );
        }
        ui.add_space(canvas.s(18.0));
        if action_btn(ui, canvas, "Download & Verify SHA-256", true) {
            intent = UiIntent::InstallPendingUpdate;
        }
    } else if action_btn(ui, canvas, "Check GitHub Releases Now", true) {
        intent = UiIntent::CheckForUpdates;
    }
    intent
}

/// Needs a second click (within 10 s) before reporting `true`.
fn confirm_btn(
    ui: &mut Ui,
    canvas: &Canvas,
    state: &mut AppState,
    key: &'static str,
    label: &str,
) -> bool {
    let armed_for = state
        .modals
        .pending_confirm
        .filter(|(k, at)| *k == key && at.elapsed().as_secs() < 10)
        .map(|(_, at)| at.elapsed());
    let text = if armed_for.is_some() {
        format!("Click again to confirm: {label}")
    } else {
        label.to_string()
    };
    if !action_btn(ui, canvas, &text, false) {
        return false;
    }
    match armed_for {
        // Ignore the second half of an accidental double-click.
        Some(age) if age.as_millis() >= 600 => {
            state.modals.pending_confirm = None;
            true
        }
        Some(_) => false,
        None => {
            state.modals.pending_confirm = Some((key, std::time::Instant::now()));
            false
        }
    }
}

fn section_heading(ui: &mut Ui, canvas: &Canvas, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .font(theme::font_bold(canvas.s(30.0)))
            .color(theme::TEXT_MUTED),
    );
    ui.add_space(canvas.s(8.0));
}

fn action_btn(ui: &mut Ui, canvas: &Canvas, label: &str, primary: bool) -> bool {
    let btn = egui::Button::new(
        egui::RichText::new(label)
            .font(theme::font_bold(canvas.s(28.0)))
            .color(if primary {
                theme::BG_BLACK
            } else {
                theme::TEXT_WHITE
            }),
    )
    .fill(if primary {
        theme::FOCUS_CYAN
    } else {
        theme::CHIP
    })
    .stroke(egui::Stroke::new(1.5_f32, theme::LINE))
    .min_size(Vec2::new(canvas.s(160.0), canvas.s(68.0)))
    .corner_radius(canvas.radius(12.0));
    ui.add(btn).clicked()
}
