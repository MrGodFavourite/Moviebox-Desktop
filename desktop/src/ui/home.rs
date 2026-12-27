//! Home screen renderer matching overview-new.png & MovieBox-Tv Screens.kt
//! on the 2576x1449 letterboxed canvas, with desktop key hints and full mouse support.

use egui::{Align2, Context, CursorIcon, Painter, Pos2, Rect, Ui, Vec2};

use crate::media::images::ImageCache;
use crate::state::home::{
    HomeRow, TOP_FAVORITES, TOP_LIVE_TV, TOP_PROVIDER, TOP_SEARCH, TOP_SETTINGS,
};
use crate::state::settings::ActiveModal;
use crate::state::{AppState, UiIntent};
use crate::ui::canvas::{Canvas, DESIGN_W};
use crate::ui::icons;
use crate::ui::theme;

const CARD_W: f32 = 344.0;
const CARD_H: f32 = 492.0;
const CARD_GAP: f32 = 50.0;
const ROW_LEFT_X: f32 = 130.0;

pub fn render(
    ui: &mut Ui,
    canvas: &Canvas,
    state: &mut AppState,
    images: &mut ImageCache,
) -> UiIntent {
    let ctx = &ui.ctx().clone();
    let painter = &ui.painter().clone();
    // Home reads the raw pointer, so it must ignore it while an overlay is open.
    let blocked = state.menu.open || state.modals.active != ActiveModal::None;
    let pointer_pos = ctx.input(|i| i.pointer.hover_pos()).filter(|_| !blocked);
    let clicked_pos = ctx.input(|i| {
        if i.pointer.primary_clicked() && !blocked {
            i.pointer.interact_pos()
        } else {
            None
        }
    });

    let mut hovered_interactive = false;
    let mut intent = UiIntent::None;
    let kb_nav = state.keyboard_nav;

    // --- Top bar: MOVIEBOX logo + cyan dot ---
    painter.text(
        canvas.pos(130.0, 170.0),
        Align2::LEFT_CENTER,
        "MOVIEBOX",
        theme::font_bold(canvas.s(46.0)),
        theme::TEXT_WHITE,
    );
    painter.circle_filled(canvas.pos(397.0, 153.0), canvas.s(7.0), theme::FOCUS_CYAN);

    // --- Top bar: Centered search pill ---
    let search_rect = canvas.rect(791.0, 134.0, 625.0, 73.0);
    let search_hovered = pointer_pos.is_some_and(|p| search_rect.contains(p));
    let search_kb = kb_nav && state.home.focused_row.is_none() && state.home.top_focus == TOP_SEARCH;
    if search_hovered {
        hovered_interactive = true;
    }
    canvas.draw_panel(
        painter,
        search_rect,
        37.0,
        if search_hovered { theme::CHIP } else { theme::PILL_BG },
        Some((
            if search_kb { 3.0 } else if search_hovered { 1.5 } else { 1.0 },
            if search_kb {
                theme::FOCUS_CYAN
            } else if search_hovered {
                theme::LINE_HOVER
            } else {
                theme::LINE
            },
        )),
    );
    icons::draw_search(
        painter,
        canvas.pos(836.0, 170.5),
        canvas.s(30.0),
        theme::TEXT_MUTED,
    );
    let search_placeholder = if state.home.query.trim().is_empty() {
        "Search movies, series & anime..."
    } else {
        state.home.query.as_str()
    };
    canvas.draw_text_ellipsis(
        painter,
        canvas.pos(869.0, 170.5),
        Align2::LEFT_CENTER,
        search_placeholder,
        theme::font_regular(canvas.s(29.0)),
        if state.home.query.trim().is_empty() {
            theme::TEXT_MUTED
        } else {
            theme::TEXT_WHITE
        },
        525.0,
    );
    if clicked_pos.is_some_and(|p| search_rect.contains(p)) {
        state.home.focused_row = None;
        state.home.top_focus = TOP_SEARCH;
        intent = UiIntent::OpenQuickMenu;
    }

    // --- Top bar: Provider / Live TV / Favorites / Settings tabs ---
    let tabs_container = canvas.rect(1735.0, 134.0, 711.0, 73.0);
    canvas.draw_panel(
        painter,
        tabs_container,
        37.0,
        theme::PILL_BG,
        Some((2.0, theme::LINE)),
    );

    let tab_specs: [(usize, String, f32, f32); 4] = [
        (
            TOP_PROVIDER,
            state.active_provider.label().to_string(),
            1741.0,
            184.0,
        ),
        (TOP_LIVE_TV, "Live TV".to_string(), 1931.0, 166.0),
        (TOP_FAVORITES, "Favorites".to_string(), 2103.0, 166.0),
        (TOP_SETTINGS, "Settings".to_string(), 2275.0, 165.0),
    ];

    for (top_idx, label, x, w) in tab_specs {
        let rect = canvas.rect(x, 140.0, w, 61.0);
        let hovered = pointer_pos.is_some_and(|p| rect.contains(p));
        let kb_focused =
            kb_nav && state.home.focused_row.is_none() && state.home.top_focus == top_idx;
        let is_provider = top_idx == TOP_PROVIDER;
        if hovered {
            hovered_interactive = true;
        }
        let fill = if is_provider || hovered || kb_focused {
            theme::TAB_ACTIVE
        } else {
            egui::Color32::TRANSPARENT
        };
        let stroke = if kb_focused {
            Some((2.5, theme::FOCUS_CYAN))
        } else if hovered {
            Some((1.0, theme::LINE_HOVER))
        } else {
            None
        };
        canvas.draw_panel(painter, rect, 32.0, fill, stroke);
        canvas.draw_text_ellipsis(
            painter,
            rect.center(),
            Align2::CENTER_CENTER,
            &label,
            theme::font_medium(canvas.s(28.0)),
            if is_provider || hovered || kb_focused {
                theme::TEXT_WHITE
            } else {
                theme::TEXT_MUTED
            },
            w - 20.0,
        );
        if clicked_pos.is_some_and(|p| rect.contains(p)) {
            state.home.focused_row = None;
            state.home.top_focus = top_idx;
            intent = match top_idx {
                TOP_PROVIDER => UiIntent::SwitchProvider(state.next_provider()),
                TOP_LIVE_TV => UiIntent::OpenLiveTv,
                TOP_FAVORITES => UiIntent::OpenFavorites,
                TOP_SETTINGS => UiIntent::OpenModal(ActiveModal::Settings),
                _ => UiIntent::None,
            };
        }
    }

    // --- Mouse wheel scrolling (vertical switches rows; horizontal / Shift+wheel scrolls cards) ---
    if !blocked {
        let (scroll_delta, shift_held) = ctx.input(|i| (i.raw_scroll_delta, i.modifiers.shift));
        if scroll_delta.x.abs() > 0.5 {
            if state.home.focused_row.is_none() && !state.home.visible_rows().is_empty() {
                state.home.move_down();
            }
            if scroll_delta.x < 0.0 {
                state.home.move_right();
            } else {
                state.home.move_left();
            }
        } else if scroll_delta.y.abs() > 0.5 {
            if shift_held {
                if state.home.focused_row.is_none() && !state.home.visible_rows().is_empty() {
                    state.home.move_down();
                }
                if scroll_delta.y < 0.0 {
                    state.home.move_right();
                } else {
                    state.home.move_left();
                }
            } else if scroll_delta.y < 0.0 {
                state.home.move_down();
            } else {
                state.home.move_up();
            }
        }
    }

    // --- Poster rows ---
    let rows = state.home.visible_rows();
    if rows.is_empty() {
        let msg = state
            .home
            .error
            .as_deref()
            .unwrap_or(if state.home.loading {
                "Loading…"
            } else {
                "Press M or / to search for a movie or series."
            });
        canvas.draw_text_ellipsis(
            painter,
            canvas.pos(130.0, 320.0),
            Align2::LEFT_CENTER,
            msg,
            theme::font_regular(canvas.s(34.0)),
            theme::TEXT_MUTED,
            2300.0,
        );
    } else {
        let active_row = state.home.focused_row.unwrap_or(0).min(rows.len() - 1);
        // Always place the focused row in slot 0 (y=279, fully visible) and peek the
        // next row below in slot 1 (y=925), so scrolling or pressing Down brings lower
        // poster rows fully above the bottom bar instead of leaving them clipped.
        let first_visible = active_row;
        let slot_ys = [279.0_f32, 925.0_f32];

        for (slot_idx, &row_y) in slot_ys.iter().enumerate() {
            let row_idx = first_visible + slot_idx;
            let Some(row) = rows.get(row_idx) else {
                break;
            };
            let is_row_focused = kb_nav && state.home.focused_row == Some(row_idx);
            let row_intent = draw_poster_row(
                ctx,
                painter,
                canvas,
                row,
                row_idx,
                row_y,
                is_row_focused,
                pointer_pos,
                clicked_pos,
                state,
                images,
                &mut hovered_interactive,
            );
            if !matches!(row_intent, UiIntent::None) {
                intent = row_intent;
            }
        }
    }

    // --- Bottom info & desktop key-hints bar ---
    draw_bottom_bar(painter, canvas, state);

    if hovered_interactive {
        ctx.set_cursor_icon(CursorIcon::PointingHand);
    }

    intent
}

