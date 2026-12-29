//! Mouse-first desktop Live TV channel browser:
//! shared 56px top nav bar (with live channel search), channel toolbar (crimson accent bar,
//! count, inline category chips, HD/4K Only & Favorites toggles, Country picker),
//! 4-column live channel grid with 16:9 previews, and compact 28px bottom status bar.

use egui::{Align2, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, Ui, Vec2};

use crate::livetv::models::LiveChannel;
use crate::media::images::ImageCache;
use crate::state::{AppState, UiIntent};
use crate::ui::canvas::Canvas;
use crate::ui::icons;
use crate::ui::theme;
use crate::ui::topbar::{self, TOPBAR_H};

const TOOLBAR_H: f32 = 48.0;
const STATUS_H: f32 = 28.0;
const PAGE_MARGIN: f32 = 24.0;
const GRID_GUTTER: f32 = 16.0;

pub fn render(
    ui: &mut Ui,
    canvas: &Canvas,
    state: &mut AppState,
    images: &mut ImageCache,
) -> UiIntent {
    let mut intent = UiIntent::None;
    let mut hovered_interactive = false;
    let kb_nav = state.keyboard_nav;

    ui.painter()
        .rect_filled(canvas.bounds, egui::CornerRadius::ZERO, theme::SURFACE);

    // --- 1. Shared 56px Top Navigation Bar ---
    let (tb_intent, tb_hover) = topbar::render(ui, canvas, state);
    if !matches!(tb_intent, UiIntent::None) {
        intent = tb_intent;
    }
    hovered_interactive |= tb_hover;

    // Wheel input belongs to the country dialog while it is open.
    let held_scroll = if state.livetv.show_country_modal {
        ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta))
    } else {
        Vec2::ZERO
    };

    let hd_only = state.livetv.hd_only;
    let filtered = state.livetv.filtered_indices();

    // --- 2. Channel Toolbar (48px) ---
    let toolbar_rect = Rect::from_min_size(
        Pos2::new(canvas.bounds.min.x, canvas.bounds.min.y + TOPBAR_H),
        Vec2::new(canvas.width(), TOOLBAR_H),
    );
    {
        let p = ui.painter();
        p.rect_filled(
            toolbar_rect,
            egui::CornerRadius::ZERO,
            theme::SURFACE_CONTAINER_LOW,
        );
        p.line_segment(
            [toolbar_rect.left_bottom(), toolbar_rect.right_bottom()],
            Stroke::new(1.0, theme::OUTLINE_VARIANT),
        );
    }

    let cy = toolbar_rect.center().y;
    let mut left_x = toolbar_rect.min.x + PAGE_MARGIN;

    // Crimson vertical accent bar + "Live TV" + channel count
    {
        let p = ui.painter();
        let accent = Rect::from_min_size(Pos2::new(left_x, cy - 11.0), Vec2::new(4.0, 22.0));
        canvas.draw_panel(p, accent, 2.0, theme::SECONDARY, None);
        left_x += 12.0;

        let title_font = theme::font_bold(18.0);
        let title_w = p
            .layout_no_wrap("Live TV".to_owned(), title_font.clone(), theme::ON_SURFACE)
            .size()
            .x;
        p.text(
            Pos2::new(left_x, cy),
            Align2::LEFT_CENTER,
            "Live TV",
            title_font,
            theme::ON_SURFACE,
        );
        left_x += title_w + 10.0;

        let count_text = if state.livetv.loading {
            "Loading…".to_string()
        } else {
            format!("{} channels", filtered.len())
        };
        let count_font = theme::font_mono(12.0);
        let count_w = p
            .layout_no_wrap(count_text.clone(), count_font.clone(), theme::OUTLINE)
            .size()
            .x;
        p.text(
            Pos2::new(left_x, cy + 1.0),
            Align2::LEFT_CENTER,
            &count_text,
            count_font,
            theme::OUTLINE,
        );
        left_x += count_w + 20.0;
    }

    // Right side of toolbar: Country pill + Favorites toggle + HD / 4K Only toggle
    let mut right_x = toolbar_rect.max.x - PAGE_MARGIN;

    // Country Picker button
    let country_label = format!(
        "{} ({})",
        state.livetv.country_flag,
        state.livetv.country_code.replace('_', " ")
    );
    let ctrl_font = theme::font_medium(12.0);
    let country_w = (ui
        .painter()
        .layout_no_wrap(country_label.clone(), ctrl_font.clone(), theme::ON_SURFACE)
        .size()
        .x
        + 22.0)
        .clamp(78.0, 150.0);
    let country_rect = Rect::from_min_size(
        Pos2::new(right_x - country_w, cy - 14.0),
        Vec2::new(country_w, 28.0),
    );
    let country_resp = ui
        .interact(
            country_rect,
            ui.id().with("ltv_country_btn"),
            Sense::click(),
        )
        .on_hover_text("Select country / playlist");
    if country_resp.hovered() {
        hovered_interactive = true;
    }
    {
        let p = ui.painter();
        canvas.draw_panel(
            p,
            country_rect,
            theme::RADIUS_CONTROL,
            if country_resp.hovered() {
                theme::SURFACE_CONTAINER_HIGH
            } else {
                theme::SURFACE_CONTAINER
            },
            Some((
                1.0,
                if country_resp.hovered() {
                    theme::OUTLINE
                } else {
                    theme::OUTLINE_VARIANT
                },
            )),
        );
        canvas.draw_text_ellipsis(
            p,
            country_rect.center(),
            Align2::CENTER_CENTER,
            &country_label,
            ctrl_font.clone(),
            theme::ON_SURFACE,
            country_w - 14.0,
        );
    }
    if country_resp.clicked() {
        state.livetv.show_country_modal = !state.livetv.show_country_modal;
    }
    right_x -= country_w + 8.0;

    // Favorites toggle
    let fav_active = state
        .livetv
        .selected_category
        .eq_ignore_ascii_case("Favorites");
    let fav_w = 90.0;
    let fav_rect = Rect::from_min_size(
        Pos2::new(right_x - fav_w, cy - 14.0),
        Vec2::new(fav_w, 28.0),
    );
    let fav_resp = ui.interact(fav_rect, ui.id().with("ltv_fav_toggle"), Sense::click());
    if fav_resp.hovered() {
        hovered_interactive = true;
    }
    {
        let p = ui.painter();
        canvas.draw_panel(
            p,
            fav_rect,
            theme::RADIUS_PILL,
            if fav_active || fav_resp.hovered() {
                theme::SURFACE_CONTAINER_HIGH
            } else {
                theme::SURFACE_CONTAINER
            },
            Some((
                1.0,
                if fav_active {
                    theme::SECONDARY
                } else if fav_resp.hovered() {
                    theme::OUTLINE
                } else {
                    theme::OUTLINE_VARIANT
                },
            )),
        );
        icons::draw_star(
            p,
            Pos2::new(fav_rect.min.x + 14.0, cy),
            4.5,
            if fav_active {
                theme::SECONDARY
            } else {
                theme::OUTLINE
            },
        );
        p.text(
            Pos2::new(fav_rect.min.x + 24.0, cy),
            Align2::LEFT_CENTER,
            "Favorites",
            ctrl_font.clone(),
            if fav_active {
                theme::ON_SURFACE
            } else {
                theme::ON_SURFACE_VARIANT
            },
        );
    }
    if fav_resp.clicked() {
        state.livetv.selected_category = if fav_active {
            "All".to_string()
        } else {
            "Favorites".to_string()
        };
        state.livetv.focused_index = 0;
    }
    right_x -= fav_w + 8.0;

    // HD / 4K Only toggle
    let hd_w = 96.0;
    let hd_rect = Rect::from_min_size(Pos2::new(right_x - hd_w, cy - 14.0), Vec2::new(hd_w, 28.0));
    let hd_resp = ui.interact(hd_rect, ui.id().with("ltv_hd_toggle"), Sense::click());
    if hd_resp.hovered() {
        hovered_interactive = true;
    }
    {
        let p = ui.painter();
        canvas.draw_panel(
            p,
            hd_rect,
            theme::RADIUS_PILL,
            if hd_only || hd_resp.hovered() {
                theme::SURFACE_CONTAINER_HIGH
            } else {
                theme::SURFACE_CONTAINER
            },
            Some((
                1.0,
                if hd_only {
                    theme::PRIMARY
                } else if hd_resp.hovered() {
                    theme::OUTLINE
                } else {
                    theme::OUTLINE_VARIANT
                },
            )),
        );
        p.text(
            hd_rect.center(),
            Align2::CENTER_CENTER,
            "HD / 4K Only",
            ctrl_font.clone(),
            if hd_only {
                theme::PRIMARY
            } else {
                theme::ON_SURFACE_VARIANT
            },
        );
    }
    if hd_resp.clicked() {
        state.livetv.hd_only = !hd_only;
        ui.ctx().request_repaint();
        state.livetv.focused_index = 0;
    }
    right_x -= hd_w + 14.0;

    // Center inline category filter chips (wheel-scrollable)
    let cats_w = (right_x - left_x).max(80.0);
    let cats_rect = Rect::from_min_size(Pos2::new(left_x, cy - 15.0), Vec2::new(cats_w, 30.0));
    if ui.rect_contains_pointer(cats_rect) {
        ui.input_mut(|i| {
            i.smooth_scroll_delta.x += i.smooth_scroll_delta.y;
            i.smooth_scroll_delta.y = 0.0;
        });
    }
    let categories = ordered_categories(&state.livetv.categories());
    // Wide windows list categories in a sidebar instead of toolbar chips.
    let wide = canvas.width() >= 1000.0;
    let chips_rect = if wide {
        Rect::from_min_size(cats_rect.min, Vec2::ZERO)
    } else {
        cats_rect
    };
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(chips_rect), |ui| {
        if wide {
            return;
        }
        egui::ScrollArea::horizontal()
            .id_salt("ltv_cats_scroll")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for cat in &categories {
                        if cat.eq_ignore_ascii_case("Favorites") {
                            continue;
                        }
                        let active = state.livetv.selected_category.eq_ignore_ascii_case(cat);
                        let btn = egui::Button::new(
                            egui::RichText::new(cat)
                                .font(theme::font_medium(12.0))
                                .color(if active {
                                    theme::PRIMARY
                                } else {
                                    theme::ON_SURFACE_VARIANT
                                }),
                        )
                        .fill(if active {
                            theme::SURFACE_CONTAINER_HIGH
                        } else {
                            theme::SURFACE_CONTAINER
                        })
                        .stroke(Stroke::new(
                            1.0,
                            if active {
                                theme::PRIMARY
                            } else {
                                theme::OUTLINE_VARIANT
                            },
                        ))
                        .min_size(Vec2::new(0.0, 26.0))
                        .corner_radius(theme::corner_radius(theme::RADIUS_PILL));
                        let chip = ui.add(btn);
                        if chip.hovered() {
                            hovered_interactive = true;
                        }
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

    // --- 3. Category sidebar, channel grid, preview panel ---
    let mut grid_rect = Rect::from_min_max(
        Pos2::new(canvas.bounds.min.x, toolbar_rect.max.y),
        Pos2::new(canvas.bounds.max.x, canvas.bounds.max.y - STATUS_H),
    );
    if wide {
        let side = Rect::from_min_max(
            grid_rect.min + Vec2::new(PAGE_MARGIN, 12.0),
            Pos2::new(grid_rect.min.x + PAGE_MARGIN + 160.0, grid_rect.max.y),
        );
        let panel = Rect::from_min_max(
            Pos2::new(grid_rect.max.x - PAGE_MARGIN - 260.0, grid_rect.min.y + 12.0),
            grid_rect.max - Vec2::new(PAGE_MARGIN, 0.0),
        );
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(side), |ui| {
            ui.set_clip_rect(side);
            egui::ScrollArea::vertical()
                .id_salt("ltv_side_cats")
                .show(ui, |ui| {
                    for cat in &categories {
                        if cat.eq_ignore_ascii_case("Favorites") {
                            continue;
                        }
                        let active = state.livetv.selected_category.eq_ignore_ascii_case(cat);
                        let resp = ui.add_sized(
                            [150.0, 28.0],
                            egui::SelectableLabel::new(active, cat.as_str()),
                        );
                        hovered_interactive |= resp.hovered();
                        if resp.clicked() {
                            state.livetv.selected_category = cat.clone();
                            state.livetv.focused_index = 0;
                        }
                    }
                });
        });
        let focused = filtered
            .get(state.livetv.focused_index)
            .and_then(|&i| state.livetv.channels.get(i))
            .cloned();
        if let Some(ch) = focused {
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(panel), |ui| {
                ui.label(
                    egui::RichText::new(&ch.name)
                        .font(theme::font_bold(18.0))
                        .color(theme::ON_SURFACE),
                );
                ui.label(
                    egui::RichText::new(format!("● LIVE · {}", ch.category.trim()))
                        .font(theme::font_regular(12.0))
                        .color(theme::SECONDARY),
                );
                ui.add_space(8.0);
                let watch = egui::Button::new(
                    egui::RichText::new("Watch")
                        .font(theme::font_bold(13.0))
                        .color(theme::ON_PRIMARY),
                )
                .fill(theme::PRIMARY)
                .min_size(Vec2::new(260.0, 34.0));
                if ui.add(watch).clicked() {
                    intent = UiIntent::PlayLiveChannel(ch.clone());
                }
                let is_fav = state.livetv.favorite_keys.contains(&ch.identity_key());
                let label = if is_fav { "Remove favorite" } else { "+ Favorite" };
                let fav = egui::Button::new(label).min_size(Vec2::new(260.0, 30.0));
                if ui.add(fav).clicked() {
                    intent = UiIntent::ToggleLiveFavorite(ch.clone());
                }
            });
        }
        grid_rect.min.x = side.max.x - PAGE_MARGIN + 8.0;
        grid_rect.max.x = panel.min.x + PAGE_MARGIN - 8.0;
    }
    let player_label = {
        if cfg!(feature = "embedded-player") {
            Some("libmpv".to_string())
        } else {
            crate::ui::player_label(&state.modals.selected_player)
        }
    };

    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(grid_rect), |ui| {
        if let Some(err) = &state.livetv.error {
            ui.add_space(24.0);
            ui.horizontal(|ui| {
                ui.add_space(PAGE_MARGIN);
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new(err)
                            .font(theme::font_medium(14.0))
                            .color(theme::SECONDARY),
                    );
                    ui.add_space(10.0);
                    let retry_btn = egui::Button::new(
                        egui::RichText::new("Retry")
                            .font(theme::font_bold(13.0))
                            .color(theme::ON_SECONDARY_CONTAINER),
                    )
                    .fill(theme::SECONDARY)
                    .min_size(Vec2::new(96.0, 32.0))
                    .corner_radius(theme::corner_radius(theme::RADIUS_CONTROL));
                    if ui.add(retry_btn).clicked() {
                        intent = UiIntent::SelectLiveTvCountry(
                            state.livetv.country_code.clone(),
                            state.livetv.country_name.clone(),
                            state.livetv.country_flag.clone(),
                        );
                    }
                });
            });
            return;
        }
        if state.livetv.loading && filtered.is_empty() {
            ui.add_space(24.0);
            ui.horizontal(|ui| {
                ui.add_space(PAGE_MARGIN);
                ui.label(
                    egui::RichText::new("Fetching Live TV playlists…")
                        .font(theme::font_medium(14.0))
                        .color(theme::ON_SURFACE_VARIANT),
                );
            });
            return;
        }
        if filtered.is_empty() {
            ui.add_space(24.0);
            ui.horizontal(|ui| {
                ui.add_space(PAGE_MARGIN);
                ui.label(
                    egui::RichText::new("No channels match this filter.")
                        .font(theme::font_regular(14.0))
                        .color(theme::OUTLINE),
                );
            });
            return;
        }

        let inner_w = (grid_rect.width() - PAGE_MARGIN * 2.0 - 12.0).max(320.0);
        let cols = Canvas::responsive_cols(inner_w, 210.0, GRID_GUTTER, 2, 6);
        let card_w = ((inner_w - GRID_GUTTER * (cols as f32 - 1.0)) / cols as f32).max(200.0);
        state.livetv.grid_cols = cols;
        let preview_h = ((card_w - 20.0) * 9.0 / 16.0).round().clamp(96.0, 172.0);
        let card_h = 36.0 + preview_h + 28.0 + 38.0;

        egui::ScrollArea::vertical()
            .id_salt("ltv_grid_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(18.0);
                for (row_idx, chunk) in filtered.chunks(cols).enumerate() {
                    ui.horizontal(|ui| {
                        ui.add_space(PAGE_MARGIN);
                        ui.spacing_mut().item_spacing.x = GRID_GUTTER;
                        for (col_idx, &chan_idx) in chunk.iter().enumerate() {
                            let vis_idx = row_idx * cols + col_idx;
                            let Some(ch) = state.livetv.channels.get(chan_idx).cloned() else {
                                continue;
                            };
                            let active_border = kb_nav && vis_idx == state.livetv.focused_index;
                            let is_fav = state.livetv.favorite_keys.contains(&ch.identity_key());

                            let (tile_rect, resp_tile) =
                                ui.allocate_exact_size(Vec2::new(card_w, card_h), Sense::click());

                            if vis_idx == state.livetv.focused_index && state.livetv.scroll_to_focus
                            {
                                resp_tile.scroll_to_me(Some(egui::Align::Center));
                                state.livetv.scroll_to_focus = false;
                            }
                            if !ui.is_rect_visible(tile_rect) {
                                continue;
                            }
                            let resp = resp_tile;

                            // Favorite star in header
                            let live_badge_w = 38.0;
                            let star_rect = Rect::from_min_size(
                                Pos2::new(
                                    tile_rect.max.x - 10.0 - live_badge_w - 24.0,
                                    tile_rect.min.y + 8.0,
                                ),
                                Vec2::splat(20.0),
                            );
                            let star_resp = ui.interact(
                                star_rect,
                                ui.id().with(("ltv_fav", chan_idx)),
                                Sense::click(),
                            );

                            // Inline Play in mpv button in card footer
                            let play_btn_w = 94.0;
                            let play_btn_rect = Rect::from_min_size(
                                Pos2::new(
                                    tile_rect.max.x - 10.0 - play_btn_w,
                                    tile_rect.max.y - 34.0,
                                ),
                                Vec2::new(play_btn_w, 24.0),
                            );
                            let play_resp = ui.interact(
                                play_btn_rect,
                                ui.id().with(("ltv_play", chan_idx)),
                                Sense::click(),
                            );

                            let any_hover =
                                resp.hovered() || star_resp.hovered() || play_resp.hovered();
                            if any_hover {
                                hovered_interactive = true;
                            }

                            let p = ui.painter();
                            let card_bg = if any_hover {
                                theme::SURFACE_CONTAINER_HIGH
                            } else {
                                theme::SURFACE_CONTAINER
                            };
                            let border = if active_border {
                                Some((2.0, theme::SECONDARY))
                            } else if any_hover {
                                Some((1.0, theme::OUTLINE))
                            } else {
                                Some((1.0, theme::OUTLINE_VARIANT))
                            };
                            canvas.draw_panel(p, tile_rect, theme::RADIUS_CARD, card_bg, border);

                            // Header: channel name + favorite star + crimson LIVE pill
                            let hdr_cy = tile_rect.min.y + 18.0;
                            canvas.draw_text_ellipsis(
                                p,
                                Pos2::new(tile_rect.min.x + 12.0, hdr_cy),
                                Align2::LEFT_CENTER,
                                &ch.name,
                                theme::font_bold(13.0),
                                theme::ON_SURFACE,
                                (card_w - live_badge_w - 48.0).max(60.0),
                            );
                            if is_fav || any_hover {
                                icons::draw_star(
                                    p,
                                    star_rect.center(),
                                    5.0,
                                    if is_fav {
                                        theme::TERTIARY
                                    } else {
                                        theme::OUTLINE
                                    },
                                );
                            }
                            let live_rect = Rect::from_min_size(
                                Pos2::new(tile_rect.max.x - 10.0 - live_badge_w, hdr_cy - 9.0),
                                Vec2::new(live_badge_w, 18.0),
                            );
                            canvas.draw_panel(
                                p,
                                live_rect,
                                theme::RADIUS_BADGE,
                                theme::SECONDARY,
                                None,
                            );
                            p.text(
                                live_rect.center(),
                                Align2::CENTER_CENTER,
                                "LIVE",
                                theme::font_bold(9.5),
                                theme::ON_SECONDARY_CONTAINER,
                            );

                            // 16:9 preview thumbnail box with resolution badge
                            let preview_rect = Rect::from_min_size(
                                Pos2::new(tile_rect.min.x + 10.0, tile_rect.min.y + 36.0),
                                Vec2::new(card_w - 20.0, preview_h),
                            );
                            canvas.draw_panel(
                                p,
                                preview_rect,
                                theme::RADIUS_CONTROL,
                                theme::SURFACE_CONTAINER_LOWEST,
                                Some((1.0, theme::OUTLINE_VARIANT)),
                            );

                            let tex = ch
                                .logo_url
                                .as_deref()
                                .filter(|u| !u.is_empty())
                                .and_then(|u| images.get_or_request(ui.ctx(), u));
                            if let Some(tex) = tex {
                                canvas.draw_image_contain(
                                    p,
                                    &tex,
                                    preview_rect.shrink(14.0),
                                    theme::RADIUS_BADGE,
                                );
                            } else {
                                let initials: String = ch
                                    .name
                                    .split_whitespace()
                                    .filter_map(|w| w.chars().find(|c| c.is_alphanumeric()))
                                    .take(3)
                                    .collect();
                                p.text(
                                    preview_rect.center(),
                                    Align2::CENTER_CENTER,
                                    initials.to_uppercase(),
                                    theme::font_bold(24.0),
                                    theme::OUTLINE,
                                );
                            }

                            // Resolution badge (top-right of preview)
                            let res_tag = infer_channel_resolution(&ch);
                            if res_tag != "LIVE" {
                                let res_font = theme::font_mono(10.0);
                                let rw =
                                    p.layout_no_wrap(
                                        res_tag.to_owned(),
                                        res_font.clone(),
                                        theme::ON_SURFACE,
                                    )
                                    .size()
                                    .x + 10.0;
                                let res_rect = Rect::from_min_size(
                                    Pos2::new(
                                        preview_rect.max.x - rw - 6.0,
                                        preview_rect.min.y + 6.0,
                                    ),
                                    Vec2::new(rw, 17.0),
                                );
                                canvas.draw_panel(
                                    p,
                                    res_rect,
                                    theme::RADIUS_BADGE,
                                    theme::BADGE_BG,
                                    Some((1.0, theme::OUTLINE_VARIANT)),
                                );
                                p.text(
                                    res_rect.center(),
                                    Align2::CENTER_CENTER,
                                    res_tag,
                                    res_font,
                                    theme::ON_SURFACE,
                                );
                            }

                            // Category line
                            let prog_y = preview_rect.max.y + 12.0;
                            let prog_title = if ch.category.trim().is_empty() {
                                "Live Broadcast"
                            } else {
                                ch.category.trim()
                            };
                            canvas.draw_text_ellipsis(
                                p,
                                Pos2::new(tile_rect.min.x + 12.0, prog_y),
                                Align2::LEFT_CENTER,
                                prog_title,
                                theme::font_regular(11.5),
                                theme::ON_SURFACE_VARIANT,
                                card_w - 24.0,
                            );
                            // Footer row: stream format/bitrate + inline Play in mpv button
                            let foot_cy = tile_rect.max.y - 22.0;
                            let stream_meta = infer_stream_meta(&ch);
                            canvas.draw_text_ellipsis(
                                p,
                                Pos2::new(tile_rect.min.x + 12.0, foot_cy),
                                Align2::LEFT_CENTER,
                                &stream_meta,
                                theme::font_mono(11.0),
                                theme::OUTLINE,
                                (card_w - play_btn_w - 30.0).max(40.0),
                            );

                            canvas.draw_panel(
                                p,
                                play_btn_rect,
                                theme::RADIUS_CONTROL,
                                if play_resp.hovered() {
                                    theme::PRIMARY_BRIGHT
                                } else if any_hover {
                                    theme::PRIMARY
                                } else {
                                    theme::SURFACE_CONTAINER_HIGHEST
                                },
                                None,
                            );
                            let play_fg = if any_hover {
                                theme::ON_PRIMARY
                            } else {
                                theme::ON_SURFACE
                            };
                            icons::draw_play(
                                p,
                                Pos2::new(play_btn_rect.min.x + 12.0, play_btn_rect.center().y),
                                9.0,
                                play_fg,
                            );
                            canvas.draw_text_ellipsis(
                                p,
                                Pos2::new(play_btn_rect.min.x + 21.0, play_btn_rect.center().y),
                                Align2::LEFT_CENTER,
                                &player_label
                                    .as_ref()
                                    .map_or_else(|| "Play".to_string(), |n| format!("Play in {n}")),
                                theme::font_bold(11.0),
                                play_fg,
                                play_btn_w - 26.0,
                            );

                            if star_resp.clicked() {
                                intent = UiIntent::ToggleLiveFavorite(ch);
                            } else if play_resp.clicked() || resp.clicked() {
                                state.livetv.focused_index = vis_idx;
                                intent = UiIntent::PlayLiveChannel(ch);
                            }
                        }
                    });
                    ui.add_space(GRID_GUTTER);
                }
                ui.add_space(12.0);
            });
    });

    // --- 4. Compact 28px Bottom Status Bar ---
    draw_status_bar(ui, canvas, state, filtered.len());

    // --- 5. Country Picker Modal Overlay (fluid desktop dialog) ---
    ui.input_mut(|i| i.smooth_scroll_delta += held_scroll);
    if state.livetv.show_country_modal {
        let modal_w = (canvas.width() - 64.0).clamp(360.0, 480.0);
        let modal_h = (canvas.height() - 80.0).clamp(340.0, 540.0);
        let modal_rect =
            Rect::from_center_size(canvas.bounds.center(), Vec2::new(modal_w, modal_h));
        ui.painter().rect_filled(
            canvas.bounds,
            egui::CornerRadius::ZERO,
            Color32::from_rgba_premultiplied(0, 0, 0, 185),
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
            ui.painter(),
            modal_rect,
            theme::RADIUS_CARD,
            theme::SURFACE_CONTAINER,
            Some((1.0, theme::OUTLINE_VARIANT)),
        );
        ui.interact(
            modal_rect,
            ui.id().with("ltv_country_block"),
            Sense::click(),
        );

        let inner = modal_rect.shrink(20.0);
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Select Country / Playlist")
                        .font(theme::font_bold(16.0))
                        .color(theme::ON_SURFACE),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Close").clicked() {
                        state.livetv.show_country_modal = false;
                    }
                });
            });
            ui.add_space(10.0);
            ui.add(
                egui::TextEdit::singleline(&mut state.livetv.country_filter)
                    .hint_text("Filter country…")
                    .font(theme::font_regular(13.5))
                    .desired_width(ui.available_width()),
            );
            ui.add_space(10.0);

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
                        .min_size(Vec2::new(ui.available_width(), 34.0))
                        .corner_radius(theme::corner_radius(theme::RADIUS_CONTROL));
                        if ui.add(btn).clicked() {
                            state.livetv.show_country_modal = false;
                            intent = UiIntent::SelectLiveTvCountry(c.code, c.name, c.flag);
                        }
                        ui.add_space(6.0);
                    }
                });
        });
    }

    if hovered_interactive {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    intent
}

