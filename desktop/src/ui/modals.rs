//! Modal dialogs for Settings, Addons & Phone Pairing, Player Picker, Download Folder,
//! DNS-over-HTTPS, Watch History, Browse Presets, Diagnostics, and Checksum-Verified Updater,
//! rendered in crisp fluid desktop dimensions.

use egui::{Color32, Rect, Sense, Stroke, Ui, Vec2};

use crate::livetv::doh::DOH_PROVIDERS;
use crate::platform::format_bytes;
use crate::state::settings::ActiveModal;
use crate::state::{AppState, UiIntent};
use crate::ui::canvas::Canvas;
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

    // Dimmed backdrop
    ui.painter().rect_filled(
        canvas.bounds,
        egui::CornerRadius::ZERO,
        Color32::from_rgba_premultiplied(0, 0, 0, 185),
    );
    let bg_resp = ui.interact(
        canvas.bounds,
        ui.id().with("modal_backdrop"),
        Sense::click(),
    );
    if bg_resp.clicked() {
        intent = UiIntent::CloseModal;
    }

    let modal_w = (canvas.width() - 64.0).clamp(440.0, 740.0);
    let wanted_h = match active {
        ActiveModal::BrowsePresets => 220.0,
        ActiveModal::AskPlayer | ActiveModal::Diagnostics => 440.0,
        _ => 620.0,
    };
    let modal_h = (canvas.height() - 64.0).clamp(360.0, 620.0).min(wanted_h);
    let modal_rect = Rect::from_center_size(canvas.bounds.center(), Vec2::new(modal_w, modal_h));
    let shadow = egui::epaint::Shadow {
        offset: [0, 18],
        blur: 48,
        spread: 0,
        color: Color32::from_black_alpha(170),
    };
    ui.painter()
        .add(shadow.as_shape(modal_rect, canvas.radius(theme::RADIUS_CARD)));
    canvas.draw_panel(
        ui.painter(),
        modal_rect,
        theme::RADIUS_CARD,
        theme::SURFACE_CONTAINER,
        Some((1.0, theme::OUTLINE_VARIANT)),
    );

    // Swallow clicks on blank dialog space so they do not close it.
    ui.interact(modal_rect, ui.id().with("modal_block"), Sense::click());

    let inner = modal_rect.shrink(22.0);
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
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
                    .font(theme::font_bold(20.0))
                    .color(theme::ON_SURFACE),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if action_btn(ui, "Close (Esc)", false) {
                    intent = UiIntent::CloseModal;
                }
            });
        });
        ui.add_space(14.0);

        egui::ScrollArea::vertical()
            .id_salt(("modal_scroll", active as u8))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let sub = match active {
                    ActiveModal::Settings => render_settings(ui, state),
                    ActiveModal::Addons => render_addons(ui, state),
                    ActiveModal::PlayerPicker => render_player_picker(ui, state),
                    ActiveModal::AskPlayer => render_ask_player(ui, state),
                    ActiveModal::DownloadFolder => render_download_folder(ui, state),
                    ActiveModal::DohSettings => render_doh(ui, state),
                    ActiveModal::History => render_history(ui, state),
                    ActiveModal::BrowsePresets => render_browse(ui),
                    ActiveModal::Diagnostics => render_diagnostics(ui, state),
                    ActiveModal::UpdatePrompt => render_updater(ui, state),
                    ActiveModal::None => UiIntent::None,
                };
                if !matches!(sub, UiIntent::None) {
                    intent = sub;
                }
            });
    });

    intent
}