#[allow(clippy::too_many_arguments)]
fn draw_poster_row(
    ctx: &Context,
    painter: &Painter,
    canvas: &Canvas,
    row: &HomeRow,
    row_idx: usize,
    y: f32,
    row_focused: bool,
    pointer_pos: Option<Pos2>,
    clicked_pos: Option<Pos2>,
    state: &mut AppState,
    images: &mut ImageCache,
    hovered_interactive: &mut bool,
) -> UiIntent {
    let mut intent = UiIntent::None;

    canvas.draw_text_ellipsis(
        painter,
        canvas.pos(ROW_LEFT_X, y + 20.0),
        Align2::LEFT_CENTER,
        &row.title,
        theme::font_bold(canvas.s(40.0)),
        theme::TEXT_WHITE,
        2300.0,
    );

    if row.cards.is_empty() {
        return intent;
    }

    let selected = state.home.col_for(row.kind, row.cards.len());
    let stride = CARD_W + CARD_GAP;
    let first_card_idx = selected.saturating_sub(1);
    let scroll_x = (first_card_idx as f32) * stride;

    // Clip posters strictly to the horizontal row viewport (never overlapping bottom bar at y=1385).
    let clip_h = (1385.0 - (y + 52.0)).clamp(0.0, 560.0);
    let clip_rect = canvas.rect(0.0, y + 52.0, DESIGN_W, clip_h);
    let row_painter = painter.with_clip_rect(clip_rect);

    // Draw unfocused cards first, then the focused card on top so its 1.08x scale overlaps cleanly.
    let mut deferred_focused: Option<(usize, f32)> = None;

    for (i, card) in row.cards.iter().enumerate() {
        let card_x = ROW_LEFT_X + (i as f32) * stride - scroll_x;
        if card_x + CARD_W < -60.0 || card_x > DESIGN_W + 60.0 {
            continue;
        }
        let is_focused = row_focused && i == selected;
        if is_focused {
            deferred_focused = Some((i, card_x));
            continue;
        }
        let card_rect = canvas.rect(card_x, y + 84.0, CARD_W, CARD_H);
        let hovered = pointer_pos.is_some_and(|p| card_rect.contains(p) && clip_rect.contains(p));
        if hovered {
            *hovered_interactive = true;
        }
        draw_poster_card(
            ctx,
            &row_painter,
            canvas,
            card,
            card_rect,
            false,
            hovered,
            images,
        );
        if clicked_pos.is_some_and(|p| card_rect.contains(p) && clip_rect.contains(p)) {
            state.home.select_card(row_idx, row.kind, i);
            intent = UiIntent::OpenCard(card.clone());
        }
    }

    if let Some((i, card_x)) = deferred_focused {
        if let Some(card) = row.cards.get(i) {
            let scaled_w = CARD_W * 1.08;
            let scaled_h = CARD_H * 1.08;
            let dx = (scaled_w - CARD_W) * 0.5;
            let dy = (scaled_h - CARD_H) * 0.5;
            let card_rect = canvas.rect(card_x - dx, y + 84.0 - dy, scaled_w, scaled_h);
            let hovered =
                pointer_pos.is_some_and(|p| card_rect.contains(p) && clip_rect.contains(p));
            if hovered {
                *hovered_interactive = true;
            }
            draw_poster_card(
                ctx,
                &row_painter,
                canvas,
                card,
                card_rect,
                true,
                hovered,
                images,
            );
            if clicked_pos.is_some_and(|p| card_rect.contains(p) && clip_rect.contains(p)) {
                intent = UiIntent::OpenCard(card.clone());
            }
        }
    }

    intent
}

