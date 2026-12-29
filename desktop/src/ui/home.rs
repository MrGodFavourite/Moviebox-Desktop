//! High-density, mouse-first desktop Home browse screen:
//! shared 56px top nav bar, filter & sort toolbar, 4-column 16:9 Continue Watching grid,
//! 6-column 2:3 Trending / Library poster grid, and compact 28px footer.

use egui::{Align2, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use moviebox_tui::providers::models::ProviderKind;

use crate::media::images::ImageCache;
use crate::state::home::{HomeCard, HomeFilter, RowKind};
use crate::state::{AppState, UiIntent};
use crate::ui::canvas::Canvas;
use crate::ui::icons;
use crate::ui::theme;
use crate::ui::topbar::{self, TOPBAR_H};

const TOOLBAR_H: f32 = 44.0;
const FOOTER_H: f32 = 28.0;
/// Narrowest content width that fits Continue Watching beside the hero.
const SIDE_MIN_W: f32 = 860.0;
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

    let mut active_filter = state.home.filter;
    let active_sort = state.home.sort;
    let filtered_rows = state.home.visible_rows();
    let scroll_now = std::mem::take(&mut state.home.scroll_to_focus);

    let total_titles: usize = filtered_rows.iter().map(|r| r.cards.len()).sum();

    // --- 2. Filter & Sort Toolbar (44px) ---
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
    let mut px = toolbar_rect.min.x + PAGE_MARGIN;
    let pill_font = theme::font_medium(12.5);
    for filter in HomeFilter::ALL {
        let label = filter.label();
        let tw = ui
            .painter()
            .layout_no_wrap(label.to_owned(), pill_font.clone(), theme::ON_SURFACE)
            .size()
            .x;
        let w = tw + 24.0;
        let rect = Rect::from_min_size(Pos2::new(px, cy - 13.0), Vec2::new(w, 26.0));
        let resp = ui.interact(
            rect,
            ui.id().with(("home_filter", filter as u8)),
            Sense::click(),
        );
        if resp.hovered() {
            hovered_interactive = true;
        }
        let active = filter == active_filter;
        let fill = if active || resp.hovered() {
            theme::SURFACE_CONTAINER_HIGH
        } else {
            theme::SURFACE_CONTAINER
        };
        let stroke = if active {
            Some((1.0, theme::PRIMARY))
        } else if resp.hovered() {
            Some((1.0, theme::OUTLINE))
        } else {
            Some((1.0, theme::OUTLINE_VARIANT))
        };
        let p = ui.painter();
        canvas.draw_panel(p, rect, theme::RADIUS_PILL, fill, stroke);
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            pill_font.clone(),
            if active {
                theme::PRIMARY
            } else if resp.hovered() {
                theme::ON_SURFACE
            } else {
                theme::ON_SURFACE_VARIANT
            },
        );
        if resp.clicked() {
            active_filter = filter;
            state.home.filter = filter;
            state.home.settle();
            ui.ctx().request_repaint();
        }
        px += w + 8.0;
    }

    // Hide or show the Continue Watching row
    if state.home.query.trim().is_empty() {
        let label = if state.home.hide_history {
            "Show history"
        } else {
            "Hide history"
        };
        let rect = Rect::from_min_size(Pos2::new(px + 12.0, cy - 13.0), Vec2::new(104.0, 26.0));
        let resp = ui.interact(rect, ui.id().with("home_history_toggle"), Sense::click());
        hovered_interactive |= resp.hovered();
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            theme::font_medium(12.5),
            if resp.hovered() {
                theme::ON_SURFACE
            } else {
                theme::OUTLINE
            },
        );
        if resp.clicked() {
            state.home.hide_history = !state.home.hide_history;
            state
                .prefs
                .set_bool("hide_continue_watching", state.home.hide_history);
            state.home.settle();
            ui.ctx().request_repaint();
        }
    }

    // Right side of toolbar: Sort button + total title count
    let sort_label = format!("Sort: {}", active_sort.label());
    let sort_font = theme::font_medium(12.5);
    let sort_w = ui
        .painter()
        .layout_no_wrap(sort_label.clone(), sort_font.clone(), theme::ON_SURFACE)
        .size()
        .x
        + 24.0;
    let sort_rect = Rect::from_min_size(
        Pos2::new(toolbar_rect.max.x - PAGE_MARGIN - sort_w, cy - 13.0),
        Vec2::new(sort_w, 26.0),
    );
    let sort_resp = ui.interact(sort_rect, ui.id().with("home_sort_btn"), Sense::click());
    if sort_resp.hovered() {
        hovered_interactive = true;
    }
    {
        let p = ui.painter();
        canvas.draw_panel(
            p,
            sort_rect,
            theme::RADIUS_CONTROL,
            if sort_resp.hovered() {
                theme::SURFACE_CONTAINER_HIGH
            } else {
                theme::SURFACE_CONTAINER
            },
            Some((
                1.0,
                if sort_resp.hovered() {
                    theme::OUTLINE
                } else {
                    theme::OUTLINE_VARIANT
                },
            )),
        );
        p.text(
            sort_rect.center(),
            Align2::CENTER_CENTER,
            &sort_label,
            sort_font,
            if sort_resp.hovered() {
                theme::ON_SURFACE
            } else {
                theme::ON_SURFACE_VARIANT
            },
        );

        let count_text = format!("{total_titles} titles");
        p.text(
            Pos2::new(sort_rect.min.x - 14.0, cy),
            Align2::RIGHT_CENTER,
            &count_text,
            theme::font_mono(12.0),
            theme::OUTLINE,
        );
    }
    if sort_resp.clicked() {
        state.home.sort = active_sort.next();
        ui.ctx().request_repaint();
    }

    // --- 3. Fluid Vertical Scrollable Content Area ---
    let body_rect = Rect::from_min_max(
        Pos2::new(canvas.bounds.min.x, toolbar_rect.max.y),
        Pos2::new(canvas.bounds.max.x, canvas.bounds.max.y - FOOTER_H),
    );

    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(body_rect), |ui| {
        egui::ScrollArea::vertical()
            .id_salt("home_main_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let inner_w = (body_rect.width() - PAGE_MARGIN * 2.0 - 12.0).max(320.0);
                ui.add_space(20.0);

                if filtered_rows.is_empty() {
                    ui.horizontal(|ui| {
                        ui.add_space(PAGE_MARGIN);
                        ui.vertical(|ui| {
                            let msg =
                                state
                                    .home
                                    .error
                                    .as_deref()
                                    .unwrap_or(if state.home.loading {
                                        "Loading catalog…"
                                    } else if active_filter != HomeFilter::AllMedia {
                                        "No titles match the selected filter."
                                    } else {
                                        "Press / or M to search for a movie or series."
                                    });
                            ui.label(
                                egui::RichText::new(msg)
                                    .font(theme::font_regular(15.0))
                                    .color(theme::ON_SURFACE_VARIANT),
                            );
                            if active_filter != HomeFilter::AllMedia {
                                ui.add_space(10.0);
                                let reset = egui::Button::new(
                                    egui::RichText::new("Reset Filter")
                                        .font(theme::font_medium(13.0))
                                        .color(theme::ON_PRIMARY),
                                )
                                .fill(theme::PRIMARY)
                                .corner_radius(theme::corner_radius(theme::RADIUS_CONTROL));
                                if ui.add(reset).clicked() {
                                    state.home.filter = HomeFilter::AllMedia;
                                }
                            }
                        });
                    });
                    return;
                }

                let browsing = state.home.query.trim().is_empty();
                let mut side_shown = false;
                if browsing {
                    let featured = filtered_rows
                        .iter()
                        .find(|r| r.kind == RowKind::Results)
                        .and_then(|r| r.cards.first());
                    if let Some(card) = featured {
                        let side = filtered_rows
                            .iter()
                            .enumerate()
                            .find(|(_, r)| r.kind == RowKind::ContinueWatching)
                            .filter(|_| inner_w >= SIDE_MIN_W);
                        let side_w = (inner_w * 0.25).clamp(260.0, 340.0);
                        let hero_w = if side.is_some() {
                            inner_w - side_w - GRID_GUTTER
                        } else {
                            inner_w
                        };
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            let (clicked, hov) = draw_hero(ui, canvas, card, hero_w, images);
                            hovered_interactive |= hov;
                            if clicked {
                                intent = UiIntent::OpenCard(card.clone());
                            }
                            let Some((row_idx, row)) = side else {
                                return;
                            };
                            ui.add_space(GRID_GUTTER);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 6.0;
                                ui.label(
                                    egui::RichText::new(&row.title)
                                        .font(theme::font_bold(15.0))
                                        .color(theme::ON_SURFACE),
                                );
                                let focus_row = state.home.focused_row == Some(row_idx);
                                let selected = state.home.col_for(row.kind, row.cards.len());
                                state.home.grid_cols.insert(row.kind, row.cards.len().max(1));
                                // Four rows fit beside the hero; follow the selection.
                                let first = selected.saturating_sub(3);
                                for (idx, card) in
                                    row.cards.iter().enumerate().skip(first).take(4)
                                {
                                    let (clicked, removed, hov) = draw_side_card(
                                        ui,
                                        canvas,
                                        card,
                                        side_w,
                                        kb_nav && focus_row && idx == selected,
                                        images,
                                        idx,
                                    );
                                    hovered_interactive |= hov;
                                    if removed {
                                        intent = UiIntent::RemoveHistory(
                                            card.provider,
                                            card.id.clone(),
                                        );
                                    } else if clicked {
                                        state.home.select_card(row_idx, row.kind, idx);
                                        intent = UiIntent::OpenCard(card.clone());
                                    }
                                }
                            });
                        });
                        ui.add_space(20.0);
                        side_shown = side.is_some();
                    }
                }

                for (row_idx, row) in filtered_rows.iter().enumerate() {
                    if side_shown && row.kind == RowKind::ContinueWatching {
                        continue;
                    }
                    let is_focus_row = state.home.focused_row == Some(row_idx);
                    let row_focused = kb_nav && is_focus_row;
                    let selected_col = state.home.col_for(row.kind, row.cards.len());

                    // Section header: title, accent line, and arrows for rails
                    let mut step = 0.0;
                    ui.horizontal(|ui| {
                        ui.add_space(PAGE_MARGIN);
                        ui.label(
                            egui::RichText::new(&row.title)
                                .font(theme::font_bold(16.0))
                                .color(theme::ON_SURFACE),
                        );
                        if browsing {
                            ui.add_space(16.0);
                            if ui.button("  <  ").clicked() {
                                step = -inner_w * 0.8;
                            }
                            if ui.button("  >  ").clicked() {
                                step = inner_w * 0.8;
                            }
                        }
                    });
                    ui.add_space(8.0);
                    let mut rail = egui::ScrollArea::horizontal()
                        .id_salt(("home_rail", row_idx));
                    if step != 0.0 {
                        let now = state.home.row_scroll_offsets.get(&row.kind);
                        let next = (now.copied().unwrap_or(0.0) + step).max(0.0);
                        rail = rail.horizontal_scroll_offset(next);
                    }

                    if row.kind == RowKind::ContinueWatching {
                        let card_w = (inner_w / 3.4).clamp(240.0, 340.0);
                        let card_h = (card_w * 9.0 / 16.0).round();
                        // One rail: Up/Down leave the row, Left/Right walk along it.
                        state.home.grid_cols.insert(row.kind, row.cards.len().max(1));

                        let out = rail.show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.add_space(PAGE_MARGIN);
                                    ui.spacing_mut().item_spacing.x = GRID_GUTTER;
                                    for (idx, card) in row.cards.iter().enumerate() {
                                        let (clicked, removed, hov) = draw_continue_card(
                                            ui,
                                            canvas,
                                            card,
                                            card_w,
                                            card_h,
                                            row_focused && idx == selected_col,
                                            images,
                                            idx,
                                            scroll_now && is_focus_row && idx == selected_col,
                                        );
                                        hovered_interactive |= hov;
                                        if removed {
                                            intent = UiIntent::RemoveHistory(
                                                card.provider,
                                                card.id.clone(),
                                            );
                                        } else if clicked {
                                            state.home.select_card(row_idx, row.kind, idx);
                                            intent = UiIntent::OpenCard(card.clone());
                                        }
                                    }
                                    ui.add_space(PAGE_MARGIN);
                                });
                            });
                        state
                            .home
                            .row_scroll_offsets
                            .insert(row.kind, out.state.offset.x);
                    } else if browsing {
                        let card_w = (inner_w / 8.2).clamp(120.0, 170.0);
                        let poster_h = (card_w * 1.5).round();
                        state.home.grid_cols.insert(row.kind, row.cards.len().max(1));

                        let out = rail.show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.add_space(PAGE_MARGIN);
                                ui.spacing_mut().item_spacing.x = GRID_GUTTER;
                                for (idx, card) in row.cards.iter().enumerate() {
                                    let (clicked, hov) = draw_poster_card(
                                        ui,
                                        canvas,
                                        card,
                                        card_w,
                                        poster_h,
                                        poster_h + 46.0,
                                        row_focused && idx == selected_col,
                                        images,
                                        scroll_now && is_focus_row && idx == selected_col,
                                    );
                                    hovered_interactive |= hov;
                                    if clicked {
                                        state.home.select_card(row_idx, row.kind, idx);
                                        intent = UiIntent::OpenCard(card.clone());
                                    }
                                }
                                ui.add_space(PAGE_MARGIN);
                            });
                        });
                        state
                            .home
                            .row_scroll_offsets
                            .insert(row.kind, out.state.offset.x);
                    } else {
                        let cols = Canvas::responsive_cols(inner_w, 175.0, GRID_GUTTER, 3, 6);
                        let card_w = ((inner_w - GRID_GUTTER * (cols as f32 - 1.0)) / cols as f32)
                            .max(130.0);
                        state.home.grid_cols.insert(row.kind, cols);
                        let poster_h = (card_w * 1.5).round();
                        let card_h = poster_h + 46.0;

                        for (chunk_idx, chunk) in row.cards.chunks(cols).enumerate() {
                            ui.horizontal(|ui| {
                                ui.add_space(PAGE_MARGIN);
                                ui.spacing_mut().item_spacing.x = GRID_GUTTER;
                                for (c_idx, card) in chunk.iter().enumerate() {
                                    let idx = chunk_idx * cols + c_idx;
                                    let is_kb = row_focused && idx == selected_col;
                                    let (clicked, hov) = draw_poster_card(
                                        ui,
                                        canvas,
                                        card,
                                        card_w,
                                        poster_h,
                                        card_h,
                                        is_kb,
                                        images,
                                        scroll_now && is_focus_row && idx == selected_col,
                                    );
                                    hovered_interactive |= hov;
                                    if clicked {
                                        state.home.select_card(row_idx, row.kind, idx);
                                        intent = UiIntent::OpenCard(card.clone());
                                    }
                                }
                            });
                            ui.add_space(GRID_GUTTER);
                        }
                    }

                    ui.add_space(12.0);
                }

                ui.add_space(16.0);
            });
    });

    // --- 4. Compact 28px Footer ---
    draw_footer(ui, canvas, state);

    if hovered_interactive {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    intent
}