fn render_settings(ui: &mut Ui, state: &mut AppState) -> UiIntent {
    let mut intent = UiIntent::None;

    settings_card(ui, "Playback & Storage", |ui| {
        let player = state.modals.selected_player.clone();
        if setting_row(ui, "Default player", &player, "Change") {
            intent = UiIntent::OpenModal(ActiveModal::PlayerPicker);
        }
        if setting_row(ui, "Download folder", "Where downloads are saved", "Change") {
            intent = UiIntent::OpenModal(ActiveModal::DownloadFolder);
        }
        if setting_row(ui, "Downloads", "Show your saved files", "Open") {
            intent = UiIntent::OpenDownloadFolder;
        }
        let mut full = state.is_fullscreen;
        if toggle_row(ui, "Fullscreen", "Shortcut: F11", &mut full) {
            intent = UiIntent::ToggleFullscreen;
        }
    });

    settings_card(ui, "Providers", |ui| {
        let c = &mut state.config;
        let mut changed = false;
        changed |= toggle_row(ui, "MovieBox", "Movies and series", &mut c.moviebox_enabled);
        changed |= toggle_row(
            ui,
            "4KHDHub",
            "High quality files",
            &mut c.fourkhdhub_enabled,
        );
        changed |= toggle_row(ui, "Dramachi", "Asian drama", &mut c.dramachi_enabled);
        changed |= toggle_row(ui, "MX Player", "Free catalogue", &mut c.mxplayer_enabled);
        changed |= toggle_row(ui, "AniFam", "Anime, sub and dub", &mut c.anifam_enabled);
        changed |= toggle_row(
            ui,
            "Stremio Addons",
            "Your installed addons",
            &mut c.addons_enabled,
        );
        changed |= toggle_row(
            ui,
            "CircleFTP (BDIX)",
            "BDIX networks only",
            &mut c.bdix_circleftp_enabled,
        );
        changed |= toggle_row(
            ui,
            "DhakaFlix (BDIX)",
            "BDIX networks only",
            &mut c.bdix_dhakaflix_enabled,
        );
        if changed {
            intent = UiIntent::SaveConfig;
        }
    });

    settings_card(ui, "Network & Addons", |ui| {
        if setting_row(
            ui,
            "Addons & sources",
            "Add, remove or set up from phone",
            "Manage",
        ) {
            intent = UiIntent::OpenModal(ActiveModal::Addons);
        }
        let doh = state.modals.doh_provider.clone();
        if setting_row(ui, "DNS-over-HTTPS", &doh, "Change") {
            intent = UiIntent::OpenModal(ActiveModal::DohSettings);
        }
    });

    settings_card(ui, "Maintenance", |ui| {
        if setting_row(
            ui,
            "Back up user data",
            "Save a copy of your data",
            "Back up",
        ) {
            intent = UiIntent::BackupDataNow;
        }
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Restore from backup")
                    .font(theme::font_medium(14.0))
                    .color(theme::ON_SURFACE),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if confirm_btn(ui, state, "restore", "Restore Backup") {
                    intent = UiIntent::RestoreDataNow;
                }
            });
        });
        if setting_row(ui, "Diagnostics", "Run a self-test", "Run") {
            intent = UiIntent::RunDiagnostics;
        }
        if setting_row(ui, "Updates", "Check GitHub releases", "Check") {
            intent = UiIntent::CheckForUpdates;
        }
    });

    intent
}

fn settings_card(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui)) {
    section_heading(ui, title);
    egui::Frame::new()
        .fill(theme::SURFACE_CONTAINER_LOW)
        .corner_radius(theme::corner_radius(theme::RADIUS_CARD))
        .inner_margin(egui::Margin::symmetric(16, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 10.0;
            body(ui);
        });
    ui.add_space(16.0);
}

fn row_text(ui: &mut Ui, title: &str, detail: &str) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.label(
            egui::RichText::new(title)
                .font(theme::font_medium(14.0))
                .color(theme::ON_SURFACE),
        );
        ui.label(
            egui::RichText::new(detail)
                .font(theme::font_regular(12.5))
                .color(theme::ON_SURFACE_VARIANT),
        );
    });
}

/// A labelled row with one button on the right.
fn setting_row(ui: &mut Ui, title: &str, detail: &str, button: &str) -> bool {
    ui.horizontal(|ui| {
        row_text(ui, title, detail);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            action_btn(ui, button, false)
        })
        .inner
    })
    .inner
}

