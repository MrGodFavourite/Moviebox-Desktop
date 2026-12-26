//! Details screen rendered onto the 2576x1449 scaled design canvas.
//! Poster left; title, metadata, description, Play / Favorite / Download / Player buttons,
//! season / episode / language chips, Source / Quality / Language stream filters, and stream list.

use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use moviebox_tui::providers::models::{ProviderKind, Release};
use moviebox_tui::tui::widgets::extract_nuvio_badges;

use crate::media::images::ImageCache;
use crate::platform::format_bytes;
use crate::state::details::{quality_bucket, DetailsZone, FilterKind};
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

    let hints_w = if state.download_status.is_some() {
        (DESIGN_W - 980.0 - 600.0 - 24.0).max(200.0)
    } else {
        1380.0
    };
    canvas.draw_text_ellipsis(
        painter,
        canvas.pos(600.0, 81.0),
        Align2::LEFT_CENTER,
        "Up/Down move   Enter select   Left/Right episode   [ ] season   L language   S/Q/K filters   C clear   F fav   D download",
        theme::font_regular(canvas.s(19.0)),
        theme::TEXT_MUTED,
        hints_w,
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
            ui.set_clip_rect(desc_rect);
            egui::ScrollArea::vertical()
                .id_salt("det_desc_scroll")
                .max_height(desc_rect.height())
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(desc)
                            .font(theme::font_regular(canvas.s(24.0)))
                            .color(theme::TEXT_MUTED),
                    );
                });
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
        let focused = resp.hovered()
            || (det_state.zone == DetailsZone::Buttons && det_state.button_index == idx);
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
        let stroke = if focused && *primary {
            Some((4.0, theme::TEXT_WHITE))
        } else if focused {
            Some((3.0, theme::FOCUS_CYAN))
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
                            let resp = ui.add(btn);
                            if active && det_state.scroll_chips_to_focus {
                                resp.scroll_to_me(Some(egui::Align::Center));
                            }
                            if resp.clicked() {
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
                                let resp = ui.add(btn);
                                if active && det_state.scroll_chips_to_focus {
                                    resp.scroll_to_me(Some(egui::Align::Center));
                                }
                                if resp.clicked() {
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
                            let resp = ui.add(btn);
                            if active && det_state.scroll_chips_to_focus {
                                resp.scroll_to_me(Some(egui::Align::Center));
                            }
                            if resp.clicked() {
                                intent = UiIntent::SelectLanguage(i);
                            }
                        }
                    });
                });
        });
        cur_y += 62.0;
    }

    if det_state.scroll_chips_to_focus {
        if let Some(ds) = state.details.as_mut() {
            ds.scroll_chips_to_focus = false;
        }
    }

    // --- Stream Filter Bar (Source / Quality / Language) ---
    let filter_y = cur_y.max(640.0);
    {
        let mut px = rx;
        for (fi, kind) in [
            FilterKind::Source,
            FilterKind::Quality,
            FilterKind::Language,
        ]
        .into_iter()
        .enumerate()
        {
            let current_val = match kind {
                FilterKind::Source => det_state.filter.source.as_deref(),
                FilterKind::Quality => det_state.filter.quality.as_deref(),
                FilterKind::Language => det_state.filter.language.as_deref(),
            };
            let caption = kind.label().to_string();
            let value_text = current_val.unwrap_or("All").to_string();
            let narrowed = current_val.is_some();
            let is_open = det_state.open_filter == Some(kind);
            let kb_focus = det_state.zone == DetailsZone::Filters && det_state.filter_index == fi;

            let cap_font = theme::font_regular(canvas.s(21.0));
            let val_font = theme::font_bold(canvas.s(23.0));
            let cap_w = text_width(painter, canvas, &caption, cap_font.clone());
            let val_w = text_width(painter, canvas, &value_text, val_font.clone()).min(260.0);
            let w = 24.0 + cap_w + 14.0 + val_w + 18.0 + 22.0 + 20.0;
            let rect = canvas.rect(px, filter_y, w, 56.0);
            let resp = ui.interact(rect, ui.id().with(("det_filter", fi)), Sense::click());
            let hot = resp.hovered() || kb_focus || is_open;

            let fill = if narrowed {
                Color32::from_rgb(0x0C, 0x2A, 0x33)
            } else if hot {
                theme::TAB_ACTIVE
            } else {
                theme::CHIP
            };
            let stroke = if hot || narrowed {
                (if kb_focus { 3.5 } else { 2.0 }, theme::FOCUS_CYAN)
            } else {
                (1.5, theme::LINE)
            };
            canvas.draw_panel(painter, rect, 28.0, fill, Some(stroke));
            canvas.draw_text_ellipsis(
                painter,
                Pos2::new(rect.min.x + canvas.s(24.0), rect.center().y),
                Align2::LEFT_CENTER,
                &caption,
                cap_font,
                theme::TEXT_MUTED,
                cap_w + 4.0,
            );
            canvas.draw_text_ellipsis(
                painter,
                Pos2::new(rect.min.x + canvas.s(24.0 + cap_w + 14.0), rect.center().y),
                Align2::LEFT_CENTER,
                &value_text,
                val_font,
                if narrowed {
                    theme::FOCUS_CYAN
                } else {
                    theme::TEXT_WHITE
                },
                val_w + 4.0,
            );
            draw_caret(
                painter,
                Pos2::new(rect.max.x - canvas.s(30.0), rect.center().y),
                canvas.s(7.0),
                is_open,
                if hot {
                    theme::FOCUS_CYAN
                } else {
                    theme::TEXT_MUTED
                },
            );
            if resp.clicked() {
                if let Some(ds) = state.details.as_mut() {
                    ds.zone = DetailsZone::Filters;
                    ds.filter_index = fi;
                    ds.open_filter = if ds.open_filter == Some(kind) {
                        None
                    } else {
                        Some(kind)
                    };
                }
            }
            px += w + 14.0;
        }

        if det_state.filter.is_active() {
            let font = theme::font_medium(canvas.s(21.0));
            let tw = text_width(painter, canvas, "Clear filters", font.clone());
            let w = tw + 44.0;
            let rect = canvas.rect(px, filter_y, w, 56.0);
            let resp = ui.interact(rect, ui.id().with("det_filter_clear"), Sense::click());
            canvas.draw_panel(
                painter,
                rect,
                28.0,
                if resp.hovered() {
                    theme::TAB_ACTIVE
                } else {
                    egui::Color32::TRANSPARENT
                },
                Some((1.5, theme::LINE)),
            );
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "Clear filters",
                font,
                theme::TEXT_MUTED,
            );
            if resp.clicked() {
                intent = UiIntent::ClearStreamFilters;
            }
        }
    }

    // Expanded option strip when a filter pill is open
    let mut list_y = filter_y + 70.0;
    if let Some(open_kind) = det_state.open_filter {
        let opts = det_state.filter_options(open_kind);
        let current = match open_kind {
            FilterKind::Source => det_state.filter.source.clone(),
            FilterKind::Quality => det_state.filter.quality.clone(),
            FilterKind::Language => det_state.filter.language.clone(),
        };
        let strip = canvas.rect(rx, list_y, rw, 58.0);
        let font = theme::font_medium(canvas.s(21.0));
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(strip), |ui| {
            egui::ScrollArea::horizontal()
                .id_salt(("det_filter_opts", open_kind as u8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = canvas.s(12.0);
                        for (val, label, count) in opts {
                            let text = format!("{label}  {count}");
                            let active = val == current;
                            let btn = egui::Button::new(
                                egui::RichText::new(text).font(font.clone()).color(if active {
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
                            .stroke(Stroke::new(
                                1.5,
                                if active {
                                    theme::FOCUS_CYAN
                                } else {
                                    theme::LINE
                                },
                            ))
                            .min_size(Vec2::new(0.0, canvas.s(46.0)))
                            .corner_radius(canvas.radius(24.0));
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
        list_y += 66.0;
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
        if det_state.loading_streams && det_state.streams.is_empty() {
            ui.label(
                egui::RichText::new("Loading streams...")
                    .font(theme::font_medium(canvas.s(26.0)))
                    .color(theme::TEXT_MUTED),
            );
            return;
        }
        if det_state.loading_streams {
            ui.label(
                egui::RichText::new("Loading more streams...")
                    .font(theme::font_regular(canvas.s(20.0)))
                    .color(theme::FOCUS_CYAN),
            );
            ui.add_space(canvas.s(6.0));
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
                    let row_h = canvas.s(112.0);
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
                            row_rect.center().y - canvas.s(22.0),
                        ),
                        Vec2::new(canvas.s(110.0), canvas.s(44.0)),
                    );
                    canvas.draw_panel(p, q_rect, 10.0, theme::TAB_ACTIVE, None);
                    p.text(
                        q_rect.center(),
                        Align2::CENTER_CENTER,
                        &q_text,
                        theme::font_bold(canvas.s(22.0)),
                        theme::FOCUS_CYAN,
                    );

                    // Line 1: source + size. Line 2: tag chips. Line 3: file name.
                    let tx = q_rect.max.x + canvas.s(22.0);
                    let avail = (row_rect.width() / canvas.scale) - 350.0;
                    let mut meta = vec![rel.source_label().to_string()];
                    if let Some(sz) = rel.size_bytes.filter(|&b| b > 0) {
                        meta.push(format_bytes(sz));
                    }
                    canvas.draw_text_ellipsis(
                        p,
                        Pos2::new(tx, row_rect.min.y + canvas.s(24.0)),
                        Align2::LEFT_CENTER,
                        &meta.join("  •  "),
                        theme::font_bold(canvas.s(24.0)),
                        theme::TEXT_WHITE,
                        avail,
                    );

                    let mut cx = tx;
                    let chip_y = row_rect.min.y + canvas.s(58.0);
                    let chip_font = theme::font_bold(canvas.s(17.0));
                    for (text, color) in stream_chips(rel) {
                        let cw = p
                            .layout_no_wrap(text.clone(), chip_font.clone(), Color32::WHITE)
                            .size()
                            .x
                            + canvas.s(22.0);
                        if cx + cw > tx + canvas.s(avail) {
                            break;
                        }
                        let chip = Rect::from_min_size(
                            Pos2::new(cx, chip_y - canvas.s(15.0)),
                            Vec2::new(cw, canvas.s(30.0)),
                        );
                        canvas.draw_panel(p, chip, 8.0, color, None);
                        p.text(
                            chip.center(),
                            Align2::CENTER_CENTER,
                            &text,
                            chip_font.clone(),
                            theme::TEXT_WHITE,
                        );
                        cx += cw + canvas.s(8.0);
                    }

                    canvas.draw_text_ellipsis(
                        p,
                        Pos2::new(tx, row_rect.min.y + canvas.s(92.0)),
                        Align2::LEFT_CENTER,
                        &rel.filename,
                        theme::font_regular(canvas.s(19.0)),
                        theme::TEXT_MUTED,
                        avail,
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
                        22.0,
                        if dl_resp.hovered() {
                            theme::TAB_ACTIVE
                        } else {
                            theme::CHIP
                        },
                        Some((
                            1.5,
                            if dl_resp.hovered() {
                                theme::FOCUS_CYAN
                            } else {
                                theme::LINE
                            },
                        )),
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
                            ds.zone = DetailsZone::Streams;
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

/// Width of `text` in design-canvas units (fonts passed in are already scaled).
fn text_width(painter: &Painter, canvas: &Canvas, text: &str, font: FontId) -> f32 {
    painter
        .layout_no_wrap(text.to_owned(), font, Color32::WHITE)
        .size()
        .x
        / canvas.scale.max(0.01)
}

/// Small filled dropdown triangle (down when closed, up when open).
fn draw_caret(painter: &Painter, center: Pos2, r: f32, open: bool, color: Color32) {
    let pts = if open {
        vec![
            center + Vec2::new(-r, r * 0.5),
            center + Vec2::new(r, r * 0.5),
            center + Vec2::new(0.0, -r * 0.7),
        ]
    } else {
        vec![
            center + Vec2::new(-r, -r * 0.5),
            center + Vec2::new(r, -r * 0.5),
            center + Vec2::new(0.0, r * 0.7),
        ]
    };
    painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
}

/// Short provider tag shown first on every stream row (like the TV app's tags).
fn provider_tag(provider: ProviderKind) -> &'static str {
    match provider {
        ProviderKind::MovieBox => "MB",
        ProviderKind::FourKHdHub => "4KHD",
        ProviderKind::BdixCircleFtp => "CFTP",
        ProviderKind::BdixDhakaFlix => "DFLIX",
        ProviderKind::Addons => "ADDON",
        ProviderKind::Dramachi => "DRAMA",
        ProviderKind::MxPlayer => "MX",
    }
}

/// Tag chips for a stream: provider, torrent/cached, codec, source, HDR, audio, language.
fn stream_chips(rel: &Release) -> Vec<(String, Color32)> {
    let b = extract_nuvio_badges(rel);
    let mut out: Vec<(String, Color32)> = Vec::new();

    out.push((
        provider_tag(rel.provider).to_string(),
        Color32::from_rgb(0x0E, 0x5A, 0x6B),
    ));
    if rel.source_label().to_ascii_lowercase().contains("torrent") {
        out.push(("TORRENT".into(), Color32::from_rgb(0x7A, 0x3B, 0x0E)));
    }
    if b.cached {
        out.push(("CACHED".into(), Color32::from_rgb(0x14, 0x65, 0x3A)));
    }
    if let Some(w) = b.warning {
        out.push((w.to_string(), Color32::from_rgb(0xB0, 0x1E, 0x2B)));
    }
    if let Some(c) = b.codec {
        out.push((c.to_string(), Color32::from_rgb(0x5B, 0x2A, 0x9E)));
    }
    if let Some(s) = b.source {
        out.push((s.to_string(), Color32::from_rgb(0x17, 0x40, 0x6F)));
    }
    if let Some(h) = b.hdr {
        out.push((h.to_string(), Color32::from_rgb(0x7A, 0x4A, 0x0E)));
    }
    if let Some(a) = b.audio {
        let text = match b.channels {
            Some(ch) => format!("{a} {ch}"),
            None => a.to_string(),
        };
        out.push((text, Color32::from_rgb(0x2A, 0x4A, 0x66)));
    }
    if let Some(bd) = b.bit_depth {
        out.push((bd.to_string(), Color32::from_rgb(0x2E, 0x2E, 0x38)));
    }
    if let Some(l) = b.language.as_deref() {
        let short: String = l.chars().take(18).collect();
        out.push((short, Color32::from_rgb(0x2E, 0x2E, 0x38)));
    }
    if rel
        .direct_url()
        .is_some_and(|u| u.to_ascii_lowercase().starts_with("https://"))
    {
        out.push(("HTTPS".into(), Color32::from_rgb(0x14, 0x4D, 0x30)));
    }
    out
}