fn draw_status_bar(ui: &Ui, canvas: &Canvas, state: &AppState, visible_count: usize) {
    let bar = Rect::from_min_size(
        Pos2::new(canvas.bounds.min.x, canvas.bounds.max.y - STATUS_H),
        Vec2::new(canvas.width(), STATUS_H),
    );
    let p = ui.painter();
    p.rect_filled(bar, egui::CornerRadius::ZERO, theme::SURFACE_CONTAINER_LOW);
    p.line_segment(
        [bar.left_top(), bar.right_top()],
        Stroke::new(1.0, theme::OUTLINE_VARIANT),
    );
    let cy = bar.center().y;

    p.circle_filled(
        Pos2::new(bar.min.x + PAGE_MARGIN + 4.0, cy),
        3.5,
        theme::PRIMARY_BRIGHT,
    );
    let left_text = format!(
        "{visible_count} / {} channels loaded  ·  {}",
        state.livetv.channels.len(),
        state.livetv.country_name
    );
    canvas.draw_text_ellipsis(
        p,
        Pos2::new(bar.min.x + PAGE_MARGIN + 14.0, cy),
        Align2::LEFT_CENTER,
        &left_text,
        theme::font_mono(11.0),
        theme::ON_SURFACE_VARIANT,
        (canvas.width() * 0.48).max(180.0),
    );

    let backend = if cfg!(feature = "embedded-player") {
        "Player: built-in"
    } else {
        "Player: external"
    };
    let right_text = format!("{backend}   ·   DoH: {}", state.modals.doh_provider);
    canvas.draw_text_ellipsis(
        p,
        Pos2::new(bar.max.x - PAGE_MARGIN, cy),
        Align2::RIGHT_CENTER,
        &right_text,
        theme::font_mono(11.0),
        theme::OUTLINE,
        (canvas.width() * 0.48).max(200.0),
    );
}