/// A labelled on/off switch. Tab focuses it; Space or Enter flips it.
fn toggle_row(ui: &mut Ui, title: &str, detail: &str, on: &mut bool) -> bool {
    ui.horizontal(|ui| {
        row_text(ui, title, detail);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(44.0, 26.0), Sense::click());
            if resp.clicked() {
                *on = !*on;
                resp.mark_changed();
            }
            resp.widget_info(|| {
                egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, *on, title)
            });
            let t = ui.ctx().animate_bool(resp.id, *on);
            let track = if *on {
                theme::PRIMARY
            } else {
                theme::SURFACE_CONTAINER_HIGHEST
            };
            let p = ui.painter();
            p.rect_filled(rect, theme::corner_radius(13.0), track);
            let x = egui::lerp((rect.left() + 13.0)..=(rect.right() - 13.0), t);
            p.circle_filled(egui::pos2(x, rect.center().y), 10.0, theme::ON_SURFACE);
            if resp.has_focus() {
                p.circle_stroke(
                    egui::pos2(x, rect.center().y),
                    12.0,
                    Stroke::new(2.0, theme::PRIMARY_BRIGHT),
                );
            }
            resp.changed()
        })
        .inner
    })
    .inner
}

fn render_addons(ui: &mut Ui, state: &mut AppState) -> UiIntent {
    let mut intent = UiIntent::None;

    if !state.config.addons_enabled {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new(
                    "Addons search is currently disabled in Settings -> Enabled Providers.",
                )
                .font(theme::font_medium(12.5))
                .color(theme::PRIMARY),
            );
            if action_btn(ui, "Enable Addons in Search", true) {
                state.config.addons_enabled = true;
                intent = UiIntent::SaveConfig;
            }
        });
        ui.add_space(10.0);
    }

    section_heading(ui, "Install Stremio Addon by Manifest URL");
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut state.modals.new_addon_url)
                .hint_text("https://example.com/manifest.json")
                .font(theme::font_regular(13.0))
                .desired_width((ui.available_width() - 104.0).max(160.0)),
        );
        if action_btn(ui, "Install", true) && !state.modals.new_addon_url.trim().is_empty() {
            let url = state.modals.new_addon_url.trim().to_string();
            state.modals.new_addon_url.clear();
            intent = UiIntent::InstallAddonUrl(url);
        }
    });

    ui.add_space(14.0);
    section_heading(ui, "Add from Phone (One-Time Token LAN Server)");
    if let Some(info) = &state.modals.addon_server {
        ui.label(
            egui::RichText::new("Open this one-time URL on your phone (same Wi-Fi):")
                .font(theme::font_regular(12.5))
                .color(theme::ON_SURFACE_VARIANT),
        );
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(&info.url)
                .font(theme::font_mono(13.0))
                .color(theme::PRIMARY),
        );
        ui.label(
            egui::RichText::new(format!(
                "Token prefix: {}... (expires after 1 install or 10 minutes)",
                info.token_preview
            ))
            .font(theme::font_regular(11.5))
            .color(theme::OUTLINE),
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if action_btn(ui, "Copy URL", false) {
                ui.ctx().copy_text(info.url.clone());
            }
            if action_btn(ui, "Stop Server", false) {
                intent = UiIntent::StopAddonWebServer;
            }
        });
    } else if action_btn(ui, "Start Phone Pairing Server", false) {
        intent = UiIntent::StartAddonWebServer;
    }

    ui.add_space(16.0);
    section_heading(
        ui,
        &format!("Installed Addons ({})", state.modals.addons.len()),
    );
    if state.modals.addons.is_empty() {
        ui.label(
            egui::RichText::new("No Stremio addons installed yet.")
                .font(theme::font_regular(13.0))
                .color(theme::OUTLINE),
        );
    } else {
        for addon in state.modals.addons.clone() {
            ui.horizontal(|ui| {
                let status = if addon.enabled { "Enabled" } else { "Disabled" };
                ui.label(
                    egui::RichText::new(format!("{}  [{}]", addon.name, status))
                        .font(theme::font_medium(13.0))
                        .color(if addon.enabled {
                            theme::ON_SURFACE
                        } else {
                            theme::OUTLINE
                        }),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if action_btn(ui, "Remove", false) {
                        intent = UiIntent::RemoveAddon(addon.manifest_url.clone());
                    }
                    if action_btn(ui, if addon.enabled { "Disable" } else { "Enable" }, false) {
                        intent = UiIntent::ToggleAddon(addon.manifest_url.clone());
                    }
                });
            });
            ui.add_space(6.0);
        }
    }

    intent
}

