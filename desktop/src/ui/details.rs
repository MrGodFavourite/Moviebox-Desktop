//! Desktop Media Details screen:
//! shared 56px top nav bar, breadcrumb bar, 3:9 split layout with sticky left sidebar
//! (2:3 poster, Play best, Switch player, 2x2 metadata grid) and right main column
//! (title, max-w-prose synopsis, season/episode/language strips, inline quality/codec filter
//! chips, and high-density interactive stream table).

use egui::{Align2, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use moviebox_tui::providers::models::Release;
use moviebox_tui::tui::widgets::extract_nuvio_badges;

use crate::media::images::ImageCache;
use crate::platform::format_bytes;
use crate::state::details::{DetailsZone, FilterKind, QuickChip, quality_bucket};
use crate::state::settings::ActiveModal;
use crate::state::{AppState, UiIntent};
use crate::ui::canvas::Canvas;
use crate::ui::icons;
use crate::ui::theme;
use crate::ui::topbar::{self, TOPBAR_H};

const BREADCRUMB_H: f32 = 42.0;
const ROW_H: f32 = 52.0;
const PAGE_MARGIN: f32 = 24.0;
const SPLIT_GAP: f32 = 24.0;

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

    let Some(det_state) = state.details.clone() else {
        return UiIntent::Back;
    };

    // --- 1. Shared 56px Top Navigation Bar ---
    let (tb_intent, tb_hover) = topbar::render(ui, canvas, state);
    if !matches!(tb_intent, UiIntent::None) {
        intent = tb_intent;
    }
    hovered_interactive |= tb_hover;

    // --- 2. Breadcrumb Bar (42px) ---
    let bc_rect = Rect::from_min_size(
        Pos2::new(canvas.bounds.min.x, canvas.bounds.min.y + TOPBAR_H),
        Vec2::new(canvas.width(), BREADCRUMB_H),
    );
    // Cinematic backdrop: the title's artwork, darkened so text stays readable.
    if let Some(url) = det_state.details.poster_url.as_deref() {
        if let Some(tex) = images.get_or_request(ui.ctx(), url) {
            let area = Rect::from_min_max(bc_rect.min, canvas.bounds.max);
            let p = ui.painter();
            canvas.draw_image_cover(p, &tex, area, 0.0);
            // Artwork shows at the top and melts into the page behind the streams.
            let mid = area.min.y + area.height() * 0.42;
            let clear = theme::SURFACE.gamma_multiply(0.55);
            let dense = theme::SURFACE.gamma_multiply(0.93);
            fade(p, Rect::from_min_max(area.min, Pos2::new(area.max.x, mid)), clear, dense);
            fade(p, Rect::from_min_max(Pos2::new(area.min.x, mid), area.max), dense, theme::SURFACE);
        }
    }

    let bc_cy = bc_rect.center().y;
    let back_label = "Back to Home";
    let back_font = theme::font_medium(12.5);
    let back_tw = ui
        .painter()
        .layout_no_wrap(back_label.to_owned(), back_font.clone(), theme::ON_SURFACE)
        .size()
        .x;
    let back_rect = Rect::from_min_size(
        Pos2::new(bc_rect.min.x + PAGE_MARGIN, bc_cy - 14.0),
        Vec2::new(back_tw + 32.0, 28.0),
    );
    let back_resp = ui.interact(back_rect, ui.id().with("det_back_home"), Sense::click());
    if back_resp.hovered() {
        hovered_interactive = true;
    }
    {
        let p = ui.painter();
        if back_resp.hovered() {
            canvas.draw_panel(
                p,
                back_rect,
                theme::RADIUS_CONTROL,
                theme::SURFACE_CONTAINER_HIGH,
                Some((1.0, theme::OUTLINE)),
            );
        }
        let col = if back_resp.hovered() {
            theme::ON_SURFACE
        } else {
            theme::ON_SURFACE_VARIANT
        };
        icons::draw_back_arrow(p, Pos2::new(back_rect.min.x + 12.0, bc_cy), 14.0, col);
        p.text(
            Pos2::new(back_rect.min.x + 24.0, bc_cy),
            Align2::LEFT_CENTER,
            back_label,
            back_font,
            col,
        );
    }
    if back_resp.clicked() {
        intent = UiIntent::Back;
    }

    // Right side of breadcrumb bar: Downloads + Save to Favorites (+ active download cancel)
    let mut bc_rx = bc_rect.max.x - PAGE_MARGIN;

    let dl_btn_w = 104.0;
    let dl_btn_rect = Rect::from_min_size(
        Pos2::new(bc_rx - dl_btn_w, bc_cy - 14.0),
        Vec2::new(dl_btn_w, 28.0),
    );
    let dl_btn_resp = ui.interact(
        dl_btn_rect,
        ui.id().with("det_bc_downloads"),
        Sense::click(),
    );
    if dl_btn_resp.hovered() {
        hovered_interactive = true;
    }
    {
        let p = ui.painter();
        canvas.draw_panel(
            p,
            dl_btn_rect,
            theme::RADIUS_CONTROL,
            if dl_btn_resp.hovered() {
                theme::SURFACE_CONTAINER_HIGH
            } else {
                theme::SURFACE_CONTAINER
            },
            Some((
                1.0,
                if dl_btn_resp.hovered() {
                    theme::OUTLINE
                } else {
                    theme::OUTLINE_VARIANT
                },
            )),
        );
        let col = if dl_btn_resp.hovered() {
            theme::ON_SURFACE
        } else {
            theme::ON_SURFACE_VARIANT
        };
                p.text(
            dl_btn_rect.center(),
            Align2::CENTER_CENTER,
            "Downloads",
            theme::font_medium(12.0),
            col,
        );
    }
    if dl_btn_resp.clicked() {
        intent = UiIntent::OpenDownloadFolder;
    }
    bc_rx -= dl_btn_w + 8.0;

    let fav_label = if det_state.is_favorite {
        "Saved to Favorites"
    } else {
        "Save to Favorites"
    };
    let fav_w = if det_state.is_favorite { 146.0 } else { 140.0 };
    let fav_rect = Rect::from_min_size(
        Pos2::new(bc_rx - fav_w, bc_cy - 14.0),
        Vec2::new(fav_w, 28.0),
    );
    let fav_resp = ui.interact(fav_rect, ui.id().with("det_bc_fav"), Sense::click());
    if fav_resp.hovered() {
        hovered_interactive = true;
    }
    let fav_kb = kb_nav && det_state.zone == DetailsZone::Buttons && det_state.button_index == 1;
    {
        let p = ui.painter();
        canvas.draw_panel(
            p,
            fav_rect,
            theme::RADIUS_CONTROL,
            if fav_resp.hovered() {
                theme::SURFACE_CONTAINER_HIGH
            } else {
                theme::SURFACE_CONTAINER
            },
            Some((
                if fav_kb { 2.0 } else { 1.0 },
                if fav_kb {
                    theme::PRIMARY_BRIGHT
                } else if det_state.is_favorite {
                    theme::PRIMARY
                } else if fav_resp.hovered() {
                    theme::OUTLINE
                } else {
                    theme::OUTLINE_VARIANT
                },
            )),
        );
        let col = if det_state.is_favorite {
            theme::PRIMARY
        } else if fav_resp.hovered() {
            theme::ON_SURFACE
        } else {
            theme::ON_SURFACE_VARIANT
        };
        icons::draw_heart(
            p,
            Pos2::new(fav_rect.min.x + 15.0, bc_cy),
            13.0,
            col,
            det_state.is_favorite,
        );
        p.text(
            Pos2::new(fav_rect.min.x + 28.0, bc_cy),
            Align2::LEFT_CENTER,
            fav_label,
            theme::font_medium(12.0),
            col,
        );
    }
    if fav_resp.clicked() {
        intent = UiIntent::ToggleFavoriteCurrent;
    }
    bc_rx -= fav_w + 8.0;

    if let Some(status) = &state.download_status {
        let cancel_label = format!("{status} · Cancel");
        let cw = (ui
            .painter()
            .layout_no_wrap(
                cancel_label.clone(),
                theme::font_mono(11.5),
                theme::ON_SURFACE,
            )
            .size()
            .x
            + 20.0)
            .min(280.0);
        let cancel_rect =
            Rect::from_min_size(Pos2::new(bc_rx - cw, bc_cy - 14.0), Vec2::new(cw, 28.0));
        let cancel_resp = ui.interact(cancel_rect, ui.id().with("det_dl_cancel"), Sense::click());
        if cancel_resp.hovered() {
            hovered_interactive = true;
        }
        let p = ui.painter();
        canvas.draw_panel(
            p,
            cancel_rect,
            theme::RADIUS_CONTROL,
            theme::SURFACE_CONTAINER,
            Some((1.0, theme::SECONDARY)),
        );
        canvas.draw_text_ellipsis(
            p,
            cancel_rect.center(),
            Align2::CENTER_CENTER,
            &cancel_label,
            theme::font_mono(11.5),
            theme::ON_SURFACE,
            cw - 14.0,
        );
        if cancel_resp.clicked() {
            intent = UiIntent::CancelDownload;
        }
        bc_rx -= cw + 8.0;
    }
    {
        let p = ui.painter();
        let genre = det_state
            .details
            .genres
            .first()
            .cloned()
            .unwrap_or_else(|| {
                if det_state.details.is_series() {
                    "Series".to_string()
                } else {
                    "Movies".to_string()
                }
            });
        let trail = format!("  /  {}  /  {}", genre, det_state.details.title);
        canvas.draw_text_ellipsis(
            p,
            Pos2::new(back_rect.max.x + 4.0, bc_cy),
            Align2::LEFT_CENTER,
            &trail,
            theme::font_regular(12.5),
            theme::OUTLINE,
            (bc_rx - back_rect.max.x - 16.0).max(0.0),
        );
    }

    // --- 3. 2-Column Split (3:9 ratio on desktop) ---
    let body_top = bc_rect.max.y + 20.0;
    let body_bottom = canvas.bounds.max.y - 20.0;
    let body_h = (body_bottom - body_top).max(200.0);
    let content_w = (canvas.width() - PAGE_MARGIN * 2.0).max(560.0);
    let side_w = ((content_w - SPLIT_GAP) * 0.22).clamp(210.0, 280.0);
    let main_w = (content_w - SPLIT_GAP - side_w).max(360.0);

    let side_rect = Rect::from_min_size(
        Pos2::new(canvas.bounds.min.x + PAGE_MARGIN, body_top),
        Vec2::new(side_w, body_h),
    );
    let main_rect = Rect::from_min_size(
        Pos2::new(side_rect.max.x + SPLIT_GAP, body_top),
        Vec2::new(main_w, body_h),
    );

    let visible: Vec<usize> = det_state.filtered_stream_indices();

    // --- Left Sticky Sidebar ---
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(side_rect), |ui| {
        egui::ScrollArea::vertical()
            .id_salt("det_sidebar_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let sw = side_w - 14.0;
                let poster_h = (sw * 1.5).min((body_h * 0.66).max(240.0));
                let (poster_rect, _) =
                    ui.allocate_exact_size(Vec2::new(sw, poster_h), Sense::hover());
                let p = ui.painter();
                canvas.draw_panel(
                    p,
                    poster_rect,
                    theme::RADIUS_CARD,
                    theme::SURFACE_CONTAINER,
                    Some((1.0, theme::OUTLINE_VARIANT)),
                );
                canvas.draw_text_ellipsis(
                    p,
                    poster_rect.center(),
                    Align2::CENTER_CENTER,
                    &det_state.details.title,
                    theme::font_medium(14.0),
                    theme::OUTLINE,
                    sw - 24.0,
                );
                if let Some(url) = det_state.details.poster_url.as_deref() {
                    if let Some(tex) = images.get_or_request(ui.ctx(), url) {
                        canvas.draw_image_cover(
                            p,
                            &tex,
                            poster_rect.shrink(1.0),
                            theme::RADIUS_CARD - 1.0,
                        );
                    }
                }

                // Rating badge on poster top-right
                if let Some(rating) = det_state
                    .details
                    .imdb_rating
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                {
                    let b_rect = Rect::from_min_size(
                        Pos2::new(poster_rect.max.x - 66.0, poster_rect.min.y + 10.0),
                        Vec2::new(56.0, 24.0),
                    );
                    canvas.draw_panel(
                        p,
                        b_rect,
                        theme::RADIUS_BADGE,
                        theme::BADGE_BG,
                        Some((1.0, theme::OUTLINE_VARIANT)),
                    );
                    icons::draw_star(
                        p,
                        Pos2::new(b_rect.min.x + 12.0, b_rect.center().y),
                        5.0,
                        theme::TERTIARY,
                    );
                    p.text(
                        Pos2::new(b_rect.min.x + 22.0, b_rect.center().y),
                        Align2::LEFT_CENTER,
                        rating.trim(),
                        theme::font_mono(12.0),
                        theme::TERTIARY,
                    );
                }

                ui.add_space(12.0);

                // Full-width Primary CTA: Play best in mpv
                // Plays the highlighted stream, so say so once one is highlighted.
                let verb = if det_state.stream_index == 0 {
                    "Play best"
                } else {
                    "Play selected"
                };
                let play_label = match crate::ui::player_label(&state.modals.selected_player) {
                    Some(name) => format!("{verb} in {name}"),
                    None => format!("{verb}…"),
                };
                let (play_rect, play_resp) =
                    ui.allocate_exact_size(Vec2::new(sw, 38.0), Sense::click());
                if play_resp.hovered() {
                    hovered_interactive = true;
                }
                let play_kb =
                    kb_nav && det_state.zone == DetailsZone::Buttons && det_state.button_index == 0;
                {
                    let p = ui.painter();
                    canvas.draw_panel(
                        p,
                        play_rect,
                        theme::RADIUS_CONTROL,
                        if play_resp.hovered() {
                            theme::PRIMARY_BRIGHT
                        } else {
                            theme::PRIMARY
                        },
                        if play_kb {
                            Some((2.0, theme::ON_SURFACE))
                        } else {
                            None
                        },
                    );
                    let max_tw = sw - 44.0;
                    let tw = p
                        .layout_no_wrap(
                            play_label.clone(),
                            theme::font_bold(13.5),
                            theme::ON_PRIMARY,
                        )
                        .size()
                        .x
                        .min(max_tw);
                    let start = play_rect.center().x - (tw + 20.0) * 0.5;
                    icons::draw_play(
                        p,
                        Pos2::new(start + 6.0, play_rect.center().y),
                        13.0,
                        theme::ON_PRIMARY,
                    );
                    canvas.draw_text_ellipsis(
                        p,
                        Pos2::new(start + 20.0, play_rect.center().y),
                        Align2::LEFT_CENTER,
                        &play_label,
                        theme::font_bold(13.5),
                        theme::ON_PRIMARY,
                        max_tw,
                    );
                }
                if play_resp.clicked() {
                    let target = det_state.selected_release().cloned().or_else(|| {
                        visible
                            .first()
                            .and_then(|&i| det_state.streams.get(i).cloned())
                    });
                    if let Some(rel) = target {
                        intent = UiIntent::PlayRelease(rel);
                    }
                }

                ui.add_space(8.0);

                // Secondary row: Download | Player (keyboard button_index 2 and 3)
                let (row, _) = ui.allocate_exact_size(Vec2::new(sw, 34.0), Sense::hover());
                let half = (sw - 8.0) * 0.5;
                for (slot, label, index) in [(0.0_f32, "Download", 2), (1.0, "Player", 3)] {
                    let r = Rect::from_min_size(
                        Pos2::new(row.min.x + slot * (half + 8.0), row.min.y),
                        Vec2::new(half, 34.0),
                    );
                    let resp =
                        ui.interact(r, ui.id().with(("det_side_btn", index)), Sense::click());
                    if resp.hovered() {
                        hovered_interactive = true;
                    }
                    let kb = kb_nav
                        && det_state.zone == DetailsZone::Buttons
                        && det_state.button_index == index;
                    let p = ui.painter();
                    canvas.draw_panel(
                        p,
                        r,
                        theme::RADIUS_CONTROL,
                        if resp.hovered() {
                            theme::SURFACE_CONTAINER_HIGHEST
                        } else {
                            theme::SURFACE_CONTAINER_HIGH
                        },
                        Some(if kb {
                            (2.0, theme::PRIMARY_BRIGHT)
                        } else {
                            (1.0, theme::OUTLINE_VARIANT)
                        }),
                    );
                    p.text(
                        r.center(),
                        Align2::CENTER_CENTER,
                        label,
                        theme::font_medium(13.0),
                        theme::ON_SURFACE,
                    );
                    if resp.clicked() {
                        if index == 3 {
                            intent = UiIntent::OpenModal(ActiveModal::PlayerPicker);
                        } else if let Some(rel) = det_state.selected_release() {
                            intent = UiIntent::DownloadRelease(rel.clone());
                        }
                    }
                }

                ui.add_space(14.0);

                // 2x2 Metadata Grid (Rating, Runtime, Release, Audio)
                let (meta_rect, _) = ui.allocate_exact_size(Vec2::new(sw, 112.0), Sense::hover());
                let p = ui.painter();
                canvas.draw_panel(
                    p,
                    meta_rect,
                    theme::RADIUS_CARD,
                    theme::SURFACE_CONTAINER,
                    Some((1.0, theme::OUTLINE_VARIANT)),
                );
                let mid_x = meta_rect.center().x;
                let mid_y = meta_rect.center().y;
                p.line_segment(
                    [
                        Pos2::new(mid_x, meta_rect.min.y + 10.0),
                        Pos2::new(mid_x, meta_rect.max.y - 10.0),
                    ],
                    Stroke::new(1.0, theme::OUTLINE_VARIANT),
                );
                p.line_segment(
                    [
                        Pos2::new(meta_rect.min.x + 10.0, mid_y),
                        Pos2::new(meta_rect.max.x - 10.0, mid_y),
                    ],
                    Stroke::new(1.0, theme::OUTLINE_VARIANT),
                );

                let rating_val = det_state
                    .details
                    .imdb_rating
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .map(|r| format!("★ {}", r.trim()))
                    .unwrap_or_else(|| "—".to_string());
                let runtime_val = det_state
                    .details
                    .duration
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("—")
                    .to_string();
                let release_val = det_state
                    .details
                    .year
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("—")
                    .to_string();
                let audio_val = det_state
                    .details
                    .audios
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .map(|s| s.trim().to_string())
                    .unwrap_or_else(|| {
                        if det_state.details.dubs.len() > 1 {
                            format!("{} Tracks", det_state.details.dubs.len())
                        } else {
                            "Original".to_string()
                        }
                    });

                let cells: [(&str, String, Rect, Color32); 4] = [
                    (
                        "RATING",
                        rating_val,
                        Rect::from_min_max(meta_rect.min, Pos2::new(mid_x, mid_y)),
                        theme::TERTIARY,
                    ),
                    (
                        "RUNTIME",
                        runtime_val,
                        Rect::from_min_max(
                            Pos2::new(mid_x, meta_rect.min.y),
                            Pos2::new(meta_rect.max.x, mid_y),
                        ),
                        theme::ON_SURFACE,
                    ),
                    (
                        "RELEASE",
                        release_val,
                        Rect::from_min_max(
                            Pos2::new(meta_rect.min.x, mid_y),
                            Pos2::new(mid_x, meta_rect.max.y),
                        ),
                        theme::ON_SURFACE,
                    ),
                    (
                        "AUDIO",
                        audio_val,
                        Rect::from_min_max(Pos2::new(mid_x, mid_y), meta_rect.max),
                        theme::ON_SURFACE,
                    ),
                ];

                for (k, v, cell, val_col) in cells {
                    p.text(
                        Pos2::new(cell.min.x + 12.0, cell.min.y + 16.0),
                        Align2::LEFT_CENTER,
                        k,
                        theme::font_bold(10.0),
                        theme::OUTLINE,
                    );
                    canvas.draw_text_ellipsis(
                        p,
                        Pos2::new(cell.min.x + 12.0, cell.min.y + 36.0),
                        Align2::LEFT_CENTER,
                        &v,
                        theme::font_medium(13.0),
                        val_col,
                        cell.width() - 20.0,
                    );
                }
            });
    });

    // --- Right Main Column ---
    let mut cur_y = main_rect.min.y;
    let mut rx = main_rect.min.x;
    let mut rw = main_rect.width();

    // Episode column between the poster and the streams (wide windows, series only).
    let ep_column = !det_state.details.seasons.is_empty() && rw >= 700.0;
    if ep_column {
        let col = Rect::from_min_size(main_rect.min, Vec2::new(230.0, main_rect.height()));
        rx += 230.0 + SPLIT_GAP;
        rw -= 230.0 + SPLIT_GAP;
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(col), |ui| {
            ui.set_clip_rect(col);
            ui.horizontal_wrapped(|ui| {
                for (i, s) in det_state.details.seasons.iter().enumerate() {
                    let label = format!("Season {}", s.number);
                    let resp = ui.selectable_label(i == det_state.season_index, label);
                    hovered_interactive |= resp.hovered();
                    if resp.clicked() {
                        intent = UiIntent::SelectSeason(i);
                    }
                }
            });
            ui.add_space(6.0);
            let Some(season) = det_state.details.seasons.get(det_state.season_index) else {
                return;
            };
            egui::ScrollArea::vertical()
                .id_salt("det_episode_column")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    for (i, ep) in season.episodes.iter().enumerate() {
                        let active = i == det_state.episode_index;
                        let text = egui::RichText::new(format!("Episode {:02}", ep.number))
                            .font(theme::font_medium(13.0))
                            .color(if active {
                                theme::PRIMARY
                            } else {
                                theme::ON_SURFACE
                            });
                        let btn = egui::Button::new(text)
                            .fill(if active {
                                theme::SURFACE_CONTAINER_HIGH
                            } else {
                                theme::SURFACE_CONTAINER_LOW
                            })
                            .min_size(Vec2::new(ui.available_width(), 38.0));
                        let resp = ui.add(btn);
                        hovered_interactive |= resp.hovered();
                        if active && det_state.scroll_chips_to_focus {
                            resp.scroll_to_me(Some(egui::Align::Center));
                        }
                        if resp.clicked() {
                            intent = UiIntent::SelectEpisode(i);
                        }
                    }
                });
        });
    }

    // Title (36px bold) + inline stream count pill
    {
        let p = ui.painter();
        let count_label = if det_state.loading_streams && det_state.streams.is_empty() {
            "Searching…".to_string()
        } else if visible.len() == 1 {
            "1 stream".to_string()
        } else {
            format!("{} streams", visible.len())
        };
        let count_font = theme::font_mono(12.0);
        let count_w = p
            .layout_no_wrap(count_label.clone(), count_font.clone(), theme::ON_SURFACE)
            .size()
            .x
            + 18.0;
        canvas.draw_text_ellipsis(
            p,
            Pos2::new(rx, cur_y + 24.0),
            Align2::LEFT_CENTER,
            &det_state.details.title,
            theme::font_bold(42.0),
            theme::ON_SURFACE,
            (rw - count_w - 16.0).max(120.0),
        );
        let count_rect = Rect::from_min_size(
            Pos2::new(rx + rw - count_w, cur_y + 8.0),
            Vec2::new(count_w, 24.0),
        );
        canvas.draw_panel(
            p,
            count_rect,
            theme::RADIUS_PILL,
            theme::SURFACE_CONTAINER_HIGHEST,
            Some((1.0, theme::OUTLINE_VARIANT)),
        );
        p.text(
            count_rect.center(),
            Align2::CENTER_CENTER,
            &count_label,
            count_font,
            theme::ON_SURFACE_VARIANT,
        );
    }
    cur_y += 58.0;

    // Concise synopsis (max-w-prose ~ 660px)
    if let Some(desc) = det_state
        .details
        .description
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        let desc_h = if canvas.height() < 640.0 { 38.0 } else { 56.0 };
        let desc_rect = Rect::from_min_size(Pos2::new(rx, cur_y), Vec2::new(rw.min(680.0), desc_h));
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(desc_rect), |ui| {
            ui.set_clip_rect(desc_rect);
            egui::ScrollArea::vertical()
                .id_salt("det_desc_scroll")
                .max_height(desc_h)
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(desc.trim())
                            .font(theme::font_regular(15.0))
                            .color(theme::ON_SURFACE_VARIANT),
                    );
                });
        });
        cur_y += desc_h + 12.0;
    }

    // Season / Episode / Language compact horizontal strips (for series / multi-dub)
    if !ep_column && !det_state.details.seasons.is_empty() {
        let strip_rect = Rect::from_min_size(Pos2::new(rx, cur_y), Vec2::new(rw, 34.0));
        redirect_wheel_horizontal(ui, strip_rect);
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(strip_rect), |ui| {
            egui::ScrollArea::horizontal()
                .id_salt("det_seasons_scroll")
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        for (i, s) in det_state.details.seasons.iter().enumerate() {
                            let active = i == det_state.season_index;
                            let btn = egui::Button::new(
                                egui::RichText::new(format!("Season {}", s.number))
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
                            .corner_radius(theme::corner_radius(theme::RADIUS_CONTROL));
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
        cur_y += 38.0;

        if let Some(season) = det_state.details.seasons.get(det_state.season_index) {
            let ep_rect = Rect::from_min_size(Pos2::new(rx, cur_y), Vec2::new(rw, 34.0));
            redirect_wheel_horizontal(ui, ep_rect);
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(ep_rect), |ui| {
                egui::ScrollArea::horizontal()
                    .id_salt("det_episodes_scroll")
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            for (i, ep) in season.episodes.iter().enumerate() {
                                let active = i == det_state.episode_index;
                                let btn = egui::Button::new(
                                    egui::RichText::new(format!("E{:02}", ep.number))
                                        .font(theme::font_mono(12.0))
                                        .color(if active {
                                            theme::ON_PRIMARY
                                        } else {
                                            theme::ON_SURFACE_VARIANT
                                        }),
                                )
                                .fill(if active {
                                    theme::PRIMARY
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
                                .corner_radius(theme::corner_radius(theme::RADIUS_CONTROL));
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
            cur_y += 38.0;
        }
    }

    if det_state.details.dubs.len() > 1 {
        let lang_rect = Rect::from_min_size(Pos2::new(rx, cur_y), Vec2::new(rw, 34.0));
        redirect_wheel_horizontal(ui, lang_rect);
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(lang_rect), |ui| {
            egui::ScrollArea::horizontal()
                .id_salt("det_langs_scroll")
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        for (i, dub) in det_state.details.dubs.iter().enumerate() {
                            let active = i == det_state.language_index;
                            let btn = egui::Button::new(
                                egui::RichText::new(&dub.label)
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
                            .corner_radius(theme::corner_radius(theme::RADIUS_CONTROL));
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
        cur_y += 38.0;
    }

    if det_state.scroll_chips_to_focus {
        if let Some(ds) = state.details.as_mut() {
            ds.scroll_chips_to_focus = false;
        }
    }

    // --- Inline Quality / Codec Filter Chip Bar + Source/Language Dropdowns ---
    let chip_bar_h = 34.0;
    let chip_cy = cur_y + chip_bar_h * 0.5;
    let mut cx = rx;
    let chip_font = theme::font_medium(12.0);
    for chip in QuickChip::ALL {
        let label = chip.label();
        let tw = ui
            .painter()
            .layout_no_wrap(label.to_owned(), chip_font.clone(), theme::ON_SURFACE)
            .size()
            .x;
        let w = tw + 22.0;
        let rect = Rect::from_min_size(Pos2::new(cx, chip_cy - 13.0), Vec2::new(w, 26.0));
        let resp = ui.interact(
            rect,
            ui.id().with(("det_qchip", chip as u8)),
            Sense::click(),
        );
        if resp.hovered() {
            hovered_interactive = true;
        }
        let is_on = chip == det_state.filter.quick
            && (chip != QuickChip::All || !det_state.filter.is_active());
        let p = ui.painter();
        canvas.draw_panel(
            p,
            rect,
            theme::RADIUS_PILL,
            if is_on || resp.hovered() {
                theme::SURFACE_CONTAINER_HIGH
            } else {
                theme::SURFACE_CONTAINER
            },
            Some((
                1.0,
                if is_on {
                    theme::PRIMARY
                } else if resp.hovered() {
                    theme::OUTLINE
                } else {
                    theme::OUTLINE_VARIANT
                },
            )),
        );
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            chip_font.clone(),
            if is_on {
                theme::PRIMARY
            } else if resp.hovered() {
                theme::ON_SURFACE
            } else {
                theme::ON_SURFACE_VARIANT
            },
        );
        if resp.clicked() {
            if chip == QuickChip::All {
                intent = UiIntent::ClearStreamFilters;
            } else if let Some(ds) = state.details.as_mut() {
                ds.filter.quick = chip;
                ds.stream_index = 0;
                ui.ctx().request_repaint();
            }
        }
        cx += w + 6.0;
    }

    // Right-aligned Source & Language filter dropdown pills (preserves addon/language filtering)
    let chips_w: f32 = QuickChip::ALL
        .iter()
        .map(|c| {
            ui.painter()
                .layout_no_wrap(c.label().to_owned(), chip_font.clone(), theme::ON_SURFACE)
                .size()
                .x
                + 28.0
        })
        .sum();
    // Three dropdowns need roughly 390px beside the chips.
    let wrap = chips_w + 480.0 > rw;
    let drop_cy = if wrap { chip_cy + 32.0 } else { chip_cy };
    let drops_w: f32 = [
        ("Source", det_state.filter.source.as_deref()),
        ("Quality", det_state.filter.quality.as_deref()),
        ("Language", det_state.filter.language.as_deref()),
    ]
    .iter()
    .map(|(name, val)| {
        let text = format!("{name}: {}", val.unwrap_or("All"));
        let galley = ui.painter().layout_no_wrap(text, chip_font.clone(), theme::ON_SURFACE);
        (galley.size().x + 24.0).min(170.0)
    })
    .sum();
    let mut fx = if wrap { rx + drops_w + 12.0 } else { rx + rw };
    for (fi, kind) in [
        FilterKind::Language,
        FilterKind::Quality,
        FilterKind::Source,
    ]
    .into_iter()
    .enumerate()
    {
        let val = match kind {
            FilterKind::Source => det_state.filter.source.as_deref(),
            FilterKind::Language => det_state.filter.language.as_deref(),
            FilterKind::Quality => det_state.filter.quality.as_deref(),
        };
        let label = format!("{}: {}", kind.label(), val.unwrap_or("All"));
        let w = (ui
            .painter()
            .layout_no_wrap(label.clone(), chip_font.clone(), theme::ON_SURFACE)
            .size()
            .x
            + 24.0)
            .min(170.0);
        let rect = Rect::from_min_size(Pos2::new(fx - w, drop_cy - 13.0), Vec2::new(w, 26.0));
        let resp = ui.interact(rect, ui.id().with(("det_adv_f", fi)), Sense::click());
        if resp.hovered() {
            hovered_interactive = true;
        }
        let is_open = det_state.open_filter == Some(kind);
        let narrowed = val.is_some();
        let kb =
            kb_nav && det_state.zone == DetailsZone::Filters && det_state.filter_index == 2 - fi;
        let p = ui.painter();
        canvas.draw_panel(
            p,
            rect,
            theme::RADIUS_CONTROL,
            if is_open || resp.hovered() {
                theme::SURFACE_CONTAINER_HIGH
            } else {
                theme::SURFACE_CONTAINER
            },
            Some((
                if kb { 2.0 } else { 1.0 },
                if kb {
                    theme::PRIMARY_BRIGHT
                } else if narrowed || is_open {
                    theme::PRIMARY
                } else if resp.hovered() {
                    theme::OUTLINE
                } else {
                    theme::OUTLINE_VARIANT
                },
            )),
        );
        canvas.draw_text_ellipsis(
            p,
            rect.center(),
            Align2::CENTER_CENTER,
            &label,
            chip_font.clone(),
            if narrowed {
                theme::PRIMARY
            } else {
                theme::ON_SURFACE_VARIANT
            },
            w - 14.0,
        );
        if resp.clicked() {
            if let Some(ds) = state.details.as_mut() {
                ds.open_filter = if ds.open_filter == Some(kind) {
                    None
                } else {
                    Some(kind)
                };
            }
        }
        fx -= w + 6.0;
    }
    cur_y += chip_bar_h + 10.0 + if wrap { 32.0 } else { 0.0 };

    // Optional expanded Source / Language filter tray
    if let Some(open_kind) = det_state.open_filter {
        let opts = det_state.filter_options(open_kind);
        let current = match open_kind {
            FilterKind::Source => det_state.filter.source.clone(),
            FilterKind::Quality => det_state.filter.quality.clone(),
            FilterKind::Language => det_state.filter.language.clone(),
        };
        let tray_h = 40.0;
        let tray_rect = Rect::from_min_size(Pos2::new(rx, cur_y), Vec2::new(rw, tray_h));
        canvas.draw_panel(
            ui.painter(),
            tray_rect,
            theme::RADIUS_CONTROL,
            theme::SURFACE_CONTAINER_LOW,
            Some((1.0, theme::OUTLINE_VARIANT)),
        );
        redirect_wheel_horizontal(ui, tray_rect);
        let inner = tray_rect.shrink2(Vec2::new(10.0, 6.0));
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
            egui::ScrollArea::horizontal()
                .id_salt(("det_filter_opts", open_kind as u8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        for (val, label, count) in opts {
                            let active = val == current;
                            let btn = egui::Button::new(
                                egui::RichText::new(format!("{label} ({count})"))
                                    .font(theme::font_medium(12.0))
                                    .color(if active {
                                        theme::ON_PRIMARY
                                    } else {
                                        theme::ON_SURFACE
                                    }),
                            )
                            .fill(if active {
                                theme::PRIMARY
                            } else {
                                theme::SURFACE_CONTAINER
                            })
                            .min_size(Vec2::new(0.0, 24.0))
                            .corner_radius(theme::corner_radius(theme::RADIUS_CONTROL));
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
        cur_y += tray_h + 10.0;
    }

    // --- High-Density Interactive Stream Table ---
    let rows_h = visible.len().max(1) as f32 * ROW_H + 8.0;
    let table_h = rows_h.min((body_bottom - cur_y).max(ROW_H + 8.0));
    let table_rect = Rect::from_min_size(Pos2::new(rx, cur_y), Vec2::new(rw, table_h));
    canvas.draw_panel(
        ui.painter(),
        table_rect,
        theme::RADIUS_CARD,
        theme::SURFACE_CONTAINER_LOW,
        Some((1.0, theme::OUTLINE_VARIANT)),
    );

    let actions_col_w = 172.0;
    let seeds_col_w = 72.0;
    let size_col_w = 84.0;
    let qual_col_w = 86.0;
    // 12px is reserved for the always-visible scrollbar so header and rows align.
    let scrollbar_w = 12.0;
    let src_col_w =
        (rw - actions_col_w - seeds_col_w - size_col_w - qual_col_w - 32.0 - scrollbar_w)
            .max(140.0);

    let x_src = table_rect.min.x + 16.0;
    let x_qual = x_src + src_col_w + 8.0;
    let x_size = x_qual + qual_col_w + size_col_w;
    let x_seeds = x_size + seeds_col_w;

    // Table body
    let list_inner = Rect::from_min_max(
        Pos2::new(table_rect.min.x + 4.0, table_rect.min.y + 4.0),
        Pos2::new(table_rect.max.x - 4.0, table_rect.max.y - 4.0),
    );
    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(list_inner), |ui| {
        if det_state.loading_streams && det_state.streams.is_empty() {
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                ui.label(
                    egui::RichText::new("Loading streams…")
                        .font(theme::font_medium(13.5))
                        .color(theme::ON_SURFACE_VARIANT),
                );
            });
            return;
        }
        if let Some(err) = &det_state.error {
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                ui.label(
                    egui::RichText::new(err)
                        .font(theme::font_medium(13.5))
                        .color(theme::SECONDARY),
                );
            });
            return;
        }
        if visible.is_empty() {
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                ui.label(
                    egui::RichText::new(
                        "No matching streams found. Try clearing filters or switching provider.",
                    )
                    .font(theme::font_regular(13.5))
                    .color(theme::OUTLINE),
                );
            });
            return;
        }

        egui::ScrollArea::vertical()
            .id_salt("det_streams_scroll")
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (vis_idx, &orig_idx) in visible.iter().enumerate() {
                    let Some(rel) = det_state.streams.get(orig_idx) else {
                        continue;
                    };
                    let kb_selected = kb_nav
                        && det_state.zone == DetailsZone::Streams
                        && vis_idx == det_state.stream_index;

                    let row_h = ROW_H;
                    let (row_rect, row_resp) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), row_h),
                        Sense::click(),
                    );
                    if vis_idx == det_state.stream_index && det_state.scroll_to_focus {
                        row_resp.scroll_to_me(Some(egui::Align::Center));
                        if let Some(ds) = state.details.as_mut() {
                            ds.scroll_to_focus = false;
                        }
                    }
                    if !ui.is_rect_visible(row_rect) {
                        continue;
                    }
                    if row_resp.hovered() {
                        hovered_interactive = true;
                    }

                    // Right-aligned row action buttons: Play (62x28) + Download (30x28)
                    let play_btn_rect = Rect::from_min_size(
                        Pos2::new(row_rect.max.x - 14.0 - 62.0, row_rect.center().y - 14.0),
                        Vec2::new(62.0, 28.0),
                    );
                    let dl_btn_rect = Rect::from_min_size(
                        Pos2::new(play_btn_rect.min.x - 8.0 - 86.0, row_rect.center().y - 14.0),
                        Vec2::new(86.0, 28.0),
                    );
                    let play_resp = ui.interact(
                        play_btn_rect,
                        ui.id().with(("det_row_play", orig_idx)),
                        Sense::click(),
                    );
                    let dl_resp = ui
                        .interact(
                            dl_btn_rect,
                            ui.id().with(("det_row_dl", orig_idx)),
                            Sense::click(),
                        )
                        .on_hover_text("Download stream");
                    let any_hover = row_resp.hovered() || play_resp.hovered() || dl_resp.hovered();
                    if any_hover {
                        hovered_interactive = true;
                    }

                    let p = ui.painter();
                    let row_bg = if kb_selected || any_hover {
                        theme::SURFACE_CONTAINER_HIGH
                    } else if vis_idx % 2 == 1 {
                        theme::ROW_STRIPE
                    } else {
                        theme::SURFACE_CONTAINER_LOW
                    };
                    p.rect_filled(row_rect, theme::corner_radius(theme::RADIUS_CONTROL), row_bg);
                    if kb_selected {
                        let accent = Rect::from_min_size(row_rect.min, Vec2::new(3.0, row_h));
                        p.rect_filled(accent, egui::CornerRadius::ZERO, theme::PRIMARY_BRIGHT);
                    }

                    // Col 1: Release / Addon Source + compact badges + filename
                    let r_x_src = row_rect.min.x + 15.0;
                    let src_text = rel.source_label().to_owned();
                    let src_rect = canvas.draw_text_ellipsis(
                        p,
                        Pos2::new(r_x_src, row_rect.min.y + 22.0),
                        Align2::LEFT_CENTER,
                        &src_text,
                        theme::font_medium(13.0),
                        theme::ON_SURFACE,
                        src_col_w - 8.0,
                    );

                    // Inline compact codec/HDR badges next to source if room permits
                    let mut bx = src_rect.max.x + 8.0;
                    let b_max_x = r_x_src + src_col_w - 4.0;
                    let badges = extract_nuvio_badges(rel);
                    let tag_font = theme::font_mono(10.0);
                    for (txt, is_amber) in compact_badges(&badges) {
                        let tw = p
                            .layout_no_wrap(txt.clone(), tag_font.clone(), theme::ON_SURFACE)
                            .size()
                            .x
                            + 10.0;
                        if bx + tw > b_max_x {
                            break;
                        }
                        let t_rect = Rect::from_min_size(
                            Pos2::new(bx, row_rect.min.y + 9.0),
                            Vec2::new(tw, 16.0),
                        );
                        canvas.draw_panel(
                            p,
                            t_rect,
                            theme::RADIUS_BADGE,
                            theme::SURFACE_CONTAINER_HIGHEST,
                            None,
                        );
                        p.text(
                            t_rect.center(),
                            Align2::CENTER_CENTER,
                            &txt,
                            tag_font.clone(),
                            if is_amber {
                                theme::TERTIARY
                            } else {
                                theme::ON_SURFACE_VARIANT
                            },
                        );
                        bx += tw + 4.0;
                    }

                    canvas.draw_text_ellipsis(
                        p,
                        Pos2::new(r_x_src, row_rect.min.y + 36.0),
                        Align2::LEFT_CENTER,
                        &rel.filename,
                        theme::font_regular(11.5),
                        theme::OUTLINE,
                        src_col_w - 6.0,
                    );

                    // Col 2: Quality badge
                    let q_text = quality_bucket(rel);
                    let is_4k = q_text.starts_with("4K");
                    let is_1080 = q_text.starts_with("1080");
                    let q_rect = Rect::from_min_size(
                        Pos2::new(x_qual - 1.0, row_rect.center().y - 11.0),
                        Vec2::new(66.0, 22.0),
                    );
                    p.text(
                        q_rect.center(),
                        Align2::CENTER_CENTER,
                        &q_text,
                        theme::font_mono(11.0),
                        if is_4k {
                            theme::TERTIARY
                        } else if is_1080 {
                            theme::PRIMARY
                        } else {
                            theme::ON_SURFACE_VARIANT
                        },
                    );

                    // Col 3: Size (monospace right-aligned)
                    let size_str = rel
                        .size_bytes
                        .filter(|&b| b > 0)
                        .map(format_bytes)
                        .unwrap_or_else(|| "—".to_string());
                    p.text(
                        Pos2::new(x_size - 9.0, row_rect.center().y),
                        Align2::RIGHT_CENTER,
                        &size_str,
                        theme::font_mono(12.0),
                        theme::ON_SURFACE_VARIANT,
                    );

                    // Col 4: Seeds (monospace right-aligned)
                    let mut seeds_str = extract_seeds(rel);
                    if seeds_str.parse::<u64>().is_ok() {
                        seeds_str.push_str(" seeds");
                    } else if seeds_str == "HTTP" {
                        seeds_str.clear();
                    }
                    p.text(
                        Pos2::new(x_seeds - 9.0, row_rect.center().y),
                        Align2::RIGHT_CENTER,
                        &seeds_str,
                        theme::font_mono(12.0),
                        if seeds_str == "HTTP" {
                            theme::PRIMARY
                        } else {
                            theme::OUTLINE
                        },
                    );

                    // Col 5: Download + Play buttons
                    canvas.draw_panel(
                        p,
                        dl_btn_rect,
                        theme::RADIUS_CONTROL,
                        if dl_resp.hovered() {
                            theme::SURFACE_CONTAINER_HIGHEST
                        } else {
                            theme::SURFACE_CONTAINER_LOW
                        },
                        Some((
                            1.0,
                            if dl_resp.hovered() {
                                theme::OUTLINE
                            } else {
                                theme::OUTLINE_VARIANT
                            },
                        )),
                    );
                    p.text(
                        dl_btn_rect.center(),
                        Align2::CENTER_CENTER,
                        "Download",
                        theme::font_medium(12.0),
                        theme::ON_SURFACE_VARIANT,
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
                    p.text(
                        play_btn_rect.center(),
                        Align2::CENTER_CENTER,
                        "Play",
                        theme::font_bold(12.0),
                        play_fg,
                    );

                    if dl_resp.clicked() {
                        intent = UiIntent::DownloadRelease(rel.clone());
                    } else if play_resp.clicked() || row_resp.clicked() {
                        if let Some(ds) = state.details.as_mut() {
                            ds.stream_index = vis_idx;
                            ds.zone = DetailsZone::Streams;
                        }
                        intent = UiIntent::PlayRelease(rel.clone());
                    }
                }
            });
    });

    if hovered_interactive {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    intent
}

/// Vertical gradient between two colours.
fn fade(painter: &egui::Painter, r: Rect, top: Color32, bottom: Color32) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(r.left_top(), top);
    mesh.colored_vertex(r.right_top(), top);
    mesh.colored_vertex(r.right_bottom(), bottom);
    mesh.colored_vertex(r.left_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(egui::Shape::mesh(mesh));
}

fn redirect_wheel_horizontal(ui: &Ui, rect: Rect) {
    if ui.rect_contains_pointer(rect) {
        ui.input_mut(|i| {
            i.smooth_scroll_delta.x += i.smooth_scroll_delta.y;
            i.smooth_scroll_delta.y = 0.0;
        });
    }
}

fn compact_badges(b: &moviebox_tui::tui::widgets::NuvioBadgeSet) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    if let Some(h) = b.hdr {
        out.push((h.to_string(), true));
    }
    if let Some(a) = b.audio {
        out.push((a.to_string(), false));
    }
    if let Some(c) = b.codec {
        out.push((c.to_string(), false));
    }
    if b.cached {
        out.push(("Cached".to_string(), false));
    }
    out
}

fn extract_seeds(rel: &Release) -> String {
    let combined = format!("{} {}", rel.source_label(), rel.filename);
    // Look for common torrent seed indicators like "👤 142" or "S:142"
    if let Some(idx) = combined.find('👤') {
        let rest = &combined[idx + '👤'.len_utf8()..];
        let digits: String = rest
            .trim_start()
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if !digits.is_empty() {
            return digits;
        }
    }
    if rel
        .direct_url()
        .is_some_and(|u| u.to_ascii_lowercase().starts_with("http"))
    {
        return "HTTP".to_string();
    }
    "—".to_string()
}