fn ordered_categories(raw: &[String]) -> Vec<String> {
    let priority = ["All", "Sports", "Movies", "News", "Kids"];
    let mut out = Vec::with_capacity(raw.len());
    for p in priority {
        if let Some(found) = raw.iter().find(|c| c.eq_ignore_ascii_case(p)) {
            out.push(found.clone());
        }
    }
    for c in raw {
        if !out.iter().any(|x| x.eq_ignore_ascii_case(c)) {
            out.push(c.clone());
        }
    }
    out
}

fn infer_channel_resolution(ch: &LiveChannel) -> &'static str {
    let lower = ch.name.to_ascii_lowercase();
    if lower.contains("4k") || lower.contains("uhd") || lower.contains("2160") {
        "4K UHD"
    } else if lower.contains("fhd") || lower.contains("1080") {
        "1080p"
    } else if lower.contains("hd") || lower.contains("720") {
        "HD"
    } else {
        "LIVE"
    }
}

fn infer_stream_meta(ch: &LiveChannel) -> String {
    let lower = ch.stream_url.to_ascii_lowercase();
    let proto = if lower.contains(".mpd") {
        "DASH"
    } else if lower.contains(".m3u8") {
        "HLS"
    } else {
        "STREAM"
    };
    if !ch.source_tag.trim().is_empty() {
        format!("{} · {}", proto, ch.source_tag.trim())
    } else if ch.is_jiotv {
        format!("{proto} · JioTV")
    } else {
        proto.to_string()
    }
}