fn render_player_picker(ui: &mut Ui, state: &mut AppState) -> UiIntent {
    let mut intent = UiIntent::None;

    section_heading(ui, "Choose Default Video Player");
    for (id, label) in state.modals.detected_players.clone() {
        let active = state.modals.selected_player.eq_ignore_ascii_case(&id);
        let btn = egui::Button::new(
            egui::RichText::new(&label)
                .font(theme::font_medium(13.5))
                .color(if active {
                    theme::ON_PRIMARY
                } else {
                    theme::ON_SURFACE
                }),
        )
        .fill(if active {
            theme::PRIMARY
        } else {
            theme::SURFACE_CONTAINER_LOW
        })
        .stroke(Stroke::new(
            1.0,
            if active {
                theme::PRIMARY
            } else {
                theme::OUTLINE_VARIANT
            },
        ))
        .min_size(Vec2::new(ui.available_width(), 34.0))
        .corner_radius(theme::corner_radius(theme::RADIUS_CONTROL));
        if ui.add(btn).clicked() {
            state.modals.selected_player = id;
        }
        ui.add_space(6.0);
    }

    ui.add_space(10.0);
    section_heading(
        ui,
        "Custom Player Command (optional, supports {url} and {sub})",
    );
    ui.add(
        egui::TextEdit::singleline(&mut state.modals.custom_player_cmd)
            .hint_text("mpv --fs \"{url}\"")
            .font(theme::font_mono(12.5))
            .desired_width(ui.available_width()),
    );
    ui.add_space(12.0);
    if action_btn(ui, "Save Player Preference", true) {
        intent = UiIntent::SavePlayerChoice(
            state.modals.selected_player.clone(),
            state.modals.custom_player_cmd.clone(),
        );
    }

    intent
}

fn render_ask_player(ui: &mut Ui, state: &mut AppState) -> UiIntent {
    let mut intent = UiIntent::None;

    section_heading(ui, "Pick a player for this playback");
    let choices: Vec<(String, String)> = state
        .modals
        .detected_players
        .iter()
        .filter(|(id, _)| !id.eq_ignore_ascii_case("ask"))
        .cloned()
        .collect();

    if choices.is_empty() {
        ui.label(
            egui::RichText::new("Detecting installed players…")
                .font(theme::font_regular(13.5))
                .color(theme::ON_SURFACE_VARIANT),
        );
        return intent;
    }

    for (id, label) in choices {
        let btn = egui::Button::new(
            egui::RichText::new(label)
                .font(theme::font_medium(13.5))
                .color(theme::ON_SURFACE),
        )
        .fill(theme::SURFACE_CONTAINER_LOW)
        .stroke(Stroke::new(1.0, theme::OUTLINE_VARIANT))
        .min_size(Vec2::new(ui.available_width(), 34.0))
        .corner_radius(theme::corner_radius(theme::RADIUS_CONTROL));
        if ui.add(btn).clicked() {
            intent = UiIntent::ConfirmAskPlayer(id);
        }
        ui.add_space(6.0);
    }

    intent
}

fn render_download_folder(ui: &mut Ui, state: &mut AppState) -> UiIntent {
    let mut intent = UiIntent::None;

    section_heading(ui, "Detected Local & Removable Drives");
    for choice in state.modals.storage_choices.clone() {
        let free = choice
            .free_bytes
            .map(format_bytes)
            .unwrap_or_else(|| "unknown free".to_string());
        let path_str = choice.path.to_string_lossy().into_owned();
        let active = state.modals.custom_download_dir == path_str;
        let btn = egui::Button::new(
            egui::RichText::new(format!("{}  —  {} ({free} free)", choice.label, path_str))
                .font(theme::font_medium(12.5))
                .color(if active {
                    theme::ON_PRIMARY
                } else {
                    theme::ON_SURFACE
                }),
        )
        .fill(if active {
            theme::PRIMARY
        } else {
            theme::SURFACE_CONTAINER_LOW
        })
        .stroke(Stroke::new(
            1.0,
            if active {
                theme::PRIMARY
            } else {
                theme::OUTLINE_VARIANT
            },
        ))
        .min_size(Vec2::new(ui.available_width(), 34.0))
        .corner_radius(theme::corner_radius(theme::RADIUS_CONTROL));
        if ui.add(btn).clicked() {
            state.modals.custom_download_dir = path_str;
        }
        ui.add_space(6.0);
    }

    ui.add_space(10.0);
    section_heading(ui, "Custom Download Path");
    ui.add(
        egui::TextEdit::singleline(&mut state.modals.custom_download_dir)
            .hint_text("Leave blank for default Downloads/MovieBox")
            .font(theme::font_mono(12.5))
            .desired_width(ui.available_width()),
    );
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        if action_btn(ui, "Save Folder", true) {
            intent = UiIntent::SaveDownloadDir(state.modals.custom_download_dir.clone());
        }
        if action_btn(ui, "Open Folder", false) {
            intent = UiIntent::OpenDownloadFolder;
        }
    });

    intent
}