/// Large featured banner: dimmed artwork behind, poster on the right.
fn draw_hero(
    ui: &mut Ui,
    canvas: &Canvas,
    card: &HomeCard,
    inner_w: f32,
    images: &mut ImageCache,
) -> (bool, bool) {
    let mut clicked = false;
    let mut hovered = false;
    ui.horizontal(|ui| {
        ui.add_space(PAGE_MARGIN);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(inner_w, 240.0), Sense::hover());
        if !ui.is_rect_visible(rect) {
            return;
        }
        let button = Rect::from_min_size(
            Pos2::new(rect.min.x + 175.0, rect.max.y - 52.0),
            Vec2::new(128.0, 32.0),
        );
        let resp = ui.interact(button, ui.id().with("hero_open"), Sense::click());
        clicked = resp.clicked();
        hovered = resp.hovered();

        let tex = card
            .poster_url
            .as_deref()
            .and_then(|u| images.get_or_request(ui.ctx(), u));
        let p = ui.painter();
        canvas.draw_panel(p, rect, theme::RADIUS_CARD, theme::SURFACE_CONTAINER, None);
        if let Some(tex) = tex {
            canvas.draw_image_cover(p, &tex, rect, theme::RADIUS_CARD);
            p.rect_filled(
                rect,
                canvas.radius(theme::RADIUS_CARD),
                Color32::from_black_alpha(195),
            );
            let art = Rect::from_min_size(rect.min + Vec2::splat(16.0), Vec2::new(139.0, 208.0));
            canvas.draw_image_cover(p, &tex, art, theme::RADIUS_CONTROL);
        }

        let text_w = rect.width() - 195.0;
        canvas.draw_text_ellipsis(
            p,
            Pos2::new(rect.min.x + 175.0, rect.max.y - 100.0),
            Align2::LEFT_CENTER,
            &card.title,
            theme::font_bold(26.0),
            theme::ON_SURFACE,
            text_w,
        );
        let mut meta = card.media_label();
        if !card.year.trim().is_empty() {
            meta.push_str("  ·  ");
            meta.push_str(card.year.trim());
        }
        canvas.draw_text_ellipsis(
            p,
            Pos2::new(rect.min.x + 175.0, rect.max.y - 72.0),
            Align2::LEFT_CENTER,
            &meta,
            theme::font_regular(14.0),
            theme::ON_SURFACE_VARIANT,
            text_w,
        );
        let fill = if hovered {
            theme::PRIMARY_BRIGHT
        } else {
            theme::PRIMARY
        };
        canvas.draw_panel(p, button, theme::RADIUS_PILL, fill, None);
        p.text(
            button.center(),
            Align2::CENTER_CENTER,
            "View details",
            theme::font_bold(14.0),
            theme::ON_PRIMARY,
        );
    });
    (clicked, hovered)
}