#[allow(clippy::too_many_arguments)]
fn draw_poster_card(
    ctx: &Context,
    painter: &Painter,
    canvas: &Canvas,
    card: &crate::state::home::HomeCard,
    rect: Rect,
    focused: bool,
    hovered: bool,
    images: &mut ImageCache,
) {
    let border_w = if focused {
        4.0
    } else if hovered {
        2.5
    } else {
        1.5
    };
    let border_color = if focused {
        theme::FOCUS_CYAN
    } else if hovered {
        theme::TEXT_WHITE
    } else {
        theme::LINE
    };

    // Card frame background
    canvas.draw_panel(painter, rect, 22.0, theme::PANEL_DARK, None);

    // Inner poster rect
    let inset = canvas.s(border_w);
    let inner = rect.shrink(inset);

    let texture = card
        .poster_url
        .as_deref()
        .and_then(|url| images.get_or_request(ctx, url));

    if let Some(tex) = texture {
        canvas.draw_image_cover(painter, &tex, inner, 18.0);
    } else {
        canvas.draw_panel(painter, inner, 18.0, theme::PANEL, None);
        canvas.draw_text_ellipsis(
            painter,
            inner.center(),
            Align2::CENTER_CENTER,
            &card.title,
            theme::font_medium(canvas.s(28.0)),
            theme::TEXT_MUTED,
            CARD_W - 44.0,
        );
    }

    // Outer focus/line border drawn on top of poster
    canvas.draw_panel(
        painter,
        rect,
        22.0,
        egui::Color32::TRANSPARENT,
        Some((border_w, border_color)),
    );

    // Rating badge (top-right on focused or hovered poster)
    if focused || hovered {
        if let Some(rating) = card.rating.as_deref() {
            let badge_w = canvas.s(118.0);
            let badge_h = canvas.s(44.0);
            let pad = canvas.s(18.0);
            let badge_rect = Rect::from_min_size(
                Pos2::new(inner.max.x - badge_w - pad, inner.min.y + pad),
                Vec2::new(badge_w, badge_h),
            );
            canvas.draw_panel(
                painter,
                badge_rect,
                10.0,
                theme::BADGE_BG,
                Some((2.0, theme::LINE)),
            );
            icons::draw_star(
                painter,
                Pos2::new(badge_rect.min.x + canvas.s(24.0), badge_rect.center().y),
                canvas.s(11.0),
                theme::TEXT_WHITE,
            );
            painter.text(
                Pos2::new(badge_rect.min.x + canvas.s(42.0), badge_rect.center().y),
                Align2::LEFT_CENTER,
                rating,
                theme::font_bold(canvas.s(26.0)),
                theme::TEXT_WHITE,
            );
        }
    }

    // Continue Watching progress bar
    if let Some(pct) = card.progress {
        let clamped = (pct / 100.0).clamp(0.0, 1.0);
        let pad_x = canvas.s(22.0);
        let pad_b = canvas.s(22.0);
        let bar_h = canvas.s(8.0);
        let track = Rect::from_min_size(
            Pos2::new(inner.min.x + pad_x, inner.max.y - pad_b - bar_h),
            Vec2::new((inner.width() - pad_x * 2.0).max(4.0), bar_h),
        );
        canvas.draw_panel(painter, track, 4.0, theme::PROGRESS_TRACK, None);
        if clamped > 0.0 {
            let fill = Rect::from_min_size(
                track.min,
                Vec2::new((track.width() * clamped).max(bar_h), bar_h),
            );
            canvas.draw_panel(painter, fill, 4.0, theme::PROGRESS_FILL, None);
        }
    }
}