fn render_doh(ui: &mut Ui, state: &mut AppState) -> UiIntent {
    let mut intent = UiIntent::None;

    section_heading(ui, "Select DNS-over-HTTPS Provider");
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
                .font(theme::font_medium(13.0))
                .color(if active {
                    theme::ON_PRIMARY
                } else {
                    theme::ON_SURFACE
                }),
        )
        .fill(if active {
            theme::PRIMARY
        } else {
            theme::SURFACE_CONTAINER_LOW
        })
        .stroke(Stroke::new(
            1.0,
            if active {
                theme::PRIMARY
            } else {
                theme::OUTLINE_VARIANT
            },
        ))
        .min_size(Vec2::new(ui.available_width(), 34.0))
        .corner_radius(theme::corner_radius(theme::RADIUS_CONTROL));
        if ui.add(btn).clicked() {
            state.modals.doh_provider = prov.id.to_string();
        }
        ui.add_space(6.0);
    }

    ui.add_space(10.0);
    section_heading(ui, "Custom DoH Endpoint (https://... only)");
    ui.add(
        egui::TextEdit::singleline(&mut state.modals.doh_custom_url)
            .hint_text("https://dns.example.com/dns-query")
            .font(theme::font_mono(12.5))
            .desired_width(ui.available_width()),
    );
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        if action_btn(ui, "Save DoH Settings", true) {
            intent = UiIntent::SaveDohSettings(
                state.modals.doh_provider.clone(),
                state.modals.doh_custom_url.clone(),
            );
        }
        let bench_label = if state.modals.doh_benchmarking {
            "Benchmarking…"
        } else {
            "Benchmark Latency"
        };
        if action_btn(ui, bench_label, false) && !state.modals.doh_benchmarking {
            intent = UiIntent::RunDohBenchmark;
        }
    });

    intent
}

fn render_history(ui: &mut Ui, state: &mut AppState) -> UiIntent {
    let mut intent = UiIntent::None;

    if state.history_items.is_empty() {
        ui.label(
            egui::RichText::new("Your watch history is empty.")
                .font(theme::font_regular(13.5))
                .color(theme::OUTLINE),
        );
        return intent;
    }

    if confirm_btn(ui, state, "clear_history", "Clear Watch History") {
        return UiIntent::ClearWatchHistory;
    }
    ui.add_space(10.0);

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
                .font(theme::font_medium(13.0))
                .color(theme::ON_SURFACE),
        )
        .fill(theme::SURFACE_CONTAINER_LOW)
        .stroke(Stroke::new(1.0, theme::OUTLINE_VARIANT))
        .truncate()
        .min_size(Vec2::new((ui.available_width() - 90.0).max(120.0), 34.0))
        .corner_radius(theme::corner_radius(theme::RADIUS_CONTROL));
        ui.horizontal(|ui| {
            let remove = ui.add(egui::Button::new("Remove").min_size(Vec2::new(76.0, 34.0)));
            if remove.clicked() {
                use moviebox_tui::providers::models::ProviderKind;
                let provider =
                    ProviderKind::parse(&item.provider).unwrap_or(ProviderKind::MovieBox);
                intent = UiIntent::RemoveHistory(provider, item.subject_id.clone());
            }
            if ui.add(btn).clicked() {
                intent = UiIntent::OpenHistoryItem(item.clone());
            }
        });
        ui.add_space(6.0);
    }

    intent
}