/// Compact Continue Watching row: thumbnail, title, time left and progress.
fn draw_side_card(
    ui: &mut Ui,
    canvas: &Canvas,
    card: &HomeCard,
    width: f32,
    kb_focused: bool,
    images: &mut ImageCache,
    idx: usize,
) -> (bool, bool, bool) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 49.0), Sense::click());
    let close_rect = Rect::from_center_size(
        Pos2::new(rect.max.x - 16.0, rect.center().y),
        Vec2::splat(24.0),
    );
    let close = ui.interact(close_rect, ui.id().with(("cw_side_remove", idx)), Sense::click());
    let hovered = ui.rect_contains_pointer(rect);
    let p = ui.painter();
    let (fill, stroke) = if kb_focused {
        (theme::SURFACE_CONTAINER_HIGH, Some((2.0, theme::PRIMARY)))
    } else if hovered {
        (theme::SURFACE_CONTAINER_HIGH, None)
    } else {
        (theme::SURFACE_CONTAINER_LOW, None)
    };
    canvas.draw_panel(p, rect, theme::RADIUS_CONTROL, fill, stroke);
    let thumb = Rect::from_min_size(rect.min + Vec2::splat(5.0), Vec2::new(64.0, 39.0));
    canvas.draw_panel(p, thumb, theme::RADIUS_BADGE, theme::SURFACE_CONTAINER_HIGHEST, None);
    if let Some(tex) = card
        .poster_url
        .as_deref()
        .and_then(|u| images.get_or_request(ui.ctx(), u))
    {
        canvas.draw_image_cover(p, &tex, thumb, theme::RADIUS_BADGE);
    }
    let x = thumb.max.x + 10.0;
    let text_w = (rect.max.x - x - 34.0).max(20.0);
    canvas.draw_text_ellipsis(
        p,
        Pos2::new(x, rect.min.y + 13.0),
        Align2::LEFT_CENTER,
        &card.title,
        theme::font_medium(12.5),
        theme::ON_SURFACE,
        text_w,
    );
    let sub = remaining_label(card).unwrap_or_else(|| card.media_label());
    canvas.draw_text_ellipsis(
        p,
        Pos2::new(x, rect.min.y + 29.0),
        Align2::LEFT_CENTER,
        &sub,
        theme::font_regular(11.0),
        theme::OUTLINE,
        text_w,
    );
    let pct = card.progress.unwrap_or(0.0).clamp(0.0, 100.0) / 100.0;
    let track = Rect::from_min_size(Pos2::new(x, rect.max.y - 9.0), Vec2::new(text_w, 2.0));
    p.rect_filled(track, theme::corner_radius(1.0), theme::SURFACE_CONTAINER_HIGHEST);
    let bar = Rect::from_min_size(track.min, Vec2::new(text_w * pct, 2.0));
    p.rect_filled(bar, theme::corner_radius(1.0), theme::PRIMARY);
    let cross = if close.hovered() {
        theme::SECONDARY
    } else {
        theme::OUTLINE
    };
    p.text(close_rect.center(), Align2::CENTER_CENTER, "×", theme::font_regular(16.0), cross);
    let removed = close.clicked() || resp.secondary_clicked();
    (resp.clicked(), removed, hovered)
}

