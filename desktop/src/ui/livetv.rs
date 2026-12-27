//! Live TV screen matching `overview-new.png` (bottom-left Live TV & bottom-right Live TV Kids):
//! Back button, red accent bar + Live TV title, channel count, Country button,
//! search bar, category chips (including Kids & Favorites), and 5-column logo grid with #e50914 red focus border.

use egui::{Align2, Color32, CursorIcon, Pos2, Rect, Sense, Ui, Vec2};

use crate::media::images::ImageCache;
use crate::state::{AppState, UiIntent};
use crate::ui::canvas::{Canvas, DESIGN_H, DESIGN_W};
use crate::ui::icons;
use crate::ui::theme;

const GRID_COLS: usize = 6;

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

    painter.rect_filled(canvas.bounds, egui::CornerRadius::ZERO, theme::BG_BLACK);

    // --- Header Bar ---
    let back_rect = canvas.rect(44.0, 44.0, 88.0, 88.0);
    let back_resp = ui.interact(back_rect, ui.id().with("ltv_back"), Sense::click());
    if back_resp.hovered() {
        hovered_interactive = true;
    }
    canvas.draw_panel(
        painter,
        back_rect,
        44.0,
        if back_resp.hovered() {
            theme::TAB_ACTIVE
        } else {
            theme::CHIP
        },
        Some((1.5, theme::LINE)),
    );
    icons::draw_back_arrow(
        painter,
        back_rect.center(),
        canvas.s(38.0),
        theme::TEXT_WHITE,
    );
    if back_resp.clicked() {
        intent = UiIntent::Back;
    }

    // Red vertical bar + "Live TV" + channel count
    let red_bar = canvas.rect(164.0, 62.0, 10.0, 52.0);
    canvas.draw_panel(painter, red_bar, 5.0, theme::LIVE_RED, None);

    painter.text(
        canvas.pos(192.0, 88.0),
        Align2::LEFT_CENTER,
        "Live TV",
        theme::font_bold(canvas.s(46.0)),
        theme::TEXT_WHITE,
    );

    let filtered = state.livetv.filtered_indices();
    let count_text = if state.livetv.loading {
        "Loading channels...".to_string()
    } else {
        format!("{} channels", filtered.len())
    };
    painter.text(
        canvas.pos(396.0, 92.0),
        Align2::LEFT_CENTER,
        &count_text,
        theme::font_regular(canvas.s(28.0)),
        theme::TEXT_MUTED,
    );

    // Country Pill Button (top-right)
    let country_label = format!(
        "{} ({})",
        state.livetv.country_flag,
        state.livetv.country_code.replace('_', " ")
    );
    let country_rect = canvas.rect(DESIGN_W - 356.0, 50.0, 312.0, 76.0);
    let country_resp = ui.interact(
        country_rect,
        ui.id().with("ltv_country_btn"),
        Sense::click(),
    );
    if country_resp.hovered() {
        hovered_interactive = true;
    }
    canvas.draw_panel(
        painter,
        country_rect,
        38.0,
        if country_resp.hovered() {
            theme::TAB_ACTIVE
        } else {
            theme::CHIP
        },
        Some((2.0, theme::LINE)),
    );
    canvas.draw_text_ellipsis(
        painter,
        country_rect.center(),
        Align2::CENTER_CENTER,
        &country_label,
        theme::font_bold(canvas.s(26.0)),
        theme::TEXT_WHITE,
        280.0,
    );
    if country_resp.clicked() {
        state.livetv.show_country_modal = !state.livetv.show_country_modal;
    }

    // --- Full-Width Channel Search Bar ---
    let search_rect = canvas.rect(44.0, 160.0, DESIGN_W - 88.0, 88.0);
    canvas.draw_panel(
        painter,
        search_rect,
        20.0,
        theme::PILL_BG,
        Some((2.0, theme::LINE)),
    );
    icons::draw_search(
        painter,
        Pos2::new(search_rect.min.x + canvas.s(48.0), search_rect.center().y),
        canvas.s(32.0),
        theme::TEXT_MUTED,
    );
    let input_rect = Rect::from_min_max(
        Pos2::new(
            search_rect.min.x + canvas.s(92.0),
            search_rect.min.y + canvas.s(18.0),
        ),
        Pos2::new(
            search_rect.max.x - canvas.s(24.0),
            search_rect.max.y - canvas.s(18.0),
        ),
    );
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(input_rect), |ui| {
        let edit = egui::TextEdit::singleline(&mut state.livetv.search_query)
            .hint_text("Search channel...")
            .font(theme::font_regular(canvas.s(30.0)))
            .frame(false)
            .desired_width(input_rect.width());
        if ui.add(edit).changed() {
            state.livetv.clamp_focus();
        }
    });

    // --- Category Chips Row ---
    let categories = state.livetv.categories();
    let cats_rect = canvas.rect(44.0, 270.0, DESIGN_W - 88.0, 100.0);
    // Let a normal mouse wheel scroll the category row sideways.
    if ui.rect_contains_pointer(cats_rect) {
        ui.input_mut(|i| {
            i.smooth_scroll_delta.x += i.smooth_scroll_delta.y;
            i.smooth_scroll_delta.y = 0.0;
        });
    }
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(cats_rect), |ui| {
        // A solid scrollbar takes its own space instead of covering the chips.
        ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
        egui::ScrollArea::horizontal()
            .id_salt("ltv_cats_scroll")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = canvas.s(18.0);
                    for cat in &categories {
                        let active = state.livetv.selected_category.eq_ignore_ascii_case(cat);
                        let btn = egui::Button::new(
                            egui::RichText::new(cat)
                                .font(theme::font_bold(canvas.s(26.0)))
                                .color(if active {
                                    theme::TEXT_WHITE
                                } else {
                                    theme::TEXT_MUTED
                                }),
                        )
                        .fill(if active { theme::LIVE_RED } else { theme::CHIP })
                        .stroke(egui::Stroke::new(
                            if active { 2.5_f32 } else { 1.5_f32 },
                            if active {
                                theme::TEXT_WHITE
                            } else {
                                theme::LINE
                            },
                        ))
                        .min_size(Vec2::new(canvas.s(96.0), canvas.s(64.0)))
                        .corner_radius(canvas.radius(32.0));

                        let chip = ui.add(btn);
                        if active && state.livetv.scroll_to_focus {
                            chip.scroll_to_me(None);
                        }
                        if chip.clicked() {
                            state.livetv.selected_category = cat.clone();
                            state.livetv.focused_index = 0;
                        }
                    }
                });
            });
    });

    // --- 5-Column Channel Logo Grid ---
    let grid_rect = canvas.rect(44.0, 388.0, DESIGN_W - 88.0, DESIGN_H - 416.0);
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(grid_rect), |ui| {
        if let Some(err) = &state.livetv.error {
            ui.label(
                egui::RichText::new(err)
                    .font(theme::font_medium(canvas.s(28.0)))
                    .color(theme::LIVE_RED),
            );
            ui.add_space(canvas.s(18.0));
            let retry_btn = egui::Button::new(
                egui::RichText::new("Retry")
                    .font(theme::font_bold(canvas.s(24.0)))
                    .color(theme::TEXT_WHITE),
            )
            .fill(theme::LIVE_RED)
            .min_size(Vec2::new(canvas.s(160.0), canvas.s(54.0)))
            .corner_radius(canvas.radius(14.0));
            if ui.add(retry_btn).clicked() {
                intent = UiIntent::SelectLiveTvCountry(
                    state.livetv.country_code.clone(),
                    state.livetv.country_name.clone(),
                    state.livetv.country_flag.clone(),
                );
            }
            return;
        }
        if state.livetv.loading && filtered.is_empty() {
            ui.label(
                egui::RichText::new("Fetching Live TV playlists...")
                    .font(theme::font_medium(canvas.s(28.0)))
                    .color(theme::TEXT_MUTED),
            );
            return;
        }
        if filtered.is_empty() {
            ui.label(
                egui::RichText::new("No channels match this filter.")
                    .font(theme::font_regular(canvas.s(28.0)))
                    .color(theme::TEXT_MUTED),
            );
            return;
        }

        let gap = canvas.s(24.0);
        let tile_w = ((grid_rect.width() - gap * (GRID_COLS as f32 - 1.0)) / GRID_COLS as f32)
            .max(canvas.s(180.0));
        let tile_h = canvas.s(244.0);

        egui::ScrollArea::vertical()
            .id_salt("ltv_grid_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let rows = filtered.chunks(GRID_COLS);
                for (row_idx, chunk) in rows.enumerate() {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for (col_idx, &chan_idx) in chunk.iter().enumerate() {
                            let vis_idx = row_idx * GRID_COLS + col_idx;
                            let Some(ch) = state.livetv.channels.get(chan_idx) else {
                                continue;
                            };
                            let focused = kb_nav && vis_idx == state.livetv.focused_index;
                            let is_fav = state.livetv.favorite_keys.contains(&ch.identity_key());

                            let (tile_rect, resp) =
                                ui.allocate_exact_size(Vec2::new(tile_w, tile_h), Sense::click());
                            if resp.hovered() {
                                hovered_interactive = true;
                            }
                            let p = &ui.painter().clone();

                            let border = if focused {
                                Some((3.0, theme::LIVE_RED))
                            } else if resp.hovered() {
                                Some((2.0, theme::LINE_HOVER))
                            } else {
                                Some((1.0, theme::LINE))
                            };
                            canvas.draw_panel(p, tile_rect, 22.0, theme::PANEL, border);

                            // Logo box inside tile
                            let logo_box = Rect::from_min_max(
                                Pos2::new(
                                    tile_rect.min.x + canvas.s(28.0),
                                    tile_rect.min.y + canvas.s(22.0),
                                ),
                                Pos2::new(
                                    tile_rect.max.x - canvas.s(28.0),
                                    tile_rect.max.y - canvas.s(76.0),
                                ),
                            );
                            // Only load on-screen logos: requesting every channel overflows
                            // the texture cache and evicts visible ones (flicker).
                            let tex = ch
                                .logo_url
                                .as_deref()
                                .filter(|_| ui.is_rect_visible(tile_rect))
                                .filter(|u| !u.is_empty())
                                .and_then(|u| images.get_or_request(ui.ctx(), u));

                            if let Some(tex) = tex {
                                canvas.draw_panel(p, logo_box, 12.0, Color32::WHITE, None);
                                canvas.draw_image_cover(
                                    p,
                                    &tex,
                                    logo_box.shrink(canvas.s(6.0)),
                                    8.0,
                                );
                            } else {
                                canvas.draw_panel(p, logo_box, 12.0, theme::BG_BLACK, None);
                                // No logo: initials make tiles easy to tell apart.
                                let initials: String = ch
                                    .name
                                    .split_whitespace()
                                    .filter_map(|w| w.chars().find(|c| c.is_alphanumeric()))
                                    .take(3)
                                    .collect();
                                p.text(
                                    logo_box.center(),
                                    Align2::CENTER_CENTER,
                                    initials.to_uppercase(),
                                    theme::font_bold(canvas.s(56.0)),
                                    theme::TEXT_MUTED,
                                );
                            }

                            // Favorite star button in top-right of tile
                            let star_rect = Rect::from_min_size(
                                Pos2::new(
                                    tile_rect.max.x - canvas.s(44.0),
                                    tile_rect.min.y + canvas.s(12.0),
                                ),
                                Vec2::splat(canvas.s(32.0)),
                            );
                            let star_resp = ui.interact(
                                star_rect,
                                ui.id().with(("ltv_fav", chan_idx)),
                                Sense::click(),
                            );
                            if is_fav || resp.hovered() || star_resp.hovered() {
                                icons::draw_star(
                                    p,
                                    star_rect.center(),
                                    canvas.s(13.0),
                                    if is_fav {
                                        theme::LIVE_RED
                                    } else {
                                        theme::TEXT_MUTED
                                    },
                                );
                            }

                            // Channel name at bottom
                            canvas.draw_text_ellipsis(
                                p,
                                Pos2::new(tile_rect.center().x, tile_rect.max.y - canvas.s(38.0)),
                                Align2::CENTER_CENTER,
                                &ch.name,
                                theme::font_medium(canvas.s(24.0)),
                                theme::TEXT_WHITE,
                                (tile_w / canvas.scale) - 36.0,
                            );

                            if vis_idx == state.livetv.focused_index && state.livetv.scroll_to_focus {
                                resp.scroll_to_me(Some(egui::Align::Center));
                                state.livetv.scroll_to_focus = false;
                            }

                            if star_resp.clicked() {
                                intent = UiIntent::ToggleLiveFavorite(ch.clone());
                            } else if resp.clicked() {
                                state.livetv.focused_index = vis_idx;
                                intent = UiIntent::PlayLiveChannel(ch.clone());
                            }
                        }
                    });
                    ui.add_space(gap);
                }
            });
    });

    // --- Country Picker Modal Overlay ---
    if state.livetv.show_country_modal {
        let modal_w = 880.0;
        let modal_h = 980.0;
        let modal_rect = canvas.rect(
            (DESIGN_W - modal_w) * 0.5,
            (DESIGN_H - modal_h) * 0.5,
            modal_w,
            modal_h,
        );
        painter.rect_filled(
            canvas.bounds,
            egui::CornerRadius::ZERO,
            Color32::from_rgba_premultiplied(0, 0, 0, 190),
        );
        let bg_resp = ui.interact(
            canvas.bounds,
            ui.id().with("ltv_country_backdrop"),
            Sense::click(),
        );
        if bg_resp.clicked() {
            state.livetv.show_country_modal = false;
        }
        canvas.draw_panel(
            painter,
            modal_rect,
            24.0,
            theme::PANEL,
            Some((2.0, theme::LINE)),
        );
        ui.interact(modal_rect, ui.id().with("ltv_country_block"), Sense::click());

        let inner = modal_rect.shrink(canvas.s(32.0));
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Select Country / Playlist")
                        .font(theme::font_bold(canvas.s(32.0)))
                        .color(theme::TEXT_WHITE),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Close").clicked() {
                        state.livetv.show_country_modal = false;
                    }
                });
            });
            ui.add_space(canvas.s(14.0));
            ui.add(
                egui::TextEdit::singleline(&mut state.livetv.country_filter)
                    .hint_text("Filter country...")
                    .font(theme::font_regular(canvas.s(26.0)))
                    .desired_width(ui.available_width()),
            );
            ui.add_space(canvas.s(14.0));

            let q = state.livetv.country_filter.trim().to_lowercase();
            egui::ScrollArea::vertical()
                .id_salt("ltv_country_list")
                .show(ui, |ui| {
                    for c in state.livetv.countries.clone() {
                        if !q.is_empty()
                            && !c.name.to_lowercase().contains(&q)
                            && !c.code.to_lowercase().contains(&q)
                        {
                            continue;
                        }
                        let active = c.code == state.livetv.country_code;
                        let btn = egui::Button::new(
                            egui::RichText::new(format!("{}  {} ({})", c.flag, c.name, c.code))
                                .font(theme::font_medium(canvas.s(25.0)))
                                .color(theme::TEXT_WHITE),
                        )
                        .fill(if active { theme::LIVE_RED } else { theme::CHIP })
                        .min_size(Vec2::new(ui.available_width(), canvas.s(56.0)))
                        .corner_radius(canvas.radius(12.0));
                        if ui.add(btn).clicked() {
                            state.livetv.show_country_modal = false;
                            intent = UiIntent::SelectLiveTvCountry(c.code, c.name, c.flag);
                        }
                        ui.add_space(canvas.s(8.0));
                    }
                });
        });
    }

    if hovered_interactive {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    intent
}
