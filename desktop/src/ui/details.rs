//! Desktop-first Details screen rendered onto the 2576x1449 scaled design canvas.
//! Clean top breadcrumb bar, left poster + metadata sidebar, dynamic title/actions/seasons,
//! non-overlapping horizontal filter trays with wheel scroll, refined understated stream tags,
//! and mouse-first hover states (keyboard focus rings appear only during keyboard navigation).

use egui::{Align2, Color32, CursorIcon, FontId, Painter, Pos2, Rect, Sense, Stroke, Ui, Vec2};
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

struct TagStyle {
    text: String,
    bg: Color32,
    border: Color32,
    fg: Color32,
}

pub fn render(
    ui: &mut Ui,
    canvas: &Canvas,
    state: &mut AppState,
    images: &mut ImageCache,
) -> UiIntent {
    let mut intent = UiIntent::None;
    let mut hovered_interactive = false;
    let kb_nav = state.keyboard_nav;
    let painter = &ui.painter().clone();

    // Background fill
    painter.rect_filled(canvas.bounds, egui::CornerRadius::ZERO, theme::BG_BLACK);

    let Some(det_state) = state.details.clone() else {
        return UiIntent::Back;
    };

    // --- Clean Desktop Top Header Bar ---
    let header_h = 84.0;
    let header_rect = canvas.rect(0.0, 0.0, DESIGN_W, header_h);
    painter.rect_filled(header_rect, egui::CornerRadius::ZERO, theme::PANEL_DARK);
    painter.line_segment(
        [header_rect.left_bottom(), header_rect.right_bottom()],
        Stroke::new(canvas.s(1.5).max(1.0), theme::LINE),
    );

    // Back button (ghost desktop pill: arrow + "Back")
    let back_rect = canvas.rect(56.0, 18.0, 146.0, 48.0);
    let back_resp = ui.interact(back_rect, ui.id().with("det_back"), Sense::click());
    if back_resp.hovered() {
        hovered_interactive = true;
    }
    canvas.draw_panel(
        painter,
        back_rect,
        10.0,
        if back_resp.hovered() {
            theme::TAB_ACTIVE
        } else {
            theme::CHIP
        },
        Some((
            1.0,
            if back_resp.hovered() {
                theme::LINE_HOVER
            } else {
                theme::LINE
            },
        )),
    );
    icons::draw_back_arrow(
        painter,
        Pos2::new(back_rect.min.x + canvas.s(28.0), back_rect.center().y),
        canvas.s(24.0),
        if back_resp.hovered() {
            theme::TEXT_WHITE
        } else {
            theme::TEXT_MUTED
        },
    );
    painter.text(
        Pos2::new(back_rect.min.x + canvas.s(54.0), back_rect.center().y),
        Align2::LEFT_CENTER,
        "Back",
        theme::font_medium(canvas.s(22.0)),
        if back_resp.hovered() {
            theme::TEXT_WHITE
        } else {
            theme::TEXT_MUTED
        },
    );
    if back_resp.clicked() {
        intent = UiIntent::Back;
    }

    // Subtle neutral breadcrumb: "/" + provider badge (no blue link highlight)
    painter.text(
        canvas.pos(222.0, 42.0),
        Align2::LEFT_CENTER,
        "/",
        theme::font_regular(canvas.s(22.0)),
        theme::TEXT_DIM,
    );
    let prov_label = det_state.details.id.provider.label();
    let prov_font = theme::font_medium(canvas.s(20.0));
    let prov_w = text_width(painter, canvas, prov_label, prov_font.clone()) + 28.0;
    let prov_rect = canvas.rect(244.0, 24.0, prov_w.min(280.0), 36.0);
    canvas.draw_panel(
        painter,
        prov_rect,
        8.0,
        theme::CHIP,
        Some((1.0, theme::LINE)),
    );
    canvas.draw_text_ellipsis(
        painter,
        prov_rect.center(),
        Align2::CENTER_CENTER,
        prov_label,
        prov_font,
        theme::TEXT_MUTED,
        prov_w - 16.0,
    );

    // Download progress pill on the right (only when active)
    if let Some(status) = &state.download_status {
        let label = format!("{status}  •  Cancel");
        let dl_font = theme::font_medium(canvas.s(20.0));
        let dl_w = (text_width(painter, canvas, &label, dl_font.clone()) + 36.0).min(860.0);
        let cancel_rect = canvas.rect(DESIGN_W - 56.0 - dl_w, 20.0, dl_w, 44.0);
        let cancel_resp = ui.interact(cancel_rect, ui.id().with("det_dl_cancel"), Sense::click());
        if cancel_resp.hovered() {
            hovered_interactive = true;
        }
        canvas.draw_panel(
            painter,
            cancel_rect,
            10.0,
            if cancel_resp.hovered() {
                Color32::from_rgb(0x3A, 0x1A, 0x20)
            } else {
                theme::CHIP
            },
            Some((
                1.0,
                if cancel_resp.hovered() {
                    theme::LIVE_RED
                } else {
                    theme::LINE
                },
            )),
        );
        canvas.draw_text_ellipsis(
            painter,
            cancel_rect.center(),
            Align2::CENTER_CENTER,
            &label,
            dl_font,
            theme::TEXT_WHITE,
            dl_w - 24.0,
        );
        if cancel_resp.clicked() {
            intent = UiIntent::CancelDownload;
        }
    }

    // --- Left Sidebar: Poster + Metadata Info Card ---
    let side_x = 56.0;
    let side_w = 396.0;
    let poster_h = 580.0;
    let poster_rect = canvas.rect(side_x, 114.0, side_w, poster_h);
    canvas.draw_panel(
        painter,
        poster_rect,
        14.0,
        theme::PANEL,
        Some((1.5, theme::LINE)),
    );
    if let Some(url) = det_state.details.poster_url.as_deref() {
        if let Some(tex) = images.get_or_request(ui.ctx(), url) {
            canvas.draw_image_cover(painter, &tex, poster_rect.shrink(canvas.s(1.5)), 13.0);
        }
    }

    // IMDb Rating badge on poster
    if let Some(rating) = det_state
        .details
        .imdb_rating
        .as_deref()
        .filter(|s| !s.is_empty())
    {
        let badge = canvas.rect(side_x + side_w - 116.0, 130.0, 100.0, 40.0);
        canvas.draw_panel(
            painter,
            badge,
            10.0,
            theme::BADGE_BG,
            Some((1.0, theme::LINE)),
        );
        icons::draw_star(
            painter,
            Pos2::new(badge.min.x + canvas.s(22.0), badge.center().y),
            canvas.s(9.5),
            Color32::from_rgb(0xF5, 0xC5, 0x18),
        );
        painter.text(
            Pos2::new(badge.min.x + canvas.s(38.0), badge.center().y),
            Align2::LEFT_CENTER,
            rating,
            theme::font_bold(canvas.s(20.0)),
            theme::TEXT_WHITE,
        );
    }

    // Sidebar Info Card below poster (fills the left column cleanly like a desktop media app)
    let mut info_rows: Vec<(&str, String)> = Vec::new();
    info_rows.push((
        "Type",
        if det_state.details.is_series() {
            "Series".to_string()
        } else {
            "Movie".to_string()
        },
    ));
    if let Some(y) = det_state.details.year.as_deref().filter(|s| !s.is_empty()) {
        info_rows.push(("Year", y.to_string()));
    }
    if let Some(d) = det_state
        .details
        .duration
        .as_deref()
        .filter(|s| !s.is_empty())
    {
        info_rows.push(("Runtime", d.to_string()));
    }
    if !det_state.details.genres.is_empty() {
        info_rows.push(("Genres", det_state.details.genres.join(", ")));
    }
    if let Some(dir) = det_state
        .details
        .director
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        info_rows.push(("Director", dir.trim().to_string()));
    }
    if let Some(stars) = det_state
        .details
        .stars
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        info_rows.push(("Cast", stars.trim().to_string()));
    }
    if let Some(aud) = det_state
        .details
        .audios
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        info_rows.push(("Audio", aud.trim().to_string()));
    }
    if let Some(pr) = det_state
        .details
        .prints
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        info_rows.push(("Quality", pr.trim().to_string()));
    }
    info_rows.push(("Source", prov_label.to_string()));

    let info_y = 114.0 + poster_h + 22.0;
    let info_h = (info_rows.len() as f32 * 44.0 + 36.0).min(DESIGN_H - info_y - 36.0);
    if info_h > 80.0 {
        let info_rect = canvas.rect(side_x, info_y, side_w, info_h);
        canvas.draw_panel(
            painter,
            info_rect,
            14.0,
            theme::PANEL_DARK,
            Some((1.0, theme::LINE)),
        );
        let mut ry = info_y + 26.0;
        for (k, v) in &info_rows {
            if ry + 26.0 > info_y + info_h - 10.0 {
                break;
            }
            painter.text(
                canvas.pos(side_x + 22.0, ry + 10.0),
                Align2::LEFT_CENTER,
                *k,
                theme::font_medium(canvas.s(18.0)),
                theme::TEXT_DIM,
            );
            canvas.draw_text_ellipsis(
                painter,
                canvas.pos(side_x + 126.0, ry + 10.0),
                Align2::LEFT_CENTER,
                v,
                theme::font_regular(canvas.s(18.5)),
                theme::TEXT_MUTED,
                side_w - 148.0,
            );
            ry += 42.0;
        }
    }

    // --- Right Main Column ---
    let rx = 496.0;
    let rw = DESIGN_W - rx - 56.0;
    let mut cur_y = 114.0;

    // Title
    canvas.draw_text_ellipsis(
        painter,
        canvas.pos(rx, cur_y),
        Align2::LEFT_TOP,
        &det_state.details.title,
        theme::font_bold(canvas.s(46.0)),
        theme::TEXT_WHITE,
        rw,
    );
    cur_y += 60.0;

    // Metadata subtitle line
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
        canvas.pos(rx, cur_y),
        Align2::LEFT_TOP,
        &meta_parts.join("  •  "),
        theme::font_medium(canvas.s(22.0)),
        theme::TEXT_MUTED,
        rw,
    );
    cur_y += 38.0;

    // Optional description (only takes vertical space when present — no empty dead void!)
    if let Some(desc) = det_state
        .details
        .description
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        let desc_h = 94.0;
        let desc_rect = canvas.rect(rx, cur_y + 4.0, rw, desc_h);
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(desc_rect), |ui| {
            ui.set_clip_rect(desc_rect);
            egui::ScrollArea::vertical()
                .id_salt("det_desc_scroll")
                .max_height(desc_rect.height())
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(desc.trim())
                            .font(theme::font_regular(canvas.s(21.0)))
                            .color(theme::TEXT_MUTED),
                    );
                });
        });
        cur_y += desc_h + 18.0;
    } else {
        cur_y += 12.0;
    }

    // --- Compact Desktop Action Toolbar: Play, Favorite, Download, Player ---
    let btn_y = cur_y;
    let btn_h = 52.0;
    let fav_label = if det_state.is_favorite {
        "Favorited"
    } else {
        "Favorite"
    };
    let player_tag = state.modals.selected_player.trim();
    let player_label = if player_tag.is_empty() || player_tag.eq_ignore_ascii_case("auto") {
        "Player".to_string()
    } else {
        format!("Player · {}", player_tag)
    };
    let button_specs: [(&str, f32, bool); 4] = [
        ("Play", 168.0, true),
        (fav_label, 180.0, false),
        ("Download", 184.0, false),
        (&player_label, 210.0, false),
    ];

    let mut bx = rx;
    for (idx, (label, bw, primary)) in button_specs.iter().enumerate() {
        let rect = canvas.rect(bx, btn_y, *bw, btn_h);
        let resp = ui.interact(rect, ui.id().with(("det_btn", idx)), Sense::click());
        if resp.hovered() {
            hovered_interactive = true;
        }
        let kb_focused =
            kb_nav && det_state.zone == DetailsZone::Buttons && det_state.button_index == idx;
        let hovered = resp.hovered();

        let fill = if *primary {
            if hovered {
                Color32::from_rgb(0xFF, 0xFF, 0xFF)
            } else {
                theme::TEXT_WHITE
            }
        } else if idx == 1 && det_state.is_favorite {
            if hovered {
                Color32::from_rgb(0x36, 0x1D, 0x24)
            } else {
                Color32::from_rgb(0x28, 0x16, 0x1C)
            }
        } else if hovered {
            theme::TAB_ACTIVE
        } else {
            theme::CHIP
        };

        let text_col = if *primary {
            theme::BG_BLACK
        } else if idx == 1 && det_state.is_favorite {
            Color32::from_rgb(0xFB, 0x71, 0x85)
        } else {
            theme::TEXT_WHITE
        };

        let stroke = if kb_focused {
            Some((2.5, theme::FOCUS_CYAN))
        } else if *primary {
            None
        } else if idx == 1 && det_state.is_favorite {
            Some((1.0, Color32::from_rgb(0x6E, 0x2B, 0x3A)))
        } else if hovered {
            Some((1.2, theme::LINE_HOVER))
        } else {
            Some((1.0, theme::LINE))
        };

        canvas.draw_panel(painter, rect, 10.0, fill, stroke);

        let icon_pos = Pos2::new(rect.min.x + canvas.s(28.0), rect.center().y);
        let icon_sz = canvas.s(22.0);
        match idx {
            0 => icons::draw_play(painter, icon_pos, icon_sz, text_col),
            1 => icons::draw_heart(painter, icon_pos, icon_sz, text_col, det_state.is_favorite),
            2 => icons::draw_download(painter, icon_pos, icon_sz, text_col),
            3 => icons::draw_settings(painter, icon_pos, icon_sz, text_col),
            _ => {}
        }

        canvas.draw_text_ellipsis(
            painter,
            Pos2::new(rect.min.x + canvas.s(50.0), rect.center().y),
            Align2::LEFT_CENTER,
            label,
            theme::font_bold(canvas.s(21.0)),
            text_col,
            *bw - 64.0,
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
        bx += *bw + 14.0;
    }
    cur_y += btn_h + 24.0;

    // --- Season / Episode / Language Chips (compact, non-overlapping wheel-scrollable strips) ---
    if !det_state.details.seasons.is_empty() {
        let chip_rect = canvas.rect(rx, cur_y, rw, 56.0);
        redirect_wheel_horizontal(ui, chip_rect);
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(chip_rect), |ui| {
            egui::ScrollArea::horizontal()
                .id_salt("det_seasons_scroll")
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = canvas.s(10.0);
                        for (i, s) in det_state.details.seasons.iter().enumerate() {
                            let active = i == det_state.season_index;
                            let btn = egui::Button::new(
                                egui::RichText::new(format!("Season {}", s.number))
                                    .font(theme::font_medium(canvas.s(19.0)))
                                    .color(if active {
                                        theme::BG_BLACK
                                    } else {
                                        theme::TEXT_WHITE
                                    }),
                            )
                            .fill(if active {
                                theme::TEXT_WHITE
                            } else {
                                theme::CHIP
                            })
                            .stroke(Stroke::new(
                                1.0,
                                if active {
                                    theme::TEXT_WHITE
                                } else {
                                    theme::LINE
                                },
                            ))
                            .min_size(Vec2::new(0.0, canvas.s(36.0)))
                            .corner_radius(canvas.radius(8.0));
                            let resp = ui.add(btn);
                            if resp.hovered() {
                                hovered_interactive = true;
                            }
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
        cur_y += 60.0;

        if let Some(season) = det_state.details.seasons.get(det_state.season_index) {
            let ep_rect = canvas.rect(rx, cur_y, rw, 56.0);
            redirect_wheel_horizontal(ui, ep_rect);
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(ep_rect), |ui| {
                egui::ScrollArea::horizontal()
                    .id_salt("det_episodes_scroll")
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = canvas.s(8.0);
                            for (i, ep) in season.episodes.iter().enumerate() {
                                let active = i == det_state.episode_index;
                                let btn = egui::Button::new(
                                    egui::RichText::new(format!("E{:02}", ep.number))
                                        .font(theme::font_medium(canvas.s(19.0)))
                                        .color(if active {
                                            theme::BG_BLACK
                                        } else {
                                            theme::TEXT_WHITE
                                        }),
                                )
                                .fill(if active {
                                    theme::TEXT_WHITE
                                } else {
                                    theme::CHIP
                                })
                                .stroke(Stroke::new(
                                    1.0,
                                    if active {
                                        theme::TEXT_WHITE
                                    } else {
                                        theme::LINE
                                    },
                                ))
                                .min_size(Vec2::new(0.0, canvas.s(36.0)))
                                .corner_radius(canvas.radius(8.0));
                                let resp = ui.add(btn);
                                if resp.hovered() {
                                    hovered_interactive = true;
                                }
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
            cur_y += 60.0;
        }
    }

    if det_state.details.dubs.len() > 1 {
        let lang_rect = canvas.rect(rx, cur_y, rw, 56.0);
        redirect_wheel_horizontal(ui, lang_rect);
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(lang_rect), |ui| {
            egui::ScrollArea::horizontal()
                .id_salt("det_langs_scroll")
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = canvas.s(10.0);
                        for (i, dub) in det_state.details.dubs.iter().enumerate() {
                            let active = i == det_state.language_index;
                            let btn = egui::Button::new(
                                egui::RichText::new(&dub.label)
                                    .font(theme::font_medium(canvas.s(19.0)))
                                    .color(if active {
                                        theme::BG_BLACK
                                    } else {
                                        theme::TEXT_WHITE
                                    }),
                            )
                            .fill(if active {
                                theme::TEXT_WHITE
                            } else {
                                theme::CHIP
                            })
                            .stroke(Stroke::new(
                                1.0,
                                if active {
                                    theme::TEXT_WHITE
                                } else {
                                    theme::LINE
                                },
                            ))
                            .min_size(Vec2::new(0.0, canvas.s(36.0)))
                            .corner_radius(canvas.radius(8.0));
                            let resp = ui.add(btn);
                            if resp.hovered() {
                                hovered_interactive = true;
                            }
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
        cur_y += 60.0;
    }

    if det_state.scroll_chips_to_focus {
        if let Some(ds) = state.details.as_mut() {
            ds.scroll_chips_to_focus = false;
        }
    }

    // Subtle divider separating hero/actions from the Streams toolbar
    painter.line_segment(
        [canvas.pos(rx, cur_y), canvas.pos(rx + rw, cur_y)],
        Stroke::new(canvas.s(1.0).max(1.0), theme::LINE),
    );
    cur_y += 20.0;

    // --- Streams Section Header + Compact Desktop Filter Bar ---
    let visible = det_state.filtered_stream_indices();
    let filter_y = cur_y;
    let filter_h = 44.0;
    {
        let heading_text = "Streams";
        let heading_font = theme::font_bold(canvas.s(26.0));
        let heading_w = text_width(painter, canvas, heading_text, heading_font.clone());
        painter.text(
            canvas.pos(rx, filter_y + filter_h * 0.5),
            Align2::LEFT_CENTER,
            heading_text,
            heading_font,
            theme::TEXT_WHITE,
        );

        let count_str = if det_state.filter.is_active() {
            format!("{} / {}", visible.len(), det_state.streams.len())
        } else {
            format!("{}", det_state.streams.len())
        };
        let count_font = theme::font_medium(canvas.s(18.0));
        let count_w = text_width(painter, canvas, &count_str, count_font.clone()) + 22.0;
        let count_rect = canvas.rect(rx + heading_w + 14.0, filter_y + 7.0, count_w, 30.0);
        canvas.draw_panel(
            painter,
            count_rect,
            8.0,
            theme::CHIP,
            Some((1.0, theme::LINE)),
        );
        painter.text(
            count_rect.center(),
            Align2::CENTER_CENTER,
            &count_str,
            count_font,
            theme::TEXT_MUTED,
        );

        let mut px = rx + heading_w + 14.0 + count_w + 26.0;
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
            let kb_focus =
                kb_nav && det_state.zone == DetailsZone::Filters && det_state.filter_index == fi;

            let cap_font = theme::font_regular(canvas.s(18.5));
            let val_font = theme::font_medium(canvas.s(19.5));
            let cap_w = text_width(painter, canvas, &caption, cap_font.clone());
            let val_w = text_width(painter, canvas, &value_text, val_font.clone()).min(240.0);
            let w = 18.0 + cap_w + 10.0 + val_w + 14.0 + 18.0 + 14.0;
            let rect = canvas.rect(px, filter_y, w, filter_h);
            let resp = ui.interact(rect, ui.id().with(("det_filter", fi)), Sense::click());
            if resp.hovered() {
                hovered_interactive = true;
            }

            let fill = if narrowed {
                Color32::from_rgb(0x16, 0x26, 0x33)
            } else if is_open || resp.hovered() {
                theme::TAB_ACTIVE
            } else {
                theme::CHIP
            };
            let stroke = if kb_focus {
                (2.5, theme::FOCUS_CYAN)
            } else if narrowed {
                (1.2, Color32::from_rgb(0x38, 0x7A, 0xA8))
            } else if is_open || resp.hovered() {
                (1.2, theme::LINE_HOVER)
            } else {
                (1.0, theme::LINE)
            };
            canvas.draw_panel(painter, rect, 10.0, fill, Some(stroke));
            canvas.draw_text_ellipsis(
                painter,
                Pos2::new(rect.min.x + canvas.s(18.0), rect.center().y),
                Align2::LEFT_CENTER,
                &caption,
                cap_font,
                theme::TEXT_DIM,
                cap_w + 4.0,
            );
            canvas.draw_text_ellipsis(
                painter,
                Pos2::new(rect.min.x + canvas.s(18.0 + cap_w + 10.0), rect.center().y),
                Align2::LEFT_CENTER,
                &value_text,
                val_font,
                if narrowed {
                    Color32::from_rgb(0x7D, 0xD3, 0xFC)
                } else {
                    theme::TEXT_WHITE
                },
                val_w + 4.0,
            );
            draw_caret(
                painter,
                Pos2::new(rect.max.x - canvas.s(22.0), rect.center().y),
                canvas.s(6.0),
                is_open,
                if is_open || resp.hovered() {
                    theme::TEXT_WHITE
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
            px += w + 10.0;
        }

        if det_state.filter.is_active() {
            let font = theme::font_medium(canvas.s(18.5));
            let tw = text_width(painter, canvas, "Clear", font.clone());
            let w = tw + 32.0;
            let rect = canvas.rect(px, filter_y, w, filter_h);
            let resp = ui.interact(rect, ui.id().with("det_filter_clear"), Sense::click());
            if resp.hovered() {
                hovered_interactive = true;
            }
            canvas.draw_panel(
                painter,
                rect,
                10.0,
                if resp.hovered() {
                    theme::TAB_ACTIVE
                } else {
                    Color32::TRANSPARENT
                },
                Some((
                    1.0,
                    if resp.hovered() {
                        theme::LINE_HOVER
                    } else {
                        theme::LINE
                    },
                )),
            );
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "Clear",
                font,
                if resp.hovered() {
                    theme::TEXT_WHITE
                } else {
                    theme::TEXT_MUTED
                },
            );
            if resp.clicked() {
                intent = UiIntent::ClearStreamFilters;
            }
        }

        if det_state.loading_streams && !det_state.streams.is_empty() {
            painter.text(
                canvas.pos(rx + rw, filter_y + filter_h * 0.5),
                Align2::RIGHT_CENTER,
                "Loading more…",
                theme::font_regular(canvas.s(18.0)),
                theme::TEXT_MUTED,
            );
        }
    }

    // --- Expanded Filter Option Tray (cleanly padded, non-overlapping thin scrollbar + wheel scroll) ---
    let mut list_y = filter_y + filter_h + 14.0;
    if let Some(open_kind) = det_state.open_filter {
        let opts = det_state.filter_options(open_kind);
        let current = match open_kind {
            FilterKind::Source => det_state.filter.source.clone(),
            FilterKind::Quality => det_state.filter.quality.clone(),
            FilterKind::Language => det_state.filter.language.clone(),
        };
        let tray_h = 74.0;
        let tray_rect = canvas.rect(rx, list_y, rw, tray_h);
        canvas.draw_panel(
            painter,
            tray_rect,
            12.0,
            theme::PANEL_DARK,
            Some((1.0, theme::LINE)),
        );
        redirect_wheel_horizontal(ui, tray_rect);

        let inner_tray = Rect::from_min_max(
            Pos2::new(
                tray_rect.min.x + canvas.s(14.0),
                tray_rect.min.y + canvas.s(10.0),
            ),
            Pos2::new(
                tray_rect.max.x - canvas.s(14.0),
                tray_rect.max.y - canvas.s(6.0),
            ),
        );
        let font = theme::font_medium(canvas.s(18.5));
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner_tray), |ui| {
            egui::ScrollArea::horizontal()
                .id_salt(("det_filter_opts", open_kind as u8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = canvas.s(8.0);
                        for (val, label, count) in opts {
                            let text = format!("{label} ({count})");
                            let active = val == current;
                            let btn = egui::Button::new(
                                egui::RichText::new(text).font(font.clone()).color(if active {
                                    theme::BG_BLACK
                                } else {
                                    theme::TEXT_WHITE
                                }),
                            )
                            .fill(if active {
                                theme::TEXT_WHITE
                            } else {
                                theme::CHIP
                            })
                            .stroke(Stroke::new(
                                1.0,
                                if active {
                                    theme::TEXT_WHITE
                                } else {
                                    theme::LINE
                                },
                            ))
                            .min_size(Vec2::new(0.0, canvas.s(36.0)))
                            .corner_radius(canvas.radius(8.0));
                            let resp = ui.add(btn);
                            if resp.hovered() {
                                hovered_interactive = true;
                            }
                            if resp.clicked() {
                                intent = UiIntent::SetStreamFilter(open_kind, val);
                                if let Some(ds) = state.details.as_mut() {
                                    ds.open_filter = None;
                                }
                            }
                        }
                    });
                });
        });
        list_y += tray_h + 14.0;
    }

    // --- Stream List ---
    let list_h = (DESIGN_H - list_y - 36.0).max(200.0);
    let list_rect = canvas.rect(rx, list_y, rw, list_h);
    canvas.draw_panel(
        painter,
        list_rect,
        14.0,
        theme::PANEL_DARK,
        Some((1.0, theme::LINE)),
    );

    let inner_rect = list_rect.shrink(canvas.s(14.0));
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner_rect), |ui| {
        if det_state.loading_streams && det_state.streams.is_empty() {
            ui.label(
                egui::RichText::new("Loading streams...")
                    .font(theme::font_medium(canvas.s(22.0)))
                    .color(theme::TEXT_MUTED),
            );
            return;
        }
        if let Some(err) = &det_state.error {
            ui.label(
                egui::RichText::new(err)
                    .font(theme::font_medium(canvas.s(21.0)))
                    .color(theme::LIVE_RED),
            );
            return;
        }
        if visible.is_empty() {
            ui.label(
                egui::RichText::new(
                    "No matching streams found. Try clearing filters or switching provider.",
                )
                .font(theme::font_regular(canvas.s(21.0)))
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
                    let kb_selected = kb_nav
                        && det_state.zone == DetailsZone::Streams
                        && vis_idx == det_state.stream_index;
                    let row_h = canvas.s(92.0);
                    let (row_rect, resp) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), row_h),
                        Sense::click(),
                    );
                    if resp.hovered() {
                        hovered_interactive = true;
                    }
                    let p = ui.painter();
                    let row_fill = if kb_selected || resp.hovered() {
                        theme::CHIP
                    } else {
                        theme::PANEL
                    };
                    let stroke = if kb_selected {
                        Some((2.0, theme::FOCUS_CYAN))
                    } else if resp.hovered() {
                        Some((1.2, theme::LINE_HOVER))
                    } else {
                        Some((1.0, theme::LINE))
                    };
                    canvas.draw_panel(p, row_rect, 10.0, row_fill, stroke);

                    // Subtle semantic quality badge on the left
                    let q_text = quality_bucket(rel);
                    let (q_bg, q_border, q_fg) = quality_colors(&q_text);
                    let q_rect = Rect::from_min_size(
                        Pos2::new(
                            row_rect.min.x + canvas.s(16.0),
                            row_rect.center().y - canvas.s(19.0),
                        ),
                        Vec2::new(canvas.s(96.0), canvas.s(38.0)),
                    );
                    canvas.draw_panel(p, q_rect, 8.0, q_bg, Some((1.0, q_border)));
                    p.text(
                        q_rect.center(),
                        Align2::CENTER_CENTER,
                        &q_text,
                        theme::font_bold(canvas.s(18.5)),
                        q_fg,
                    );

                    // Line 1: source + size. Line 2: refined understated tag chips. Line 3: file name.
                    let tx = q_rect.max.x + canvas.s(18.0);
                    let avail = (row_rect.width() / canvas.scale) - 310.0;
                    let mut meta = vec![rel.source_label().to_string()];
                    if let Some(sz) = rel.size_bytes.filter(|&b| b > 0) {
                        meta.push(format_bytes(sz));
                    }
                    canvas.draw_text_ellipsis(
                        p,
                        Pos2::new(tx, row_rect.min.y + canvas.s(20.0)),
                        Align2::LEFT_CENTER,
                        &meta.join("  •  "),
                        theme::font_bold(canvas.s(21.0)),
                        theme::TEXT_WHITE,
                        avail,
                    );

                    let mut cx = tx;
                    let chip_y = row_rect.min.y + canvas.s(48.0);
                    let chip_font = theme::font_medium(canvas.s(15.0));
                    for tag in stream_chips(rel) {
                        let cw = p
                            .layout_no_wrap(tag.text.clone(), chip_font.clone(), tag.fg)
                            .size()
                            .x
                            + canvas.s(18.0);
                        if cx + cw > tx + canvas.s(avail) {
                            break;
                        }
                        let chip = Rect::from_min_size(
                            Pos2::new(cx, chip_y - canvas.s(12.0)),
                            Vec2::new(cw, canvas.s(24.0)),
                        );
                        canvas.draw_panel(p, chip, 6.0, tag.bg, Some((1.0, tag.border)));
                        p.text(
                            chip.center(),
                            Align2::CENTER_CENTER,
                            &tag.text,
                            chip_font.clone(),
                            tag.fg,
                        );
                        cx += cw + canvas.s(6.0);
                    }

                    canvas.draw_text_ellipsis(
                        p,
                        Pos2::new(tx, row_rect.min.y + canvas.s(75.0)),
                        Align2::LEFT_CENTER,
                        &rel.filename,
                        theme::font_regular(canvas.s(17.0)),
                        theme::TEXT_DIM,
                        avail,
                    );

                    // Right-side Download button (compact desktop style)
                    let dl_rect = Rect::from_min_size(
                        Pos2::new(
                            row_rect.max.x - canvas.s(146.0),
                            row_rect.center().y - canvas.s(19.0),
                        ),
                        Vec2::new(canvas.s(130.0), canvas.s(38.0)),
                    );
                    let dl_resp = ui.interact(
                        dl_rect,
                        ui.id().with(("det_dl_stream", orig_idx)),
                        Sense::click(),
                    );
                    if dl_resp.hovered() {
                        hovered_interactive = true;
                    }
                    canvas.draw_panel(
                        p,
                        dl_rect,
                        8.0,
                        if dl_resp.hovered() {
                            theme::TAB_ACTIVE
                        } else {
                            theme::PANEL_DARK
                        },
                        Some((
                            1.0,
                            if dl_resp.hovered() {
                                theme::LINE_HOVER
                            } else {
                                theme::LINE
                            },
                        )),
                    );
                    icons::draw_download(
                        p,
                        Pos2::new(dl_rect.min.x + canvas.s(20.0), dl_rect.center().y),
                        canvas.s(17.0),
                        if dl_resp.hovered() {
                            theme::TEXT_WHITE
                        } else {
                            theme::TEXT_MUTED
                        },
                    );
                    p.text(
                        Pos2::new(dl_rect.min.x + canvas.s(38.0), dl_rect.center().y),
                        Align2::LEFT_CENTER,
                        "Download",
                        theme::font_medium(canvas.s(17.0)),
                        if dl_resp.hovered() {
                            theme::TEXT_WHITE
                        } else {
                            theme::TEXT_MUTED
                        },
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

                    if vis_idx == det_state.stream_index && det_state.scroll_to_focus {
                        resp.scroll_to_me(Some(egui::Align::Center));
                        if let Some(ds) = state.details.as_mut() {
                            ds.scroll_to_focus = false;
                        }
                    }

                    ui.add_space(canvas.s(8.0));
                }
            });
    });

    if hovered_interactive {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    intent
}