#[allow(clippy::too_many_arguments)]
fn draw_continue_card(
    ui: &mut Ui,
    canvas: &Canvas,
    card: &HomeCard,
    card_w: f32,
    card_h: f32,
    kb_focused: bool,
    images: &mut ImageCache,
    idx: usize,
    scroll_here: bool,
) -> (bool, bool, bool) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(card_w, card_h), Sense::click());
    if scroll_here {
        resp.scroll_to_me(Some(egui::Align::Center));
    }
    if !ui.is_rect_visible(rect) {
        return (false, false, false);
    }
    let hovered = ui.rect_contains_pointer(rect);
    let close_rect = Rect::from_min_size(
        Pos2::new(rect.max.x - 34.0, rect.min.y + 8.0),
        Vec2::splat(26.0),
    );
    let close = ui.interact(close_rect, ui.id().with(("cw_remove", idx)), Sense::click());

    // Gentle lift and shadow, matching the poster cards.
    let lift = ui.ctx().animate_bool(resp.id, hovered || kb_focused);
    let rect = rect.expand(3.0 * lift);
    let p = ui.painter();
    if lift > 0.0 {
        let shadow = egui::epaint::Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: Color32::from_black_alpha((150.0 * lift) as u8),
        };
        p.add(shadow.as_shape(rect, canvas.radius(theme::RADIUS_CARD)));
    }
    canvas.draw_panel(p, rect, theme::RADIUS_CARD, theme::SURFACE_CONTAINER, None);
    if let Some(tex) = card
        .poster_url
        .as_deref()
        .and_then(|u| images.get_or_request(ui.ctx(), u))
    {
        canvas.draw_image_cover(p, &tex, rect, theme::RADIUS_CARD);
    }

    // Fade to black so the title stays readable on any artwork.
    let top = rect.max.y - card_h * 0.6;
    let clear = Color32::TRANSPARENT;
    let dark = Color32::from_black_alpha(235);
    let mut fade = egui::Mesh::default();
    fade.colored_vertex(Pos2::new(rect.min.x, top), clear);
    fade.colored_vertex(Pos2::new(rect.max.x, top), clear);
    fade.colored_vertex(Pos2::new(rect.max.x, rect.max.y - 4.0), dark);
    fade.colored_vertex(Pos2::new(rect.min.x, rect.max.y - 4.0), dark);
    fade.add_triangle(0, 1, 2);
    fade.add_triangle(0, 2, 3);
    p.add(egui::Shape::mesh(fade));

    let text_w = card_w - 28.0;
    canvas.draw_text_ellipsis(
        p,
        Pos2::new(rect.min.x + 14.0, rect.max.y - 42.0),
        Align2::LEFT_CENTER,
        &card.title,
        theme::font_bold(15.0),
        theme::ON_SURFACE,
        text_w,
    );
    let mut sub = card.media_label();
    if let Some(rem) = remaining_label(card) {
        sub.push_str("  ·  ");
        sub.push_str(&rem);
    }
    canvas.draw_text_ellipsis(
        p,
        Pos2::new(rect.min.x + 14.0, rect.max.y - 24.0),
        Align2::LEFT_CENTER,
        &sub,
        theme::font_regular(12.0),
        theme::ON_SURFACE_VARIANT,
        text_w,
    );

    let pct = card.progress.unwrap_or(0.0).clamp(0.0, 100.0) / 100.0;
    let track = Rect::from_min_size(
        Pos2::new(rect.min.x + 14.0, rect.max.y - 11.0),
        Vec2::new(text_w, 3.0),
    );
    p.rect_filled(track, theme::corner_radius(2.0), Color32::from_white_alpha(60));
    if pct > 0.0 {
        let fill = Rect::from_min_size(track.min, Vec2::new((text_w * pct).max(4.0), 3.0));
        p.rect_filled(fill, theme::corner_radius(2.0), theme::PRIMARY);
    }

    if hovered || kb_focused {
        let c = rect.center() - Vec2::new(0.0, 12.0);
        p.circle_filled(c, 22.0, theme::PRIMARY);
        icons::draw_play(p, c, 16.0, theme::ON_PRIMARY);
        canvas.draw_panel(
            p,
            rect,
            theme::RADIUS_CARD,
            Color32::TRANSPARENT,
            Some((2.0, theme::PRIMARY)),
        );
        // Remove button (right-click on the card does the same).
        let bg = if close.hovered() {
            theme::SECONDARY
        } else {
            Color32::from_black_alpha(200)
        };
        let m = close_rect.center();
        p.circle_filled(m, 13.0, bg);
        let line = Stroke::new(2.0, Color32::WHITE);
        p.line_segment([m + Vec2::new(-4.0, -4.0), m + Vec2::new(4.0, 4.0)], line);
        p.line_segment([m + Vec2::new(-4.0, 4.0), m + Vec2::new(4.0, -4.0)], line);
    }

    let removed = close.clicked() || resp.secondary_clicked();
    (resp.clicked(), removed, hovered)
}