fn render_browse(ui: &mut Ui) -> UiIntent {
    let mut intent = UiIntent::None;
    ui.horizontal_wrapped(|ui| {
        for &(label, query) in BROWSE_PRESETS {
            if action_btn(ui, label, false) {
                intent = UiIntent::BrowsePreset(query.to_string());
            }
        }
    });
    intent
}

fn render_diagnostics(ui: &mut Ui, state: &mut AppState) -> UiIntent {
    let mut intent = UiIntent::None;
    if state.modals.running_diagnostics {
        ui.label(
            egui::RichText::new("Running MovieBox self-test…")
                .font(theme::font_medium(13.5))
                .color(theme::PRIMARY),
        );
    } else {
        for line in &state.modals.diagnostics_lines {
            ui.label(
                egui::RichText::new(line)
                    .font(theme::font_mono(12.0))
                    .color(theme::ON_SURFACE_VARIANT),
            );
        }
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if action_btn(ui, "Re-Run Self-Test", false) {
                intent = UiIntent::RunDiagnostics;
            }
            if action_btn(ui, "Export to Documents", true) {
                intent = UiIntent::ExportDiagnostics;
            }
        });
    }
    intent
}

fn render_updater(ui: &mut Ui, state: &mut AppState) -> UiIntent {
    let mut intent = UiIntent::None;
    if let Some(status) = &state.modals.update_status {
        ui.label(
            egui::RichText::new(status)
                .font(theme::font_medium(13.0))
                .color(theme::PRIMARY),
        );
        ui.add_space(8.0);
    }
    if let Some(rel) = &state.modals.pending_update {
        ui.label(
            egui::RichText::new(format!("{} ({})", rel.title, rel.tag_name))
                .font(theme::font_bold(16.0))
                .color(theme::ON_SURFACE),
        );
        ui.label(
            egui::RichText::new(format!(
                "Package: {} ({})  ·  SHA-256 verification: {}",
                rel.asset.name,
                format_bytes(rel.asset.size_bytes),
                if rel.checksums_url.is_some() {
                    "Available"
                } else {
                    "Missing (blocked)"
                }
            ))
            .font(theme::font_mono(12.0))
            .color(theme::ON_SURFACE_VARIANT),
        );
        if !rel.notes.is_empty() {
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new(&rel.notes)
                    .font(theme::font_regular(12.5))
                    .color(theme::ON_SURFACE_VARIANT),
            );
        }
        ui.add_space(12.0);
        if action_btn(ui, "Download & Verify SHA-256", true) {
            intent = UiIntent::InstallPendingUpdate;
        }
    } else if action_btn(ui, "Check GitHub Releases Now", true) {
        intent = UiIntent::CheckForUpdates;
    }
    intent
}

/// Needs a second click (within 10 s) before reporting `true`.
fn confirm_btn(ui: &mut Ui, state: &mut AppState, key: &'static str, label: &str) -> bool {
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
    if !action_btn(ui, &text, false) {
        return false;
    }
    match armed_for {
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

fn section_heading(ui: &mut Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .font(theme::font_bold(13.5))
            .color(theme::ON_SURFACE_VARIANT),
    );
    ui.add_space(6.0);
}

fn action_btn(ui: &mut Ui, label: &str, primary: bool) -> bool {
    let btn = egui::Button::new(
        egui::RichText::new(label)
            .font(theme::font_medium(12.5))
            .color(if primary {
                theme::ON_PRIMARY
            } else {
                theme::ON_SURFACE
            }),
    )
    .fill(if primary {
        theme::PRIMARY
    } else {
        theme::SURFACE_CONTAINER_LOW
    })
    .stroke(Stroke::new(
        1.0,
        if primary {
            theme::PRIMARY
        } else {
            theme::OUTLINE_VARIANT
        },
    ))
    .min_size(Vec2::new(88.0, 32.0))
    .corner_radius(theme::corner_radius(theme::RADIUS_CONTROL));
    ui.add(btn).clicked()
}
