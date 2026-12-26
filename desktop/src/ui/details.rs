//! Details screen rendered onto the 2576x1449 scaled design canvas.
//! Poster left; title, metadata, description, Play / Favorite / Download / Player buttons,
//! season / episode / language chips, Source / Quality / Language stream filters, and stream list.

use egui::{Align2, Pos2, Rect, Sense, Ui, Vec2};

use crate::media::images::ImageCache;
use crate::platform::format_bytes;
use crate::state::details::{quality_bucket, FilterKind};
use crate::state::settings::ActiveModal;
use crate::state::{AppState, UiIntent};
use crate::ui::canvas::{Canvas, DESIGN_H, DESIGN_W};
use crate::ui::icons;
use crate::ui::theme;

pub fn render(
    ui: &mut Ui,
    canvas: &Canvas,
    state: &mut AppState,
    images: &mut ImageCache,
) -> UiIntent {
    let mut intent = UiIntent::None;
    let painter = &ui.painter().clone();

    // Background fill
    painter.rect_filled(canvas.bounds, egui::CornerRadius::ZERO, theme::BG_BLACK);

    let Some(det_state) = state.details.clone() else {
        return UiIntent::Back;
    };

    // --- Top bar ---
    let back_rect = canvas.rect(72.0, 44.0, 74.0, 74.0);
    let back_resp = ui.interact(back_rect, ui.id().with("det_back"), Sense::click());
    canvas.draw_panel(
        painter,
        back_rect,
        37.0,
        if back_resp.hovered() {
            theme::TAB_ACTIVE
        } else {
            theme::CHIP
        },
        Some((2.0, theme::LINE)),
    );
    icons::draw_back_arrow(
        painter,
        back_rect.center(),
        canvas.s(36.0),
        theme::TEXT_WHITE,
    );
    if back_resp.clicked() {
        intent = UiIntent::Back;
    }

    canvas.draw_text_ellipsis(
        painter,
        canvas.pos(172.0, 81.0),
        Align2::LEFT_CENTER,
        det_state.details.id.provider.label(),
        theme::font_bold(canvas.s(26.0)),
        theme::FOCUS_CYAN,
        400.0,
    );

    canvas.draw_text_ellipsis(
        painter,
        canvas.pos(600.0, 81.0),
        Align2::LEFT_CENTER,
        "Left/Right episode  [ ] season  L language  S/Q/K filters  C clear  F fav  D download",
        theme::font_regular(canvas.s(20.0)),
        theme::TEXT_MUTED,
        940.0,
    );

    if let Some(status) = &state.download_status {
        let cancel_rect = canvas.rect(DESIGN_W - 980.0, 56.0, 900.0, 50.0);
        if ui
            .interact(cancel_rect, ui.id().with("det_dl_cancel"), Sense::click())
            .clicked()
        {
            intent = UiIntent::CancelDownload;
        }
        let status = format!("{status}  (X or click to cancel)");
        canvas.draw_text_ellipsis(
            painter,
            canvas.pos(DESIGN_W - 80.0, 81.0),
            Align2::RIGHT_CENTER,
            &status,
            theme::font_medium(canvas.s(24.0)),
            theme::FOCUS_CYAN,
            900.0,
        );
    }

    // --- Left Poster Column ---
    let poster_rect = canvas.rect(72.0, 152.0, 440.0, 660.0);
    canvas.draw_panel(
        painter,
        poster_rect,
        18.0,
        theme::PANEL,
        Some((2.0, theme::LINE)),
    );
    if let Some(url) = det_state.details.poster_url.as_deref() {
        if let Some(tex) = images.get_or_request(ui.ctx(), url) {
            canvas.draw_image_cover(painter, &tex, poster_rect, 18.0);
        }
    }

    // IMDb Rating badge on poster
    if let Some(rating) = det_state
        .details
        .imdb_rating
        .as_deref()
        .filter(|s| !s.is_empty())
    {
        let badge = canvas.rect(384.0, 174.0, 108.0, 46.0);
        canvas.draw_panel(painter, badge, 10.0, theme::BADGE_BG, None);
        icons::draw_star(
            painter,
            Pos2::new(badge.min.x + canvas.s(24.0), badge.center().y),
            canvas.s(11.0),
            theme::TEXT_WHITE,
        );
        painter.text(
            Pos2::new(badge.min.x + canvas.s(42.0), badge.center().y),
            Align2::LEFT_CENTER,
            rating,
            theme::font_bold(canvas.s(22.0)),
            theme::TEXT_WHITE,
        );
    }

    // --- Right Metadata & Controls Column ---
    let rx = 564.0;
    let rw = DESIGN_W - rx - 72.0;

    canvas.draw_text_ellipsis(
        painter,
        canvas.pos(rx, 156.0),
        Align2::LEFT_TOP,
        &det_state.details.title,
        theme::font_bold(canvas.s(54.0)),
        theme::TEXT_WHITE,
        rw,
    );

    // Metadata line
    let mut meta_parts = Vec::new();
    if let Some(y) = det_state.details.year.as_deref().filter(|s| !s.is_empty()) {
        meta_parts.push(y.to_string());
    }
    if let Some(d) = det_state
        .details
        .duration
        .as_deref()
        .filter(|s| !s.is_empty())
    {
        meta_parts.push(d.to_string());
    }
    meta_parts.push(if det_state.details.is_series() {
        "Series".to_string()
    } else {
        "Movie".to_string()
    });
    if !det_state.details.genres.is_empty() {
        meta_parts.push(det_state.details.genres.join(", "));
    }
    canvas.draw_text_ellipsis(
        painter,
        canvas.pos(rx, 230.0),
        Align2::LEFT_TOP,
        &meta_parts.join("  •  "),
        theme::font_medium(canvas.s(26.0)),
        theme::TEXT_MUTED,
        rw,
    );

    // Description (wrapped cleanly inside a bounded rect)
    if let Some(desc) = det_state
        .details
        .description
        .as_deref()
        .filter(|s| !s.is_empty())
    {
        let desc_rect = canvas.rect(rx, 276.0, rw, 128.0);
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(desc_rect), |ui| {
            ui.label(
                egui::RichText::new(desc)
                    .font(theme::font_regular(canvas.s(24.0)))
                    .color(theme::TEXT_MUTED),
            );
        });
    }

    // --- Action Buttons Row: Play, Favorite, Download, Player ---
    let btn_y = 418.0;
    let btn_h = 68.0;
    let fav_label = if det_state.is_favorite {
        "Favorited"
    } else {
        "Favorite"
    };
    let buttons = [
        ("Play", true),
        (fav_label, false),
        ("Download", false),
        ("Player", false),
    ];
    let mut bx = rx;
    for (idx, (label, primary)) in buttons.iter().enumerate() {
        let bw = if idx == 0 { 220.0 } else { 230.0 };
        let rect = canvas.rect(bx, btn_y, bw, btn_h);
        let resp = ui.interact(rect, ui.id().with(("det_btn", idx)), Sense::click());
        let focused =
            resp.hovered() || (det_state.button_index == idx && !det_state.loading_streams);
        let fill = if *primary {
            theme::FOCUS_CYAN
        } else if focused {
            theme::TAB_ACTIVE
        } else {
            theme::CHIP
        };
        let text_col = if *primary {
            theme::BG_BLACK
        } else {
            theme::TEXT_WHITE
        };
        let stroke = if focused && !*primary {
            Some((2.5, theme::FOCUS_CYAN))
        } else {
            Some((1.5, theme::LINE))
        };
        canvas.draw_panel(painter, rect, 14.0, fill, stroke);
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            *label,
            theme::font_bold(canvas.s(26.0)),
            text_col,
        );
        if resp.clicked() {
            match idx {
                0 => {
                    if let Some(rel) = det_state.selected_release().cloned() {
                        intent = UiIntent::PlayRelease(rel);
                    }
                }
                1 => intent = UiIntent::ToggleFavoriteCurrent,
                2 => {
                    if let Some(rel) = det_state.selected_release().cloned() {
                        intent = UiIntent::DownloadRelease(rel);
                    }
                }
                3 => intent = UiIntent::OpenModal(ActiveModal::PlayerPicker),
                _ => {}
            }
        }
        bx += bw + 20.0;
    }

    // --- Season / Episode / Language Chips ---
    let mut cur_y = 510.0;
    if !det_state.details.seasons.is_empty() {
        let chip_rect = canvas.rect(rx, cur_y, rw, 54.0);
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(chip_rect), |ui| {
            egui::ScrollArea::horizontal()
                .id_salt("det_seasons_scroll")
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (i, s) in det_state.details.seasons.iter().enumerate() {
                            let active = i == det_state.season_index;
                            let btn = egui::Button::new(
                                egui::RichText::new(format!("Season {}", s.number))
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
                            .corner_radius(canvas.radius(12.0));
                            if ui.add(btn).clicked() {
                                intent = UiIntent::SelectSeason(i);
                            }
                        }
                    });
                });
        });
        cur_y += 62.0;

        if let Some(season) = det_state.details.seasons.get(det_state.season_index) {
            let ep_rect = canvas.rect(rx, cur_y, rw, 54.0);
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(ep_rect), |ui| {
                egui::ScrollArea::horizontal()
                    .id_salt("det_episodes_scroll")
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for (i, ep) in season.episodes.iter().enumerate() {
                                let active = i == det_state.episode_index;
                                let btn = egui::Button::new(
                                    egui::RichText::new(format!("E{:02}", ep.number))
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
                                .corner_radius(canvas.radius(12.0));
                                if ui.add(btn).clicked() {
                                    intent = UiIntent::SelectEpisode(i);
                                }
                            }
                        });
                    });
            });
            cur_y += 62.0;
        }
    }

    if det_state.details.dubs.len() > 1 {
        let lang_rect = canvas.rect(rx, cur_y, rw, 54.0);
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(lang_rect), |ui| {
            egui::ScrollArea::horizontal()
                .id_salt("det_langs_scroll")
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (i, dub) in det_state.details.dubs.iter().enumerate() {
                            let active = i == det_state.language_index;
                            let btn = egui::Button::new(
                                egui::RichText::new(&dub.label)
                                    .font(theme::font_medium(canvas.s(21.0)))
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
                            .corner_radius(canvas.radius(12.0));
                            if ui.add(btn).clicked() {
                                intent = UiIntent::SelectLanguage(i);
                            }
                        }
                    });
                });
        });
        cur_y += 62.0;
    }

    // --- Stream Filter Bar (Source / Quality / Language) ---
    let filter_y = cur_y.max(640.0);
    let filter_rect = canvas.rect(rx, filter_y, rw, 56.0);
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(filter_rect), |ui| {
        ui.horizontal(|ui| {
            for kind in [
                FilterKind::Source,
                FilterKind::Quality,
                FilterKind::Language,
            ] {
                let current_val = match kind {
                    FilterKind::Source => det_state.filter.source.as_deref(),
                    FilterKind::Quality => det_state.filter.quality.as_deref(),
                    FilterKind::Language => det_state.filter.language.as_deref(),
                };
                let label = match current_val {
                    Some(v) => format!("{}: {v}", kind.label()),
                    None => format!("{}: All", kind.label()),
                };
                let is_open = det_state.open_filter == Some(kind);
                let btn = egui::Button::new(
                    egui::RichText::new(label)
                        .font(theme::font_medium(canvas.s(21.0)))
                        .color(if current_val.is_some() || is_open {
                            theme::FOCUS_CYAN
                        } else {
                            theme::TEXT_WHITE
                        }),
                )
                .fill(theme::PANEL)
                .stroke(egui::Stroke::new(
                    1.5_f32,
                    if is_open {
                        theme::FOCUS_CYAN
                    } else {
                        theme::LINE
                    },
                ))
                .corner_radius(canvas.radius(10.0));
                if ui.add(btn).clicked() {
                    if let Some(ds) = state.details.as_mut() {
                        ds.open_filter = if ds.open_filter == Some(kind) {
                            None
                        } else {
                            Some(kind)
                        };
                    }
                }
            }
            if det_state.filter.is_active() {
                let clr = egui::Button::new(
                    egui::RichText::new("Clear")
                        .font(theme::font_medium(canvas.s(20.0)))
                        .color(theme::TEXT_MUTED),
                )
                .fill(theme::CHIP)
                .corner_radius(canvas.radius(10.0));
                if ui.add(clr).clicked() {
                    intent = UiIntent::ClearStreamFilters;
                }
            }
        });
    });

    // Expanded filter option strip when a filter pill is open
    let mut list_y = filter_y + 66.0;
    if let Some(open_kind) = det_state.open_filter {
        let opts = det_state.filter_options(open_kind);
        let opt_rect = canvas.rect(rx, list_y, rw, 52.0);
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(opt_rect), |ui| {
            egui::ScrollArea::horizontal()
                .id_salt("det_filter_opts")
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (val, label, count) in opts {
                            let btn = egui::Button::new(
                                egui::RichText::new(format!("{label} ({count})"))
                                    .font(theme::font_regular(canvas.s(20.0)))
                                    .color(theme::TEXT_WHITE),
                            )
                            .fill(theme::CHIP)
                            .corner_radius(canvas.radius(10.0));
                            if ui.add(btn).clicked() {
                                intent = UiIntent::SetStreamFilter(open_kind, val);
                                if let Some(ds) = state.details.as_mut() {
                                    ds.open_filter = None;
                                }
                            }
                        }
                    });
                });
        });
        list_y += 58.0;
    }

    // --- Stream List ---
    let list_h = (DESIGN_H - list_y - 44.0).max(200.0);
    let list_rect = canvas.rect(rx, list_y, rw, list_h);
    canvas.draw_panel(
        painter,
        list_rect,
        16.0,
        theme::PANEL_DARK,
        Some((1.5, theme::LINE)),
    );

    let inner_rect = list_rect.shrink(canvas.s(16.0));
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner_rect), |ui| {
        if det_state.loading_streams {
            ui.label(
                egui::RichText::new("Loading streams...")
                    .font(theme::font_medium(canvas.s(26.0)))
                    .color(theme::TEXT_MUTED),
            );
            return;
        }
        if let Some(err) = &det_state.error {
            ui.label(
                egui::RichText::new(err)
                    .font(theme::font_medium(canvas.s(24.0)))
                    .color(theme::LIVE_RED),
            );
            return;
        }

        let visible = det_state.filtered_stream_indices();
        if visible.is_empty() {
            ui.label(
                egui::RichText::new(
                    "No matching streams found. Try clearing filters or switching provider.",
                )
                .font(theme::font_regular(canvas.s(24.0)))
                .color(theme::TEXT_MUTED),
            );
            return;
        }

        egui::ScrollArea::vertical()
            .id_salt("det_streams_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (vis_idx, &orig_idx) in visible.iter().enumerate() {
                    let Some(rel) = det_state.streams.get(orig_idx) else {
                        continue;
                    };
                    let selected = vis_idx == det_state.stream_index;
                    let row_h = canvas.s(86.0);
                    let (row_rect, resp) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), row_h),
                        Sense::click(),
                    );
                    let p = ui.painter();
                    let stroke = if selected || resp.hovered() {
                        Some((2.5, theme::FOCUS_CYAN))
                    } else {
                        Some((1.0, theme::LINE))
                    };
                    canvas.draw_panel(
                        p,
                        row_rect,
                        12.0,
                        if selected { theme::CHIP } else { theme::PANEL },
                        stroke,
                    );

                    // Quality badge
                    let q_text = quality_bucket(rel);
                    let q_rect = Rect::from_min_size(
                        Pos2::new(
                            row_rect.min.x + canvas.s(18.0),
                            row_rect.center().y - canvas.s(20.0),
                        ),
                        Vec2::new(canvas.s(110.0), canvas.s(40.0)),
                    );
                    canvas.draw_panel(p, q_rect, 8.0, theme::TAB_ACTIVE, None);
                    p.text(
                        q_rect.center(),
                        Align2::CENTER_CENTER,
                        &q_text,
                        theme::font_bold(canvas.s(21.0)),
                        theme::FOCUS_CYAN,
                    );

                    // Source + filename + metadata
                    let tx = q_rect.max.x + canvas.s(20.0);
                    let mut meta = vec![rel.source_label().to_string()];
                    if let Some(sz) = rel.size_bytes.filter(|&b| b > 0) {
                        meta.push(format_bytes(sz));
                    }
                    if let Some(codec) = rel.codec.as_deref().filter(|s| !s.is_empty()) {
                        meta.push(codec.to_string());
                    }
                    if let Some(lang) = rel.language.as_deref().filter(|s| !s.is_empty()) {
                        meta.push(lang.to_string());
                    }

                    canvas.draw_text_ellipsis(
                        p,
                        Pos2::new(tx, row_rect.min.y + canvas.s(26.0)),
                        Align2::LEFT_CENTER,
                        &meta.join("  •  "),
                        theme::font_bold(canvas.s(23.0)),
                        theme::TEXT_WHITE,
                        (row_rect.width() / canvas.scale) - 340.0,
                    );
                    canvas.draw_text_ellipsis(
                        p,
                        Pos2::new(tx, row_rect.min.y + canvas.s(58.0)),
                        Align2::LEFT_CENTER,
                        &rel.filename,
                        theme::font_regular(canvas.s(19.0)),
                        theme::TEXT_MUTED,
                        (row_rect.width() / canvas.scale) - 340.0,
                    );

                    // Right-side Download button
                    let dl_rect = Rect::from_min_size(
                        Pos2::new(
                            row_rect.max.x - canvas.s(146.0),
                            row_rect.center().y - canvas.s(22.0),
                        ),
                        Vec2::new(canvas.s(128.0), canvas.s(44.0)),
                    );
                    let dl_resp = ui.interact(
                        dl_rect,
                        ui.id().with(("det_dl_stream", orig_idx)),
                        Sense::click(),
                    );
                    canvas.draw_panel(
                        p,
                        dl_rect,
                        10.0,
                        if dl_resp.hovered() {
                            theme::TAB_ACTIVE
                        } else {
                            theme::CHIP
                        },
                        Some((1.5, theme::LINE)),
                    );
                    p.text(
                        dl_rect.center(),
                        Align2::CENTER_CENTER,
                        "Download",
                        theme::font_medium(canvas.s(19.0)),
                        theme::TEXT_WHITE,
                    );

                    if dl_resp.clicked() {
                        intent = UiIntent::DownloadRelease(rel.clone());
                    } else if resp.clicked() {
                        if let Some(ds) = state.details.as_mut() {
                            ds.stream_index = vis_idx;
                        }
                        intent = UiIntent::PlayRelease(rel.clone());
                    }

                    if selected && det_state.scroll_to_focus {
                        resp.scroll_to_me(Some(egui::Align::Center));
                        if let Some(ds) = state.details.as_mut() {
                            ds.scroll_to_focus = false;
                        }
                    }

                    ui.add_space(canvas.s(10.0));
                }
            });
    });

    intent
}