#[allow(clippy::too_many_arguments)]
fn draw_poster_card(
    ui: &mut Ui,
    canvas: &Canvas,
    card: &HomeCard,
    card_w: f32,
    poster_h: f32,
    card_h: f32,
    kb_focused: bool,
    images: &mut ImageCache,
    scroll_here: bool,
) -> (bool, bool) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(card_w, card_h), Sense::click());
    if scroll_here {
        resp.scroll_to_me(Some(egui::Align::Center));
    }
    if !ui.is_rect_visible(rect) {
        return (false, false);
    }
    let hovered = resp.hovered();
    let lift = ui.ctx().animate_bool(resp.id, hovered || kb_focused);
    let p = ui.painter();

    // 2:3 Poster frame, growing slightly with a soft shadow on hover.
    let poster_rect = Rect::from_min_size(rect.min, Vec2::new(card_w, poster_h)).expand(3.0 * lift);
    if lift > 0.0 {
        let shadow = egui::epaint::Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: Color32::from_black_alpha((150.0 * lift) as u8),
        };
        p.add(shadow.as_shape(poster_rect, canvas.radius(theme::RADIUS_CARD)));
    }
    canvas.draw_panel(
        p,
        poster_rect,
        theme::RADIUS_CARD,
        theme::SURFACE_CONTAINER,
        None,
    );

    let tex = card
        .poster_url
        .as_deref()
        .and_then(|u| images.get_or_request(ui.ctx(), u));
    let inner = poster_rect.shrink(1.0);
    if let Some(tex) = tex {
        canvas.draw_image_cover(p, &tex, inner, theme::RADIUS_CARD - 1.0);
    } else {
        canvas.draw_panel(
            p,
            inner,
            theme::RADIUS_CARD - 1.0,
            theme::SURFACE_CONTAINER,
            None,
        );
        canvas.draw_text_ellipsis(
            p,
            inner.center(),
            Align2::CENTER_CENTER,
            &card.title,
            theme::font_medium(13.0),
            theme::OUTLINE,
            card_w - 20.0,
        );
    }

    // Hover highlights border in #8ED5FF; keyboard nav draws cyan focus ring
    let border = if kb_focused {
        Some((2.0, theme::PRIMARY_BRIGHT))
    } else if hovered {
        Some((1.5, theme::PRIMARY))
    } else {
        Some((1.0, theme::OUTLINE_VARIANT))
    };
    canvas.draw_panel(
        p,
        poster_rect,
        theme::RADIUS_CARD,
        Color32::TRANSPARENT,
        border,
    );

    // Top-right quality badge (4K / HDR / 1080p)
    if let Some(badge_text) = infer_quality_badge(card) {
        let badge_font = theme::font_mono(10.5);
        let bw = p
            .layout_no_wrap(badge_text.to_owned(), badge_font.clone(), theme::ON_SURFACE)
            .size()
            .x
            + 10.0;
        let badge_rect = Rect::from_min_size(
            Pos2::new(poster_rect.max.x - bw - 8.0, poster_rect.min.y + 8.0),
            Vec2::new(bw, 18.0),
        );
        canvas.draw_panel(
            p,
            badge_rect,
            theme::RADIUS_BADGE,
            theme::BADGE_BG,
            Some((1.0, theme::TERTIARY_AMBER)),
        );
        p.text(
            badge_rect.center(),
            Align2::CENTER_CENTER,
            badge_text,
            badge_font,
            theme::TERTIARY,
        );
    }

    // 1-line truncated title below poster
    let title_y = poster_rect.max.y + 15.0;
    canvas.draw_text_ellipsis(
        p,
        Pos2::new(rect.min.x + 2.0, title_y),
        Align2::LEFT_CENTER,
        &card.title,
        theme::font_medium(13.5),
        if hovered {
            theme::PRIMARY
        } else {
            theme::ON_SURFACE
        },
        card_w - 4.0,
    );

    // Subtitle: Year · ★ Rating
    let sub_y = poster_rect.max.y + 34.0;
    let mut sub_x = rect.min.x + 2.0;
    let sub_font = theme::font_regular(12.0);
    if !card.year.trim().is_empty() {
        let yr_rect = canvas.draw_text_ellipsis(
            p,
            Pos2::new(sub_x, sub_y),
            Align2::LEFT_CENTER,
            card.year.trim(),
            sub_font.clone(),
            theme::OUTLINE,
            60.0,
        );
        sub_x = yr_rect.max.x + 6.0;
    } else {
        let lbl = card.media_label();
        let lbl_rect = canvas.draw_text_ellipsis(
            p,
            Pos2::new(sub_x, sub_y),
            Align2::LEFT_CENTER,
            &lbl,
            sub_font.clone(),
            theme::OUTLINE,
            64.0,
        );
        sub_x = lbl_rect.max.x + 6.0;
    }
    if let Some(rating) = card.rating.as_deref().filter(|r| !r.trim().is_empty()) {
        p.text(
            Pos2::new(sub_x, sub_y),
            Align2::LEFT_CENTER,
            "·",
            sub_font.clone(),
            theme::OUTLINE,
        );
        sub_x += 9.0;
        icons::draw_star(p, Pos2::new(sub_x + 4.0, sub_y), 4.5, theme::TERTIARY);
        sub_x += 12.0;
        p.text(
            Pos2::new(sub_x, sub_y),
            Align2::LEFT_CENTER,
            rating.trim(),
            theme::font_mono(11.5),
            theme::TERTIARY,
        );
    }

    (resp.clicked(), hovered)
}