/// Converts vertical mouse-wheel scrolling into horizontal scrolling when the pointer
/// is inside a horizontal chip strip.
fn redirect_wheel_horizontal(ui: &Ui, rect: Rect) {
    if ui.rect_contains_pointer(rect) {
        ui.input_mut(|i| {
            i.smooth_scroll_delta.x += i.smooth_scroll_delta.y;
            i.smooth_scroll_delta.y = 0.0;
        });
    }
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

/// Restrained desktop quality badge colors (bg, border, fg).
fn quality_colors(q: &str) -> (Color32, Color32, Color32) {
    if q.starts_with("4K") {
        (
            Color32::from_rgb(0x27, 0x20, 0x13),
            Color32::from_rgb(0x5A, 0x45, 0x1E),
            Color32::from_rgb(0xF6, 0xC4, 0x53),
        )
    } else if q.starts_with("1080") {
        (
            Color32::from_rgb(0x14, 0x22, 0x30),
            Color32::from_rgb(0x2A, 0x4A, 0x68),
            Color32::from_rgb(0x7D, 0xD3, 0xFC),
        )
    } else {
        (
            theme::CHIP,
            theme::LINE,
            theme::TEXT_MUTED,
        )
    }
}

/// Short provider tag shown first on every stream row.
fn provider_tag(provider: ProviderKind) -> &'static str {
    match provider {
        ProviderKind::MovieBox => "MB",
        ProviderKind::FourKHdHub => "4KHD",
        ProviderKind::BdixCircleFtp => "CFTP",
        ProviderKind::BdixDhakaFlix => "DFLIX",
        ProviderKind::Addons => "Addon",
        ProviderKind::Dramachi => "Drama",
        ProviderKind::MxPlayer => "MX",
    }
}

