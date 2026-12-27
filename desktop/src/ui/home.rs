//! High-density, mouse-first desktop Home browse screen:
//! shared 56px top nav bar, filter & sort toolbar, 4-column 16:9 Continue Watching grid,
//! 6-column 2:3 Trending / Library poster grid, and compact 28px footer.

use egui::{Align2, Color32, CursorIcon, Id, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use moviebox_tui::providers::models::{MediaType, ProviderKind};

use crate::media::images::ImageCache;
use crate::state::home::{HomeCard, HomeRow, RowKind};
use crate::state::{AppState, UiIntent};
use crate::ui::canvas::Canvas;
use crate::ui::icons;
use crate::ui::theme;
use crate::ui::topbar::{self, TOPBAR_H};

const TOOLBAR_H: f32 = 44.0;
const FOOTER_H: f32 = 28.0;
const PAGE_MARGIN: f32 = 24.0;
const GRID_GUTTER: f32 = 16.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum HomeFilter {
    #[default]
    AllMedia,
    Movies,
    Series,
    Anime,
    UhdHdr,
}

impl HomeFilter {
    const ALL: [Self; 5] = [
        Self::AllMedia,
        Self::Movies,
        Self::Series,
        Self::Anime,
        Self::UhdHdr,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::AllMedia => "All Media",
            Self::Movies => "Movies",
            Self::Series => "Series",
            Self::Anime => "Anime",
            Self::UhdHdr => "4K HDR",
        }
    }

    fn matches(self, card: &HomeCard) -> bool {
        match self {
            Self::AllMedia => true,
            Self::Movies => card.media_type == MediaType::Movie,
            Self::Series => card.media_type == MediaType::Series,
            Self::Anime => {
                let lower = card.title.to_ascii_lowercase();
                card.provider == ProviderKind::Dramachi
                    || lower.contains("anime")
                    || lower.contains("shingeki")
                    || lower.contains("jujutsu")
                    || lower.contains("naruto")
                    || lower.contains("one piece")
                    || lower.contains("bleach")
                    || lower.contains("demon slayer")
            }
            Self::UhdHdr => {
                let lower = card.title.to_ascii_lowercase();
                card.provider == ProviderKind::FourKHdHub
                    || lower.contains("4k")
                    || lower.contains("2160")
                    || lower.contains("hdr")
                    || lower.contains("uhd")
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum HomeSort {
    #[default]
    Trending,
    Rating,
    Newest,
    Title,
}

impl HomeSort {
    const fn label(self) -> &'static str {
        match self {
            Self::Trending => "Trending",
            Self::Rating => "Rating",
            Self::Newest => "Newest",
            Self::Title => "Title A–Z",
        }
    }

    const fn next(self) -> Self {
        match self {
            Self::Trending => Self::Rating,
            Self::Rating => Self::Newest,
            Self::Newest => Self::Title,
            Self::Title => Self::Trending,
        }
    }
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

    ui.painter()
        .rect_filled(canvas.bounds, egui::CornerRadius::ZERO, theme::SURFACE);

    // --- 1. Shared 56px Top Navigation Bar ---
    let (tb_intent, tb_hover) = topbar::render(ui, canvas, state);
    if !matches!(tb_intent, UiIntent::None) {
        intent = tb_intent;
    }
    hovered_interactive |= tb_hover;

    // Read persisted Home filter & sort state from egui memory
    let filter_id = Id::new("mb_home_filter");
    let sort_id = Id::new("mb_home_sort");
    let mut active_filter = ui
        .ctx()
        .data(|d| d.get_temp::<HomeFilter>(filter_id))
        .unwrap_or_default();
    let mut active_sort = ui
        .ctx()
        .data(|d| d.get_temp::<HomeSort>(sort_id))
        .unwrap_or_default();

    let raw_rows = state.home.visible_rows();
    let filtered_rows: Vec<(usize, HomeRow)> = raw_rows
        .into_iter()
        .enumerate()
        .map(|(row_idx, mut row)| {
            row.cards.retain(|c| active_filter.matches(c));
            if row.kind != RowKind::ContinueWatching {
                sort_cards(&mut row.cards, active_sort);
            }
            (row_idx, row)
        })
        .collect();

    let total_titles: usize = filtered_rows.iter().map(|(_, r)| r.cards.len()).sum();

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
        let resp = ui.interact(rect, ui.id().with(("home_filter", filter as u8)), Sense::click());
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
            ui.ctx().data_mut(|d| d.insert_temp(filter_id, active_filter));
        }
        px += w + 8.0;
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
        active_sort = active_sort.next();
        ui.ctx().data_mut(|d| d.insert_temp(sort_id, active_sort));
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

                let has_any_cards = filtered_rows.iter().any(|(_, r)| !r.cards.is_empty());
                if !has_any_cards {
                    ui.horizontal(|ui| {
                        ui.add_space(PAGE_MARGIN);
                        ui.vertical(|ui| {
                            let msg = state.home.error.as_deref().unwrap_or(
                                if state.home.loading {
                                    "Loading catalog…"
                                } else if active_filter != HomeFilter::AllMedia {
                                    "No titles match the selected filter."
                                } else {
                                    "Press / or M to search for a movie or series."
                                },
                            );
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
                                    ui.ctx()
                                        .data_mut(|d| d.insert_temp(filter_id, HomeFilter::AllMedia));
                                }
                            }
                        });
                    });
                    return;
                }

                for (row_idx, row) in &filtered_rows {
                    if row.cards.is_empty() {
                        continue;
                    }
                    let row_focused = kb_nav && state.home.focused_row == Some(*row_idx);
                    let selected_col = state.home.col_for(row.kind, row.cards.len());

                    // Section header
                    ui.horizontal(|ui| {
                        ui.add_space(PAGE_MARGIN);
                        ui.label(
                            egui::RichText::new(&row.title)
                                .font(theme::font_bold(20.0))
                                .color(theme::ON_SURFACE),
                        );
                        ui.add_space(8.0);
                        ui.label(
                            egui::RichText::new(format!("{}", row.cards.len()))
                                .font(theme::font_mono(12.0))
                                .color(theme::OUTLINE),
                        );
                    });
                    ui.add_space(12.0);

                    if row.kind == RowKind::ContinueWatching {
                        let cols = Canvas::responsive_cols(inner_w, 260.0, GRID_GUTTER, 2, 4);
                        let card_w =
                            ((inner_w - GRID_GUTTER * (cols as f32 - 1.0)) / cols as f32).max(180.0);
                        let thumb_h = (card_w * 9.0 / 16.0).round();
                        let card_h = thumb_h + 56.0;

                        for (chunk_idx, chunk) in row.cards.chunks(cols).enumerate() {
                            ui.horizontal(|ui| {
                                ui.add_space(PAGE_MARGIN);
                                ui.spacing_mut().item_spacing.x = GRID_GUTTER;
                                for (c_idx, card) in chunk.iter().enumerate() {
                                    let idx = chunk_idx * cols + c_idx;
                                    let is_kb = row_focused && idx == selected_col;
                                    let (clicked, hov) = draw_continue_card(
                                        ui, canvas, card, card_w, thumb_h, card_h, is_kb, images,
                                        idx,
                                    );
                                    hovered_interactive |= hov;
                                    if clicked {
                                        state.home.select_card(*row_idx, row.kind, idx);
                                        intent = UiIntent::OpenCard(card.clone());
                                    }
                                }
                            });
                            ui.add_space(GRID_GUTTER);
                        }
                    } else {
                        let cols = Canvas::responsive_cols(inner_w, 175.0, GRID_GUTTER, 3, 6);
                        let card_w =
                            ((inner_w - GRID_GUTTER * (cols as f32 - 1.0)) / cols as f32).max(130.0);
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
                                        ui, canvas, card, card_w, poster_h, card_h, is_kb, images,
                                        *row_idx, idx,
                                    );
                                    hovered_interactive |= hov;
                                    if clicked {
                                        state.home.select_card(*row_idx, row.kind, idx);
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

#[allow(clippy::too_many_arguments)]
fn draw_continue_card(
    ui: &mut Ui,
    canvas: &Canvas,
    card: &HomeCard,
    card_w: f32,
    thumb_h: f32,
    card_h: f32,
    kb_focused: bool,
    images: &mut ImageCache,
    idx: usize,
) -> (bool, bool) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(card_w, card_h), Sense::click());
    let hovered = resp.hovered();

    let play_rect = Rect::from_min_size(
        Pos2::new(rect.max.x - 40.0, rect.min.y + thumb_h + 13.0),
        Vec2::splat(30.0),
    );
    let play_resp = ui.interact(play_rect, ui.id().with(("cw_play", idx)), Sense::click());
    let any_hover = hovered || play_resp.hovered();

    let p = ui.painter();
    let bg = if any_hover {
        theme::SURFACE_CONTAINER_HIGH
    } else {
        theme::SURFACE_CONTAINER
    };
    let border = if kb_focused {
        Some((2.0, theme::PRIMARY_BRIGHT))
    } else if any_hover {
        Some((1.0, theme::OUTLINE))
    } else {
        Some((1.0, theme::OUTLINE_VARIANT))
    };
    canvas.draw_panel(p, rect, theme::RADIUS_CARD, bg, border);

    // 16:9 thumbnail
    let thumb_rect = Rect::from_min_size(
        Pos2::new(rect.min.x + 1.0, rect.min.y + 1.0),
        Vec2::new(card_w - 2.0, thumb_h - 1.0),
    );
    let tex = card
        .poster_url
        .as_deref()
        .filter(|_| ui.is_rect_visible(rect))
        .and_then(|u| images.get_or_request(ui.ctx(), u));
    if let Some(tex) = tex {
        canvas.draw_image_cover(p, &tex, thumb_rect, theme::RADIUS_CONTROL);
    } else {
        canvas.draw_panel(
            p,
            thumb_rect,
            theme::RADIUS_CONTROL,
            theme::SURFACE_CONTAINER_LOWEST,
            None,
        );
        canvas.draw_text_ellipsis(
            p,
            thumb_rect.center(),
            Align2::CENTER_CENTER,
            &card.title,
            theme::font_medium(13.0),
            theme::OUTLINE,
            thumb_rect.width() - 20.0,
        );
    }

    // Remaining-time badge (bottom-right of thumbnail)
    if let Some(rem) = remaining_label(card) {
        let badge_font = theme::font_mono(11.0);
        let bw = p
            .layout_no_wrap(rem.clone(), badge_font.clone(), theme::ON_SURFACE)
            .size()
            .x
            + 12.0;
        let badge_rect = Rect::from_min_size(
            Pos2::new(thumb_rect.max.x - bw - 8.0, thumb_rect.max.y - 26.0),
            Vec2::new(bw, 18.0),
        );
        canvas.draw_panel(
            p,
            badge_rect,
            theme::RADIUS_BADGE,
            theme::BADGE_BG,
            Some((1.0, theme::OUTLINE_VARIANT)),
        );
        p.text(
            badge_rect.center(),
            Align2::CENTER_CENTER,
            &rem,
            badge_font,
            theme::ON_SURFACE,
        );
    }

    // Bottom progress bar along thumbnail edge
    let pct = card.progress.unwrap_or(0.0).clamp(0.0, 100.0) / 100.0;
    let track = Rect::from_min_size(
        Pos2::new(thumb_rect.min.x, thumb_rect.max.y - 3.0),
        Vec2::new(thumb_rect.width(), 3.0),
    );
    p.rect_filled(track, egui::CornerRadius::ZERO, theme::SURFACE_CONTAINER_HIGHEST);
    if pct > 0.0 {
        let fill = Rect::from_min_size(track.min, Vec2::new((track.width() * pct).max(4.0), 3.0));
        p.rect_filled(fill, egui::CornerRadius::ZERO, theme::PRIMARY_BRIGHT);
    }

    // Title + quality/episode subtitle
    let text_w = (card_w - 60.0).max(60.0);
    canvas.draw_text_ellipsis(
        p,
        Pos2::new(rect.min.x + 12.0, rect.min.y + thumb_h + 18.0),
        Align2::LEFT_CENTER,
        &card.title,
        theme::font_medium(13.5),
        theme::ON_SURFACE,
        text_w,
    );
    let sub = format!("{} · {}", card.media_label(), card.provider.label());
    canvas.draw_text_ellipsis(
        p,
        Pos2::new(rect.min.x + 12.0, rect.min.y + thumb_h + 38.0),
        Align2::LEFT_CENTER,
        &sub,
        theme::font_regular(11.5),
        theme::OUTLINE,
        text_w,
    );

    // Inline Play icon button on right
    let play_bg = if play_resp.hovered() {
        theme::PRIMARY_BRIGHT
    } else if any_hover {
        theme::PRIMARY
    } else {
        theme::SURFACE_CONTAINER_HIGH
    };
    let play_fg = if any_hover {
        theme::ON_PRIMARY
    } else {
        theme::PRIMARY
    };
    canvas.draw_panel(p, play_rect, theme::RADIUS_CONTROL, play_bg, None);
    icons::draw_play(p, play_rect.center(), 13.0, play_fg);

    (resp.clicked() || play_resp.clicked(), any_hover)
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
    _row_idx: usize,
    _idx: usize,
) -> (bool, bool) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(card_w, card_h), Sense::click());
    let hovered = resp.hovered();
    let p = ui.painter();

    // 2:3 Poster frame
    let poster_rect = Rect::from_min_size(rect.min, Vec2::new(card_w, poster_h));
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
        .filter(|_| ui.is_rect_visible(rect))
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
    let (badge_text, is_tertiary) = infer_quality_badge(card);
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
        Some((
            1.0,
            if is_tertiary {
                theme::TERTIARY_AMBER
            } else {
                theme::OUTLINE_VARIANT
            },
        )),
    );
    p.text(
        badge_rect.center(),
        Align2::CENTER_CENTER,
        badge_text,
        badge_font,
        if is_tertiary {
            theme::TERTIARY
        } else {
            theme::ON_SURFACE
        },
    );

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

fn sort_cards(cards: &mut [HomeCard], sort: HomeSort) {
    match sort {
        HomeSort::Trending => {}
        HomeSort::Rating => {
            cards.sort_by(|a, b| {
                let ra = a
                    .rating
                    .as_deref()
                    .and_then(|s| s.trim().parse::<f32>().ok())
                    .unwrap_or(-1.0);
                let rb = b
                    .rating
                    .as_deref()
                    .and_then(|s| s.trim().parse::<f32>().ok())
                    .unwrap_or(-1.0);
                rb.partial_cmp(&ra).unwrap_or(std::cmp::Ordering::Equal)
            });
        }
        HomeSort::Newest => {
            cards.sort_by(|a, b| b.year.cmp(&a.year));
        }
        HomeSort::Title => {
            cards.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
        }
    }
}

fn infer_quality_badge(card: &HomeCard) -> (&'static str, bool) {
    let lower = card.title.to_ascii_lowercase();
    if lower.contains("hdr") || lower.contains("dolby vision") {
        ("HDR", true)
    } else if card.provider == ProviderKind::FourKHdHub
        || lower.contains("4k")
        || lower.contains("2160")
        || lower.contains("uhd")
    {
        ("4K", true)
    } else {
        ("1080p", false)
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