fn draw_footer(ui: &Ui, canvas: &Canvas, state: &AppState) {
    let bar = Rect::from_min_size(
        Pos2::new(canvas.bounds.min.x, canvas.bounds.max.y - FOOTER_H),
        Vec2::new(canvas.width(), FOOTER_H),
    );
    let p = ui.painter();
    p.rect_filled(bar, egui::CornerRadius::ZERO, theme::SURFACE_CONTAINER_LOW);
    p.line_segment(
        [bar.left_top(), bar.right_top()],
        Stroke::new(1.0, theme::OUTLINE_VARIANT),
    );
    let cy = bar.center().y;

    if let Some(card) = state.home.focused_card() {
        let mut summary = card.title.clone();
        if !card.year.trim().is_empty() {
            summary.push_str("  ·  ");
            summary.push_str(card.year.trim());
        }
        summary.push_str("  ·  ");
        summary.push_str(&card.media_label());
        canvas.draw_text_ellipsis(
            p,
            Pos2::new(bar.min.x + PAGE_MARGIN, cy),
            Align2::LEFT_CENTER,
            &summary,
            theme::font_regular(11.5),
            theme::ON_SURFACE_VARIANT,
            (canvas.width() * 0.45).max(160.0),
        );
    }

    canvas.draw_text_ellipsis(
        p,
        Pos2::new(bar.max.x - PAGE_MARGIN, cy),
        Align2::RIGHT_CENTER,
        "/ Search   ·   M Menu   ·   Ctrl+T Live TV   ·   F5 Reload   ·   F11 Fullscreen",
        theme::font_mono(11.0),
        theme::OUTLINE,
        (canvas.width() * 0.50).max(200.0),
    );
}

