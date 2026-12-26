//! Quick Menu overlay matching `overview-new.png` (top-right panel),
//! with physical desktop keyboard input and NO on-screen keyboard.

use egui::{Align2, Color32, Pos2, Sense, Ui};

use crate::state::menu::MenuItem;
use crate::state::{AppState, UiIntent};
use crate::ui::canvas::Canvas;
use crate::ui::icons;
use crate::ui::theme;

const TRENDING_HINTS: &[&str] = &["Sci-Fi", "Action", "Thriller", "Anime", "New Releases"];

pub fn render(ui: &mut Ui, canvas: &Canvas, state: &mut AppState) -> UiIntent {
    let mut intent = UiIntent::None;
    let painter = &ui.painter().clone();

    // Dimmed backdrop over Home
    let backdrop = Color32::from_rgba_premultiplied(0, 0, 0, 215);
    painter.rect_filled(canvas.bounds, egui::CornerRadius::ZERO, backdrop);

    // Click outside panels to dismiss Quick Menu
    let bg_resp = ui.interact(canvas.bounds, ui.id().with("qm_backdrop"), Sense::click());
    if bg_resp.clicked() {
        intent = UiIntent::CloseQuickMenu;
    }

    // --- Left Floating Navigation Panel ---
    let left_rect = canvas.rect(112.0, 146.0, 560.0, 1084.0);
    canvas.draw_panel(
        painter,
        left_rect,
        24.0,
        theme::PANEL,
        Some((2.0, theme::LINE)),
    );

    // Swallow clicks on blank panel space so they do not reach the backdrop.
    ui.interact(left_rect, ui.id().with("qm_left_block"), Sense::click());

    // Red vertical accent bar + MOVIEBOX title
    let red_bar = canvas.rect(158.0, 206.0, 10.0, 52.0);
    canvas.draw_panel(painter, red_bar, 5.0, theme::MENU_RED, None);
    painter.text(
        canvas.pos(190.0, 232.0),
        Align2::LEFT_CENTER,
        "MOVIEBOX",
        theme::font_bold(canvas.s(36.0)),
        theme::TEXT_WHITE,
    );

    // 8 menu items with vector icons
    let mut iy = 310.0;
    for (idx, item) in MenuItem::ALL.iter().enumerate() {
        let row_rect = canvas.rect(144.0, iy, 496.0, 92.0);
        let resp = ui.interact(row_rect, ui.id().with(("qm_item", idx)), Sense::click());
        let selected = idx == state.menu.selected_side || resp.hovered();
        if selected {
            canvas.draw_panel(painter, row_rect, 16.0, theme::TAB_ACTIVE, None);
        }

        let icon_center = Pos2::new(row_rect.min.x + canvas.s(46.0), row_rect.center().y);
        let icon_col = if selected {
            theme::TEXT_WHITE
        } else {
            theme::TEXT_MUTED
        };
        let isz = canvas.s(32.0);
        match item {
            MenuItem::Search => icons::draw_search(painter, icon_center, isz, icon_col),
            MenuItem::Browse => icons::draw_browse(painter, icon_center, isz, icon_col),
            MenuItem::Favorite => icons::draw_heart(painter, icon_center, isz, icon_col, false),
            MenuItem::Download => icons::draw_download(painter, icon_center, isz, icon_col),
            MenuItem::History => icons::draw_clock(painter, icon_center, isz, icon_col),
            MenuItem::LiveTv => icons::draw_tv(painter, icon_center, isz, icon_col),
            MenuItem::Addons => icons::draw_addons(painter, icon_center, isz, icon_col),
            MenuItem::Settings => icons::draw_settings(painter, icon_center, isz, icon_col),
        }

        painter.text(
            Pos2::new(row_rect.min.x + canvas.s(94.0), row_rect.center().y),
            Align2::LEFT_CENTER,
            item.label(),
            if selected {
                theme::font_bold(canvas.s(29.0))
            } else {
                theme::font_medium(canvas.s(28.0))
            },
            icon_col,
        );

        if resp.clicked() {
            state.menu.selected_side = idx;
            intent = UiIntent::SelectMenuItem(*item);
        }
        iy += 104.0;
    }

    // --- Right Center Search & Provider Area (NO on-screen keyboard) ---
    let center_x = 840.0;
    let center_w = 1480.0;

    // Provider selector pills container
    let providers = state.enabled_providers();
    let pill_bar = canvas.rect(center_x + 120.0, 210.0, center_w - 240.0, 84.0);
    canvas.draw_panel(
        painter,
        pill_bar,
        42.0,
        theme::PANEL,
        Some((2.0, theme::LINE)),
    );

    ui.interact(pill_bar, ui.id().with("qm_pill_block"), Sense::click());

    let count = providers.len().max(1) as f32;
    let seg_w = (pill_bar.width() - canvas.s(24.0)) / count;
    for (i, prov) in providers.iter().enumerate() {
        let seg = egui::Rect::from_min_size(
            Pos2::new(
                pill_bar.min.x + canvas.s(12.0) + seg_w * (i as f32),
                pill_bar.min.y + canvas.s(10.0),
            ),
            egui::Vec2::new(seg_w, pill_bar.height() - canvas.s(20.0)),
        );
        let resp = ui.interact(seg, ui.id().with(("qm_prov", i)), Sense::click());
        let active = *prov == state.active_provider;
        if active {
            canvas.draw_panel(painter, seg, 32.0, theme::MENU_RED, None);
        } else if resp.hovered() {
            canvas.draw_panel(painter, seg, 32.0, theme::TAB_ACTIVE, None);
        }
        painter.text(
            seg.center(),
            Align2::CENTER_CENTER,
            prov.label(),
            theme::font_bold(canvas.s(26.0)),
            if active {
                theme::TEXT_WHITE
            } else {
                theme::TEXT_MUTED
            },
        );
        if resp.clicked() {
            intent = UiIntent::SwitchProvider(*prov);
        }
    }

    // Large Search Input Pill (physical keyboard, full IME / non-English / paste support)
    let search_rect = canvas.rect(center_x, 356.0, center_w, 104.0);
    canvas.draw_panel(
        painter,
        search_rect,
        52.0,
        theme::PILL_BG,
        Some((2.5, theme::LINE)),
    );
    ui.interact(search_rect, ui.id().with("qm_search_block"), Sense::click());
    icons::draw_search(
        painter,
        Pos2::new(search_rect.min.x + canvas.s(54.0), search_rect.center().y),
        canvas.s(34.0),
        theme::TEXT_MUTED,
    );

    let input_rect = egui::Rect::from_min_max(
        Pos2::new(
            search_rect.min.x + canvas.s(100.0),
            search_rect.min.y + canvas.s(18.0),
        ),
        Pos2::new(
            search_rect.max.x - canvas.s(190.0),
            search_rect.max.y - canvas.s(18.0),
        ),
    );
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(input_rect), |ui| {
        let edit = egui::TextEdit::singleline(&mut state.menu.query)
            .hint_text("Search movies, shows, genres...")
            .font(theme::font_regular(canvas.s(34.0)))
            .frame(false)
            .desired_width(input_rect.width());
        let resp = ui.add(edit);
        if state.menu.request_focus_input {
            resp.request_focus();
            state.menu.request_focus_input = false;
        }
        if resp.changed() {
            intent = UiIntent::SearchQueryChanged(state.menu.query.clone());
        }
        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            let q = state.menu.query.trim().to_string();
            if !q.is_empty() {
                intent = UiIntent::SubmitSearch(q);
            } else if let Some(&item) = MenuItem::ALL.get(state.menu.selected_side) {
                intent = UiIntent::SelectMenuItem(item);
            }
        }
    });

    // Submit Search button inside right end of search pill
    let go_rect = egui::Rect::from_min_max(
        Pos2::new(
            search_rect.max.x - canvas.s(170.0),
            search_rect.min.y + canvas.s(14.0),
        ),
        Pos2::new(
            search_rect.max.x - canvas.s(16.0),
            search_rect.max.y - canvas.s(14.0),
        ),
    );
    let go_resp = ui.interact(go_rect, ui.id().with("qm_search_go"), Sense::click());
    canvas.draw_panel(
        painter,
        go_rect,
        38.0,
        if go_resp.hovered() {
            theme::LIVE_RED
        } else {
            theme::MENU_RED
        },
        None,
    );
    painter.text(
        go_rect.center(),
        Align2::CENTER_CENTER,
        "Search",
        theme::font_bold(canvas.s(26.0)),
        theme::TEXT_WHITE,
    );
    if go_resp.clicked() && !state.menu.query.trim().is_empty() {
        intent = UiIntent::SubmitSearch(state.menu.query.trim().to_string());
    }

    // Live Autocomplete Suggestions or Trending Quick Chips
    let sugg_rect = canvas.rect(center_x, 494.0, center_w, 560.0);
    ui.interact(sugg_rect, ui.id().with("qm_sugg_block"), Sense::click());
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(sugg_rect), |ui| {
        if !state.menu.suggestions.is_empty() {
            ui.label(
                egui::RichText::new("Suggestions")
                    .font(theme::font_medium(canvas.s(24.0)))
                    .color(theme::TEXT_MUTED),
            );
            ui.add_space(canvas.s(12.0));
            ui.horizontal_wrapped(|ui| {
                for s in state.menu.suggestions.iter().take(12) {
                    let btn = egui::Button::new(
                        egui::RichText::new(s)
                            .font(theme::font_medium(canvas.s(24.0)))
                            .color(theme::TEXT_WHITE),
                    )
                    .fill(theme::CHIP)
                    .stroke(egui::Stroke::new(1.5_f32, theme::LINE))
                    .corner_radius(canvas.radius(20.0));
                    if ui.add(btn).clicked() {
                        intent = UiIntent::SubmitSearch(s.clone());
                    }
                }
            });
        } else {
            ui.label(
                egui::RichText::new(
                    "Trending genres — type directly on your keyboard or pick one:",
                )
                .font(theme::font_regular(canvas.s(24.0)))
                .color(theme::TEXT_MUTED),
            );
            ui.add_space(canvas.s(16.0));
            ui.horizontal_wrapped(|ui| {
                for &tag in TRENDING_HINTS {
                    let btn = egui::Button::new(
                        egui::RichText::new(tag)
                            .font(theme::font_medium(canvas.s(24.0)))
                            .color(theme::TEXT_WHITE),
                    )
                    .fill(theme::CHIP)
                    .stroke(egui::Stroke::new(1.5_f32, theme::LINE))
                    .corner_radius(canvas.radius(20.0));
                    if ui.add(btn).clicked() {
                        intent = UiIntent::BrowsePreset(tag.to_string());
                    }
                }
            });
        }
    });

    intent
}