/// Refined low-saturation desktop tag pills: dark tinted fill, subtle 1px border, readable text.
fn stream_chips(rel: &Release) -> Vec<TagStyle> {
    let b = extract_nuvio_badges(rel);
    let mut out: Vec<TagStyle> = Vec::new();

    let neutral = |text: String| TagStyle {
        text,
        bg: Color32::from_rgb(0x1B, 0x1E, 0x27),
        border: Color32::from_rgb(0x2E, 0x33, 0x42),
        fg: Color32::from_rgb(0xB8, 0xBE, 0xCE),
    };
    let amber = |text: String| TagStyle {
        text,
        bg: Color32::from_rgb(0x25, 0x1D, 0x14),
        border: Color32::from_rgb(0x4F, 0x3B, 0x20),
        fg: Color32::from_rgb(0xE8, 0xB4, 0x64),
    };
    let green = |text: String| TagStyle {
        text,
        bg: Color32::from_rgb(0x13, 0x24, 0x1D),
        border: Color32::from_rgb(0x24, 0x4C, 0x3A),
        fg: Color32::from_rgb(0x6E, 0xE7, 0xB7),
    };
    let red = |text: String| TagStyle {
        text,
        bg: Color32::from_rgb(0x2B, 0x15, 0x1A),
        border: Color32::from_rgb(0x5E, 0x26, 0x30),
        fg: Color32::from_rgb(0xFC, 0xA5, 0xA5),
    };

    out.push(neutral(provider_tag(rel.provider).to_string()));
    if rel.source_label().to_ascii_lowercase().contains("torrent") {
        out.push(amber("Torrent".into()));
    }
    if b.cached {
        out.push(green("Cached".into()));
    }
    if let Some(w) = b.warning {
        out.push(red(w.to_string()));
    }
    if let Some(c) = b.codec {
        out.push(neutral(c.to_string()));
    }
    if let Some(s) = b.source {
        out.push(neutral(s.to_string()));
    }
    if let Some(h) = b.hdr {
        out.push(amber(h.to_string()));
    }
    if let Some(a) = b.audio {
        let text = match b.channels {
            Some(ch) => format!("{a} {ch}"),
            None => a.to_string(),
        };
        out.push(neutral(text));
    }
    if let Some(bd) = b.bit_depth {
        out.push(neutral(bd.to_string()));
    }
    if let Some(l) = b.language.as_deref() {
        let short: String = l.chars().take(18).collect();
        out.push(neutral(short));
    }
    if rel
        .direct_url()
        .is_some_and(|u| u.to_ascii_lowercase().starts_with("https://"))
    {
        out.push(green("HTTPS".into()));
    }
    out
}