fn infer_quality_badge(card: &HomeCard) -> Option<&'static str> {
    let lower = card.title.to_ascii_lowercase();
    if lower.contains("hdr") || lower.contains("dolby vision") {
        Some("HDR")
    } else if card.provider == ProviderKind::FourKHdHub
        || lower.contains("4k")
        || lower.contains("2160")
        || lower.contains("uhd")
    {
        Some("4K")
    } else {
        None
    }
}

fn remaining_label(card: &HomeCard) -> Option<String> {
    let pct = card.progress?.clamp(0.0, 100.0);
    if let Some(dur) = card.duration.as_deref() {
        if let Some(total_mins) = parse_duration_minutes(dur) {
            let rem = ((total_mins as f32) * (1.0 - pct / 100.0)).round() as u32;
            if rem > 0 {
                return Some(format!("{rem}m left"));
            }
        }
    }
    Some(format!("{pct:.0}%"))
}

fn parse_duration_minutes(s: &str) -> Option<u32> {
    let lower = s.to_ascii_lowercase();
    let mut mins: u32 = 0;
    let mut num = String::new();
    for ch in lower.chars() {
        if ch.is_ascii_digit() {
            num.push(ch);
        } else if ch == 'h' {
            if let Ok(v) = num.parse::<u32>() {
                mins += v * 60;
            }
            num.clear();
        } else if ch == 'm' {
            if let Ok(v) = num.parse::<u32>() {
                mins += v;
            }
            num.clear();
        } else if !ch.is_whitespace() {
            num.clear();
        }
    }
    if mins == 0 && !num.is_empty() {
        if let Ok(v) = num.parse::<u32>() {
            mins = v;
        }
    }
    (mins > 0).then_some(mins)
}
