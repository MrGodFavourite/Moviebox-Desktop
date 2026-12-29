//! Shared shell for Home, Details and Live TV: a left navigation rail and a page header.

use egui::{Align2, Color32, CursorIcon, Pos2, Rect, Sense, Ui, Vec2};

use crate::state::home::{
    RowKind, TOP_FAVORITES, TOP_LIVE_TV, TOP_PROVIDER, TOP_SEARCH, TOP_SETTINGS,
};
use crate::state::settings::ActiveModal;
use crate::state::{AppState, Screen, UiIntent};
use crate::ui::canvas::Canvas;
use crate::ui::icons;
use crate::ui::theme;

pub const TOPBAR_H: f32 = 68.0;
pub const RAIL_W: f32 = 88.0;

pub fn render(ui: &mut Ui, canvas: &Canvas, state: &mut AppState) -> (UiIntent, bool) {
    let mut intent = UiIntent::None;
    let mut hovered_any = false;
    let painter = &ui.painter().clone();
    let kb_nav = state.keyboard_nav;
    let on_home_top = kb_nav && state.screen == Screen::Home && state.home.focused_row.is_none();

    let bar_rect = Rect::from_min_size(canvas.bounds.min, Vec2::new(canvas.width(), TOPBAR_H));
    painter.rect_filled(
        bar_rect,
        egui::CornerRadius::ZERO,
        theme::SURFACE,
    );

    let cy = bar_rect.center().y;
    let mut left_x = bar_rect.min.x + 24.0;
    let rail = Rect::from_min_max(
        Pos2::new(canvas.bounds.min.x - RAIL_W, canvas.bounds.min.y),
        Pos2::new(canvas.bounds.min.x, canvas.bounds.max.y),
    );
    painter.rect_filled(rail, egui::CornerRadius::ZERO, theme::SURFACE_CONTAINER_LOW);
    painter.vline(rail.max.x, rail.y_range(), egui::Stroke::new(1.0_f32, theme::OUTLINE_VARIANT));

    let brand_rect = Rect::from_center_size(Pos2::new(rail.center().x, cy), Vec2::splat(40.0));
    let brand_resp = ui
        .interact(brand_rect, ui.id().with("tb_brand"), Sense::click())
        .on_hover_text("MovieBox");
    if brand_resp.hovered() {
        hovered_any = true;
    }
    canvas.draw_panel(painter, brand_rect, theme::RADIUS_CARD, theme::PRIMARY, None);
    // Logo mark: a play glyph on the accent tile.
    crate::ui::icons::draw_play(painter, brand_rect.center(), 18.0, theme::ON_PRIMARY);
    if brand_resp.clicked() {
        if state.screen == Screen::Details {
            state.previous_screen = Screen::Home;
            intent = UiIntent::Back;
        } else if state.screen == Screen::LiveTv || state.search_active_query.is_some() {
            intent = UiIntent::Back;
        }
    }
    let is_fav_active =
        state.screen == Screen::Home && state.home.focused_row_kind == Some(RowKind::Favorites);
    let is_home_active = state.screen == Screen::Home && !is_fav_active;
    let is_live_active = state.screen == Screen::LiveTv;

    let tabs: [(&str, bool, bool, usize); 3] = [
        ("Home", is_home_active, false, 0),
        (
            "Live TV",
            is_live_active,
            on_home_top && state.home.top_focus == TOP_LIVE_TV,
            1,
        ),
        (
            "Favorites",
            is_fav_active,
            on_home_top && state.home.top_focus == TOP_FAVORITES,
            2,
        ),
    ];

    let tab_font = theme::font_medium(11.5);
    let mut tab_y = bar_rect.max.y + 12.0;
    for (label, active, kb_focus, idx) in tabs {
        let rect = Rect::from_min_size(Pos2::new(rail.min.x + 8.0, tab_y), Vec2::new(RAIL_W - 16.0, 60.0));
        let resp = ui.interact(rect, ui.id().with(("tb_nav", idx)), Sense::click());
        if resp.hovered() {
            hovered_any = true;
        }
        let fill = if active {
            theme::SURFACE_CONTAINER_HIGH
        } else if resp.hovered() {
            theme::SURFACE_CONTAINER
        } else {
            Color32::TRANSPARENT
        };
        let stroke = kb_focus.then_some((2.0, theme::PRIMARY_BRIGHT));
        canvas.draw_panel(painter, rect, theme::RADIUS_CARD, fill, stroke);
        let color = if active {
            theme::PRIMARY
        } else if resp.hovered() {
            theme::ON_SURFACE
        } else {
            theme::ON_SURFACE_VARIANT
        };
        let icon_at = Pos2::new(rect.center().x, rect.min.y + 21.0);
        match idx {
            0 => icons::draw_browse(painter, icon_at, 18.0, color),
            1 => icons::draw_tv(painter, icon_at, 18.0, color),
            _ => icons::draw_heart(painter, icon_at, 18.0, color, active),
        }
        painter.text(
            Pos2::new(rect.center().x, rect.max.y - 12.0),
            Align2::CENTER_CENTER,
            label,
            tab_font.clone(),
            color,
        );
        if resp.clicked() {
            match idx {
                0 => {
                    if state.screen == Screen::Details {
                        state.previous_screen = Screen::Home;
                        intent = UiIntent::Back;
                    } else if state.screen == Screen::LiveTv || state.search_active_query.is_some()
                    {
                        intent = UiIntent::Back;
                    } else {
                        state.home.focused_row = Some(0);
                        state.home.focused_row_kind = None;
                        state.home.scroll_to_focus = true;
                    }
                }
                1 => intent = UiIntent::OpenLiveTv,
                2 => intent = UiIntent::OpenFavorites,
                _ => {}
            }
        }
        tab_y += 68.0;
    }

    let title = match state.screen {
        Screen::Details => "Details",
        Screen::LiveTv => "Live TV",
        Screen::Home if is_fav_active => "Favorites",
        Screen::Home => "Discover",
    };
    let title_rect = painter.text(
        Pos2::new(left_x, cy),
        Align2::LEFT_CENTER,
        title,
        theme::font_bold(22.0),
        theme::ON_SURFACE,
    );
    left_x = title_rect.max.x + 24.0;

    // --- Right: Settings (F10), Reload (F5), Player Pill, Provider Pill ---
    let mut right_x = bar_rect.max.x - 24.0;

    // Settings 32x32 icon button
    let settings_rect =
        Rect::from_min_size(Pos2::new(right_x - 32.0, cy - 16.0), Vec2::splat(32.0));
    let settings_resp = ui
        .interact(settings_rect, ui.id().with("tb_settings"), Sense::click())
        .on_hover_text("Settings (F10)");
    if settings_resp.hovered() {
        hovered_any = true;
    }
    let settings_kb = on_home_top && state.home.top_focus == TOP_SETTINGS;
    canvas.draw_panel(
        painter,
        settings_rect,
        theme::RADIUS_CONTROL,
        if settings_resp.hovered() {
            theme::SURFACE_CONTAINER_HIGH
        } else {
            theme::SURFACE_CONTAINER
        },
        Some((
            if settings_kb { 2.0 } else { 1.0 },
            if settings_kb {
                theme::PRIMARY_BRIGHT
            } else if settings_resp.hovered() {
                theme::OUTLINE
            } else {
                theme::OUTLINE_VARIANT
            },
        )),
    );
    icons::draw_settings(
        painter,
        settings_rect.center(),
        16.0,
        if settings_resp.hovered() {
            theme::ON_SURFACE
        } else {
            theme::ON_SURFACE_VARIANT
        },
    );
    if settings_resp.clicked() {
        intent = UiIntent::OpenModal(ActiveModal::Settings);
    }
    right_x -= 32.0 + 8.0;

    // Reload 32x32 icon button
    let reload_rect = Rect::from_min_size(Pos2::new(right_x - 32.0, cy - 16.0), Vec2::splat(32.0));
    let reload_resp = ui
        .interact(reload_rect, ui.id().with("tb_reload"), Sense::click())
        .on_hover_text("Reload (F5)");
    if reload_resp.hovered() {
        hovered_any = true;
    }
    canvas.draw_panel(
        painter,
        reload_rect,
        theme::RADIUS_CONTROL,
        if reload_resp.hovered() {
            theme::SURFACE_CONTAINER_HIGH
        } else {
            theme::SURFACE_CONTAINER
        },
        Some((
            1.0,
            if reload_resp.hovered() {
                theme::OUTLINE
            } else {
                theme::OUTLINE_VARIANT
            },
        )),
    );
    icons::draw_reload(
        painter,
        reload_rect.center(),
        16.0,
        if reload_resp.hovered() {
            theme::ON_SURFACE
        } else {
            theme::ON_SURFACE_VARIANT
        },
    );
    if reload_resp.clicked() {
        intent = match state.screen {
            Screen::LiveTv => UiIntent::SelectLiveTvCountry(
                state.livetv.country_code.clone(),
                state.livetv.country_name.clone(),
                state.livetv.country_flag.clone(),
            ),
            Screen::Details => state
                .details
                .as_ref()
                .map_or(UiIntent::None, |d| UiIntent::SelectEpisode(d.episode_index)),
            Screen::Home => UiIntent::ReloadHome,
        };
    }
    right_x -= 32.0 + 10.0;

    // Active player utility pill
    let player_raw = state.modals.selected_player.trim();
    let player_display = if cfg!(feature = "embedded-player") && state.screen == Screen::LiveTv {
        "libmpv".to_string()
    } else {
        crate::ui::player_label(player_raw).unwrap_or_else(|| "Ask".to_string())
    };
    let pill_font = theme::font_mono(12.0);
    let player_w = (painter
        .layout_no_wrap(player_display.clone(), pill_font.clone(), theme::ON_SURFACE)
        .size()
        .x
        + 26.0)
        .clamp(56.0, 120.0);
    let player_rect = Rect::from_min_size(
        Pos2::new(right_x - player_w, cy - 15.0),
        Vec2::new(player_w, 30.0),
    );
    let player_resp = ui
        .interact(player_rect, ui.id().with("tb_player"), Sense::click())
        .on_hover_text("Switch video player (Ctrl+P)");
    if player_resp.hovered() {
        hovered_any = true;
    }
    canvas.draw_panel(
        painter,
        player_rect,
        theme::RADIUS_CONTROL,
        if player_resp.hovered() {
            theme::SURFACE_CONTAINER_HIGH
        } else {
            theme::SURFACE_CONTAINER
        },
        Some((
            1.0,
            if player_resp.hovered() {
                theme::OUTLINE
            } else {
                theme::OUTLINE_VARIANT
            },
        )),
    );
    painter.circle_filled(Pos2::new(player_rect.min.x + 11.0, cy), 3.0, theme::PRIMARY);
    canvas.draw_text_ellipsis(
        painter,
        Pos2::new(player_rect.min.x + 20.0, cy),
        Align2::LEFT_CENTER,
        &player_display,
        pill_font.clone(),
        if player_resp.hovered() {
            theme::ON_SURFACE
        } else {
            theme::ON_SURFACE_VARIANT
        },
        player_w - 26.0,
    );
    if player_resp.clicked() {
        intent = UiIntent::OpenModal(ActiveModal::PlayerPicker);
    }
    right_x -= player_w + 8.0;

    // Active provider utility pill
    let prov_label = state.active_provider.label();
    let prov_font = theme::font_medium(12.0);
    let prov_w = (painter
        .layout_no_wrap(prov_label.to_owned(), prov_font.clone(), theme::ON_SURFACE)
        .size()
        .x
        + 24.0)
        .clamp(78.0, 168.0);
    let prov_rect = Rect::from_min_size(
        Pos2::new(right_x - prov_w, cy - 15.0),
        Vec2::new(prov_w, 30.0),
    );
    let prov_resp = ui
        .interact(prov_rect, ui.id().with("tb_provider"), Sense::click())
        .on_hover_text("Click to cycle active catalog provider");
    if prov_resp.hovered() {
        hovered_any = true;
    }
    let prov_kb = on_home_top && state.home.top_focus == TOP_PROVIDER;
    canvas.draw_panel(
        painter,
        prov_rect,
        theme::RADIUS_CONTROL,
        if prov_resp.hovered() {
            theme::SURFACE_CONTAINER_HIGH
        } else {
            theme::SURFACE_CONTAINER
        },
        Some((
            if prov_kb { 2.0 } else { 1.0 },
            if prov_kb {
                theme::PRIMARY_BRIGHT
            } else if prov_resp.hovered() {
                theme::OUTLINE
            } else {
                theme::OUTLINE_VARIANT
            },
        )),
    );
    canvas.draw_text_ellipsis(
        painter,
        prov_rect.center(),
        Align2::CENTER_CENTER,
        prov_label,
        prov_font,
        if prov_resp.hovered() || prov_kb {
            theme::ON_SURFACE
        } else {
            theme::ON_SURFACE_VARIANT
        },
        prov_w - 16.0,
    );
    if prov_resp.clicked() {
        intent = UiIntent::SwitchProvider(state.next_provider());
    }
    right_x -= prov_w + 16.0;

    // --- Center: Inline Search Bar with `/` shortcut keycap ---
    let avail_center = (right_x - left_x - 16.0).max(160.0);
    let search_w = avail_center.min(440.0);
    // min/max, not clamp: clamp panics (and aborts) when a tiled window is very narrow.
    let search_x = (bar_rect.center().x - search_w * 0.5)
        .min(right_x - search_w)
        .max(left_x + 8.0);
    let search_rect =
        Rect::from_min_size(Pos2::new(search_x, cy - 17.0), Vec2::new(search_w, 34.0));
    let search_hovered = ui.rect_contains_pointer(search_rect);
    let search_kb = on_home_top && state.home.top_focus == TOP_SEARCH;

    canvas.draw_panel(
        painter,
        search_rect,
        theme::RADIUS_CONTROL,
        theme::SURFACE_CONTAINER,
        Some((
            if search_kb { 2.0 } else { 1.0 },
            if search_kb {
                theme::PRIMARY_BRIGHT
            } else if search_hovered {
                theme::OUTLINE
            } else {
                theme::OUTLINE_VARIANT
            },
        )),
    );

    icons::draw_search(
        painter,
        Pos2::new(search_rect.min.x + 16.0, cy),
        14.0,
        theme::OUTLINE,
    );

    // `/` keycap badge on the right
    let keycap_rect = Rect::from_min_size(
        Pos2::new(search_rect.max.x - 28.0, cy - 10.0),
        Vec2::new(20.0, 20.0),
    );
    let keycap_resp = ui
        .interact(keycap_rect, ui.id().with("tb_search_slash"), Sense::click())
        .on_hover_text("Open Quick Menu & Search (/)");
    if keycap_resp.hovered() {
        hovered_any = true;
    }
    canvas.draw_panel(
        painter,
        keycap_rect,
        theme::RADIUS_BADGE,
        theme::SURFACE_CONTAINER_HIGHEST,
        Some((1.0, theme::OUTLINE_VARIANT)),
    );
    painter.text(
        keycap_rect.center(),
        Align2::CENTER_CENTER,
        "/",
        theme::font_mono(11.0),
        theme::ON_SURFACE_VARIANT,
    );
    if keycap_resp.clicked() {
        intent = UiIntent::OpenQuickMenu;
    }

    let input_rect = Rect::from_min_max(
        Pos2::new(search_rect.min.x + 32.0, search_rect.min.y + 5.0),
        Pos2::new(keycap_rect.min.x - 8.0, search_rect.max.y - 5.0),
    );

    if state.screen == Screen::LiveTv {
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(input_rect), |ui| {
            let edit = egui::TextEdit::singleline(&mut state.livetv.search_query)
                .hint_text("Search channels...")
                .font(theme::font_regular(13.0))
                .frame(false)
                .desired_width(input_rect.width());
            if ui.add(edit).changed() {
                state.livetv.clamp_focus();
            }
        });
    } else {
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(input_rect), |ui| {
            let edit = egui::TextEdit::singleline(&mut state.menu.query)
                .hint_text("Search movies, series, anime...")
                .font(theme::font_regular(13.0))
                .frame(false)
                .desired_width(input_rect.width());
            let resp = ui.add(edit);
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                let q = state.menu.query.trim().to_string();
                if !q.is_empty() {
                    intent = UiIntent::SubmitSearch(q);
                }
            }
        });
    }

    if hovered_any {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    // Set after the rail is drawn, so scrolled page content cannot cover it.
    ui.set_clip_rect(ui.clip_rect().intersect(canvas.bounds));

    (intent, hovered_any)
}