fn draw_bottom_bar(painter: &Painter, canvas: &Canvas, state: &AppState) {
    let bar = canvas.rect(0.0, 1389.0, DESIGN_W, 60.0);
    painter.rect_filled(bar, egui::CornerRadius::ZERO, theme::PANEL_DARK);
    painter.line_segment(
        [bar.left_top(), bar.right_top()],
        egui::Stroke::new(canvas.s(1.0).max(1.0), theme::LINE),
    );

    let center_y = bar.center().y;

    if let Some(card) = state.home.focused_card() {
        let title_rect = canvas.draw_text_ellipsis(
            painter,
            Pos2::new(canvas.pos(68.0, 0.0).x, center_y),
            Align2::LEFT_CENTER,
            &card.title,
            theme::font_medium(canvas.s(22.0)),
            theme::TEXT_WHITE,
            820.0,
        );

        let mut parts: Vec<String> = Vec::with_capacity(4);
        if !card.year.trim().is_empty() {
            parts.push(card.year.clone());
        }
        if let Some(dur) = card.duration.as_deref().filter(|d| !d.trim().is_empty()) {
            parts.push(dur.to_string());
        }
        parts.push(card.media_label());

        let meta_str = parts
            .into_iter()
            .map(|p| format!("  •  {p}"))
            .collect::<String>();

        canvas.draw_text_ellipsis(
            painter,
            Pos2::new(title_rect.max.x + canvas.s(8.0), center_y),
            Align2::LEFT_CENTER,
            &meta_str,
            theme::font_regular(canvas.s(20.0)),
            theme::TEXT_MUTED,
            640.0,
        );
    }

    canvas.draw_text_ellipsis(
        painter,
        Pos2::new(canvas.pos(DESIGN_W - 68.0, 0.0).x, center_y),
        Align2::RIGHT_CENTER,
        "M Menu   •   Ctrl+T Live TV   •   F11 Fullscreen",
        theme::font_regular(canvas.s(19.0)),
        theme::TEXT_DIM,
        760.0,
    );
}

