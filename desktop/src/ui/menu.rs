//! Quick Menu & Command Search overlay adapted to fluid desktop windowing
//! with physical keyboard input, provider switcher, and trending suggestions.

use egui::{Align2, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, Ui, Vec2};

use crate::state::menu::MenuItem;
use crate::state::{AppState, UiIntent};
use crate::ui::canvas::Canvas;
use crate::ui::icons;
use crate::ui::theme;

const TRENDING_HINTS: &[&str] = &["Sci-Fi", "Action", "Thriller", "Anime", "New Releases"];

pub fn render(ui: &mut Ui, canvas: &Canvas, state: &mut AppState) -> UiIntent {
    let mut intent = UiIntent::None;
    let mut hovered_any = false;

    // Dimmed backdrop
    ui.painter().rect_filled(
        canvas.bounds,
        egui::CornerRadius::ZERO,
        Color32::from_rgba_premultiplied(0, 0, 0, 185),
    );

    let bg_resp = ui.interact(canvas.bounds, ui.id().with("qm_backdrop"), Sense::click());
    if bg_resp.clicked() {
        intent = UiIntent::CloseQuickMenu;
    }

    // Centered desktop command-palette container
    let shell_w = (canvas.width() - 64.0).clamp(640.0, 920.0);
    let shell_h = (canvas.height() - 80.0).clamp(420.0, 560.0);
    let shell_rect = Rect::from_center_size(canvas.bounds.center(), Vec2::new(shell_w, shell_h));

    canvas.draw_panel(
        ui.painter(),
        shell_rect,
        theme::RADIUS_CARD,
        theme::SURFACE_CONTAINER,
        Some((1.0, theme::OUTLINE_VARIANT)),
    );
    ui.interact(shell_rect, ui.id().with("qm_shell_block"), Sense::click());

    // --- Left Navigation Sidebar (220px) ---
    let side_w = 220.0;
    let side_rect = Rect::from_min_size(shell_rect.min, Vec2::new(side_w, shell_h));
    {
        let p = ui.painter();
        p.rect_filled(
            side_rect.shrink(1.0),
            theme::corner_radius(theme::RADIUS_CARD - 1.0),
            theme::SURFACE_CONTAINER_LOW,
        );
        p.line_segment(
            [side_rect.right_top(), side_rect.right_bottom()],
            Stroke::new(1.0, theme::OUTLINE_VARIANT),
        );
        p.text(
            Pos2::new(side_rect.min.x + 20.0, side_rect.min.y + 28.0),
            Align2::LEFT_CENTER,
            "MOVIEBOX",
            theme::font_bold(15.0),
            theme::ON_SURFACE,
        );
        p.circle_filled(
            Pos2::new(side_rect.min.x + 104.0, side_rect.min.y + 24.0),
            3.0,
            theme::PRIMARY_BRIGHT,
        );
    }

    let mut iy = side_rect.min.y + 58.0;
    for (idx, item) in MenuItem::ALL.iter().enumerate() {
        let row_rect = Rect::from_min_size(
            Pos2::new(side_rect.min.x + 12.0, iy),
            Vec2::new(side_w - 24.0, 38.0),
        );
        let resp = ui.interact(row_rect, ui.id().with(("qm_item", idx)), Sense::click());
        if resp.hovered() {
            hovered_any = true;
        }
        let selected = idx == state.menu.selected_side || resp.hovered();
        let p = ui.painter();
        if selected {
            canvas.draw_panel(
                p,
                row_rect,
                theme::RADIUS_CONTROL,
                theme::SURFACE_CONTAINER_HIGH,
                if resp.hovered() {
                    Some((1.0, theme::OUTLINE))
                } else {
                    None
                },
            );
        }

        let icon_center = Pos2::new(row_rect.min.x + 18.0, row_rect.center().y);
        let icon_col = if idx == state.menu.selected_side {
            theme::PRIMARY
        } else if resp.hovered() {
            theme::ON_SURFACE
        } else {
            theme::ON_SURFACE_VARIANT
        };
        let isz = 15.0;
        match item {
            MenuItem::Search => icons::draw_search(p, icon_center, isz, icon_col),
            MenuItem::Browse => icons::draw_browse(p, icon_center, isz, icon_col),
            MenuItem::Favorite => icons::draw_heart(p, icon_center, isz, icon_col, false),
            MenuItem::Download => icons::draw_download(p, icon_center, isz, icon_col),
            MenuItem::History => icons::draw_clock(p, icon_center, isz, icon_col),
            MenuItem::LiveTv => icons::draw_tv(p, icon_center, isz, icon_col),
            MenuItem::Addons => icons::draw_addons(p, icon_center, isz, icon_col),
            MenuItem::Settings => icons::draw_settings(p, icon_center, isz, icon_col),
        }
        p.text(
            Pos2::new(row_rect.min.x + 38.0, row_rect.center().y),
            Align2::LEFT_CENTER,
            item.label(),
            theme::font_medium(13.5),
            icon_col,
        );

        if resp.clicked() {
            state.menu.selected_side = idx;
            intent = UiIntent::SelectMenuItem(*item);
        }
        iy += 42.0;
    }

    // --- Right Search & Provider Area ---
    let right_x = side_rect.max.x + 24.0;
    let right_w = (shell_rect.max.x - right_x - 24.0).max(260.0);
    let mut cur_y = shell_rect.min.y + 24.0;

    // Provider switcher pills
    let providers = state.enabled_providers();
    let prov_rect = Rect::from_min_size(Pos2::new(right_x, cur_y), Vec2::new(right_w, 34.0));
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(prov_rect), |ui| {
        egui::ScrollArea::horizontal()
            .id_salt("qm_providers_scroll")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for prov in &providers {
                        let active = *prov == state.active_provider;
                        let btn = egui::Button::new(
                            egui::RichText::new(prov.label())
                                .font(theme::font_medium(12.0))
                                .color(if active {
                                    theme::ON_PRIMARY
                                } else {
                                    theme::ON_SURFACE_VARIANT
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
                        .min_size(Vec2::new(0.0, 28.0))
                        .corner_radius(theme::corner_radius(theme::RADIUS_PILL));
                        let resp = ui.add(btn);
                        if resp.hovered() {
                            hovered_any = true;
                        }
                        if resp.clicked() {
                            intent = UiIntent::SwitchProvider(*prov);
                        }
                    }
                });
            });
    });
    cur_y += 48.0;

    // Search Input Row
    let search_rect = Rect::from_min_size(Pos2::new(right_x, cur_y), Vec2::new(right_w, 44.0));
    canvas.draw_panel(
        ui.painter(),
        search_rect,
        theme::RADIUS_CONTROL,
        theme::SURFACE_CONTAINER_LOW,
        Some((1.0, theme::OUTLINE_VARIANT)),
    );
    icons::draw_search(
        ui.painter(),
        Pos2::new(search_rect.min.x + 18.0, search_rect.center().y),
        16.0,
        theme::OUTLINE,
    );

    let go_rect = Rect::from_min_size(
        Pos2::new(search_rect.max.x - 84.0, search_rect.min.y + 6.0),
        Vec2::new(78.0, 32.0),
    );
    let go_resp = ui.interact(go_rect, ui.id().with("qm_search_go"), Sense::click());
    if go_resp.hovered() {
        hovered_any = true;
    }
    canvas.draw_panel(
        ui.painter(),
        go_rect,
        theme::RADIUS_CONTROL,
        if go_resp.hovered() {
            theme::PRIMARY_BRIGHT
        } else {
            theme::PRIMARY
        },
        None,
    );
    ui.painter().text(
        go_rect.center(),
        Align2::CENTER_CENTER,
        "Search",
        theme::font_bold(12.5),
        theme::ON_PRIMARY,
    );
    if go_resp.clicked() && !state.menu.query.trim().is_empty() {
        intent = UiIntent::SubmitSearch(state.menu.query.trim().to_string());
    }

    let input_rect = Rect::from_min_max(
        Pos2::new(search_rect.min.x + 38.0, search_rect.min.y + 8.0),
        Pos2::new(go_rect.min.x - 10.0, search_rect.max.y - 8.0),
    );
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(input_rect), |ui| {
        let edit = egui::TextEdit::singleline(&mut state.menu.query)
            .hint_text("Search movies, shows, genres…")
            .font(theme::font_regular(14.5))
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
    cur_y += 62.0;

    // Suggestions / Trending Chips
    let sugg_rect = Rect::from_min_max(
        Pos2::new(right_x, cur_y),
        Pos2::new(shell_rect.max.x - 24.0, shell_rect.max.y - 24.0),
    );
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(sugg_rect), |ui| {
        if !state.menu.suggestions.is_empty() {
            ui.label(
                egui::RichText::new("Suggestions")
                    .font(theme::font_medium(12.5))
                    .color(theme::OUTLINE),
            );
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                for s in state.menu.suggestions.iter().take(12) {
                    let btn = egui::Button::new(
                        egui::RichText::new(s)
                            .font(theme::font_medium(12.5))
                            .color(theme::ON_SURFACE),
                    )
                    .fill(theme::SURFACE_CONTAINER_LOW)
                    .stroke(Stroke::new(1.0, theme::OUTLINE_VARIANT))
                    .corner_radius(theme::corner_radius(theme::RADIUS_PILL));
                    if ui.add(btn).clicked() {
                        intent = UiIntent::SubmitSearch(s.clone());
                    }
                }
            });
        } else {
            ui.label(
                egui::RichText::new("Trending genres — type to search or pick one:")
                    .font(theme::font_regular(12.5))
                    .color(theme::OUTLINE),
            );
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                for &tag in TRENDING_HINTS {
                    let btn = egui::Button::new(
                        egui::RichText::new(tag)
                            .font(theme::font_medium(12.5))
                            .color(theme::ON_SURFACE),
                    )
                    .fill(theme::SURFACE_CONTAINER_LOW)
                    .stroke(Stroke::new(1.0, theme::OUTLINE_VARIANT))
                    .corner_radius(theme::corner_radius(theme::RADIUS_PILL));
                    if ui.add(btn).clicked() {
                        intent = UiIntent::BrowsePreset(tag.to_string());
                    }
                }
            });
        }
    });

    if hovered_any {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    intent
}