/// Right-aligned row of key-cap hints. Pill widths come from the measured text, so
/// labels never collide with their key caps or overflow the pill.
#[allow(dead_code)]
pub fn draw_key_hints(
    painter: &Painter,
    canvas: &Canvas,
    hints: &[(&str, &str)],
    right_edge: f32,
    center_y: f32,
) {
    let key_font = theme::font_bold(canvas.s(20.0));
    let label_font = theme::font_medium(canvas.s(24.0));
    let measure = |text: &str, font: &egui::FontId| -> f32 {
        painter
            .layout_no_wrap(text.to_owned(), font.clone(), theme::TEXT_WHITE)
            .size()
            .x
            / canvas.scale.max(0.01)
    };

    let pill_h = 58.0;
    let gap = 16.0;
    let mut right_x = right_edge;
    for &(key, label) in hints.iter().rev() {
        let key_w = measure(key, &key_font) + 26.0;
        let label_w = measure(label, &label_font);
        let pill_w = 14.0 + key_w + 14.0 + label_w + 24.0;
        let x = right_x - pill_w;
        let cy_design = (center_y - canvas.origin.y) / canvas.scale;
        let pill = canvas.rect(x, cy_design - pill_h * 0.5, pill_w, pill_h);
        canvas.draw_panel(
            painter,
            pill,
            pill_h * 0.5,
            theme::HINT_BG,
            Some((1.5, theme::LINE)),
        );

        let key_rect = canvas.rect(x + 14.0, cy_design - 20.0, key_w, 40.0);
        canvas.draw_panel(painter, key_rect, 10.0, theme::TAB_ACTIVE, None);
        painter.text(
            key_rect.center(),
            Align2::CENTER_CENTER,
            key,
            key_font.clone(),
            theme::TEXT_WHITE,
        );
        painter.text(
            Pos2::new(key_rect.max.x + canvas.s(14.0), pill.center().y),
            Align2::LEFT_CENTER,
            label,
            label_font.clone(),
            theme::TEXT_MUTED,
        );

        right_x = x - gap;
    }
}
