use crate::models::MediaDetails;
pub(crate) use crate::tui::widgets::{
    extract_media_tags, extract_nuvio_badges, loading_spinner as stream_loading_spinner,
    render_nuvio_badge_bar, render_poster_placeholder, resolution_badge_spans,
};
use crate::tui::{
    state::AppState,
    theme::{Theme, theme_color},
};
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Wrap},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetailsLayoutTier {
    Wide,
    Medium,
    Narrow,
    Tiny,
}

impl DetailsLayoutTier {
    pub fn for_area(area: Rect) -> Self {
        if area.width < 60 || area.height < 22 {
            Self::Tiny
        } else if area.width < 85 {
            Self::Narrow
        } else if area.width < 115 {
            Self::Medium
        } else {
            Self::Wide
        }
    }

    pub(crate) fn header_height(self, area: Rect, details: Option<&MediaDetails>) -> u16 {
        let (minimum, maximum, synopsis_limit, reserved_width) = match self {
            Self::Wide => (5, 11, 4, 18),
            Self::Medium => (5, 10, 3, 16),
            Self::Narrow => (4, 9, 3, 4),
            Self::Tiny => (4, 7, 2, 4),
        };
        let available_maximum = area.height.saturating_sub(match self {
            Self::Wide => 14,
            Self::Medium => 12,
            Self::Narrow => 10,
            Self::Tiny => 8,
        });
        let maximum = maximum.min(available_maximum.max(minimum));

        let Some(details) = details else {
            return minimum.min(maximum);
        };
        let synopsis = details.description.as_deref().unwrap_or_default();
        let show_poster = !matches!(self, Self::Tiny | Self::Narrow) && area.width >= 75;
        let text_width = area
            .width
            .saturating_sub(if show_poster { reserved_width } else { 4 })
            .max(20) as usize;
        let title = &details.title;
        let title_rows = crate::tui::text::width(title)
            .div_ceil(text_width)
            .clamp(1, 2);
        let has_cast = details.stars.as_ref().is_some_and(|s| !s.trim().is_empty());
        let has_director = details
            .director
            .as_ref()
            .is_some_and(|d| !d.trim().is_empty());
        let has_genres = !details.genres.is_empty();
        let has_extra_meta = has_cast || has_director || has_genres;
        let meta_lines = title_rows + 1 + 1 + (if has_extra_meta { 1 } else { 0 });
        let synopsis_rows = if synopsis.trim().is_empty() {
            0
        } else {
            crate::tui::text::width(synopsis)
                .div_ceil(text_width)
                .clamp(1, synopsis_limit)
        };
        let content_rows = if show_poster {
            6
        } else {
            meta_lines + synopsis_rows
        };
        (content_rows as u16 + 2).clamp(minimum, maximum)
    }
    pub fn footer_height(self, width: u16) -> u16 {
        if width >= DETAILS_FOOTER_SPLIT_THRESHOLD {
            1
        } else {
            2
        }
    }
}

pub const DETAILS_FOOTER_SPLIT_THRESHOLD: u16 = 80;

include!("layout.rs");

pub fn draw(frame: &mut Frame, area: Rect, state: &mut AppState, theme: &Theme) {
    let modal_active = state.has_active_modal();
    let layout = details_screen_layout(area, state.selected_details.as_ref());
    let tier = layout.tier;
    let header_area = layout.header_area;
    let workflow_area = layout.workflow_area;
    let bottom_area = layout.bottom_area;
    let footer_area = layout.footer_area;
    let details = match &state.selected_details {
        Some(d) => d,
        None => {
            if let Some(err) = &state.details_error {
                let box_width = area.width.saturating_sub(4).clamp(30, 60).min(area.width);
                let box_height = area.height.saturating_sub(2).clamp(5, 7).min(area.height);
                let x = area.x + (area.width.saturating_sub(box_width)) / 2;
                let y = area.y + (area.height.saturating_sub(box_height)) / 2;
                let error_area = Rect::new(x, y, box_width, box_height);

                let error_block = Block::default()
                    .borders(Borders::ALL)
                    .border_type(crate::tui::overlay::border_type(state.basic_terminal))
                    .border_style(if modal_active {
                        theme.muted
                    } else {
                        theme.error
                    })
                    .title(Line::from(vec![Span::styled(
                        " Error Loading Details ",
                        if modal_active {
                            theme.muted
                        } else {
                            theme.error.add_modifier(Modifier::BOLD)
                        },
                    )]));

                let err_msg =
                    crate::tui::text::truncate_width(err, (box_width.saturating_sub(4)) as usize);
                let mut text = vec![
                    Line::from(""),
                    Line::from(Span::styled(
                        err_msg,
                        if modal_active {
                            theme.muted
                        } else {
                            theme.text
                        },
                    )),
                    Line::from(""),
                ];
                let hint_spans = if modal_active {
                    vec![
                        Span::styled("[r] Retry", theme.muted),
                        Span::raw("   "),
                        Span::styled("[Esc] Back", theme.muted),
                    ]
                } else {
                    let mut s = crate::tui::overlay::key_hint("r", "Retry", theme);
                    s.push(Span::raw("   "));
                    s.extend(crate::tui::overlay::key_hint("Esc", "Back", theme));
                    s
                };
                text.push(Line::from(hint_spans));

                let error_p = Paragraph::new(text)
                    .block(error_block)
                    .alignment(Alignment::Center);

                frame.render_widget(error_p, error_area);
                return;
            }

            let spinner = stream_loading_spinner(state.tick_count, state.basic_terminal);

            let vertical_chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Percentage(45),
                    Constraint::Length(1),
                    Constraint::Percentage(50),
                ])
                .split(area);

            let loading_spans = if modal_active {
                vec![Span::styled(
                    if state.basic_terminal {
                        format!("Loading details {spinner}")
                    } else {
                        format!("{spinner}   Loading details...")
                    },
                    theme.muted,
                )]
            } else if state.basic_terminal {
                vec![Span::styled(
                    format!("Loading details {spinner}"),
                    theme.lavender,
                )]
            } else {
                vec![
                    Span::styled(
                        format!("{spinner} "),
                        theme.accent.add_modifier(Modifier::BOLD),
                    ),
                    Span::raw(" "),
                    Span::styled(
                        "Loading details...",
                        theme.subtext1.add_modifier(Modifier::BOLD),
                    ),
                ]
            };
            let loading_p = Paragraph::new(Line::from(loading_spans))
                .alignment(ratatui::layout::Alignment::Center);
            frame.render_widget(loading_p, vertical_chunks[1]);
            return;
        }
    };

    let raw_title = if !details.title.trim().is_empty() {
        &details.title
    } else if let Some(res) = state.search_results.iter().find(|r| {
        if let Some(act_id) = state.active_subject_id.as_deref() {
            r.id == act_id
        } else {
            false
        }
    }) {
        &res.title
    } else {
        "Unknown Title"
    };
    let title = crate::providers::moviebox::clean_moviebox_title(raw_title);
    let intro = details
        .description
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            state
                .search_preview
                .as_ref()
                .filter(|p| p.id.value == details.id.value && p.id.provider == details.id.provider)
                .and_then(|p| p.description.as_deref())
        })
        .unwrap_or("No description available.");
    let year = details
        .year
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            state.search_results.iter().find_map(|r| {
                if let Some(act_id) = state.active_subject_id.as_deref() {
                    (r.id == act_id).then_some(r.release_year.as_str())
                } else {
                    None
                }
            })
        })
        .unwrap_or("N/A");
    let is_series = details.is_series() && !state.available_seasons.is_empty();
    let has_languages = details.has_languages();
    let type_str = if is_series { "Series" } else { "Movie" };

    let genres = if !details.genres.is_empty() {
        details.genres.join(", ")
    } else {
        "N/A".to_string()
    };
    let duration = details
        .duration
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("N/A");
    let imdb_rating = details
        .imdb_rating
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("N/A");
    let tagline = details.tagline.as_deref();

    let details_block = Block::default()
        .borders(Borders::ALL)
        .border_type(crate::tui::overlay::border_type(state.basic_terminal))
        .border_style(if modal_active {
            theme.muted
        } else {
            theme.surface1
        })
        .padding(ratatui::widgets::Padding::new(
            if matches!(tier, DetailsLayoutTier::Wide) {
                2
            } else {
                1
            },
            1,
            0,
            0,
        ));

    let inner_area = details_block.inner(header_area);
    frame.render_widget(details_block.clone(), header_area);

    let show_poster = !matches!(tier, DetailsLayoutTier::Tiny | DetailsLayoutTier::Narrow)
        && inner_area.height >= 5
        && inner_area.width >= 75;
    let poster_width = if show_poster {
        let width_for_height = state
            .poster_image
            .as_ref()
            .zip(state.image_picker.as_ref())
            .map(|(image, picker)| {
                let font_size = picker.font_size();
                let font_w = font_size.width.max(1);
                let font_h = font_size.height.max(1);
                let area_h_px = (inner_area.height as f32) * (font_h as f32);
                let aspect = image.width() as f32 / (image.height() as f32).max(1.0);
                let area_w_px = area_h_px * aspect;
                ((area_w_px / font_w as f32).round() as u16).max(1)
            })
            .unwrap_or_else(|| ((inner_area.height as f32 * (4.0 / 3.0)).round() as u16).max(6));
        width_for_height.clamp(12, 22)
    } else {
        0
    };

    let meta_constraints = if show_poster {
        vec![
            Constraint::Length(poster_width),
            Constraint::Length(2),
            Constraint::Min(20),
        ]
    } else {
        vec![Constraint::Min(20)]
    };

    let meta_area = if show_poster {
        let chunks = Layout::default()
            .direction(Direction::Horizontal)
            .constraints(meta_constraints)
            .split(inner_area);

        let poster_area = chunks[0];
        if state.native_posters && state.poster_image.is_some() {
            if !modal_active && poster_area.width > 0 && poster_area.height > 0 {
                if let Some(path) = state
                    .active_subject_id
                    .as_deref()
                    .and_then(crate::cache::find_cached_image_path)
                {
                    crate::tui::clear_area(frame, poster_area, theme);
                    state.native_poster_slots.push(
                        crate::tui::state::NativePosterSlot {
                            path: path.to_string_lossy().into_owned(),
                            x: poster_area.x,
                            y: poster_area.y,
                            w: poster_area.width,
                            h: poster_area.height,
                            kind: 2,
                        },
                    );
                }
            }
        } else if let Some(img) = &state.poster_image {
            if !modal_active {
                if let Some(picker) = &mut state.image_picker {
                    let img_width = poster_area.width;
                    let img_height = poster_area.height;
                    if img_width > 0 && img_height > 0 {
                        crate::tui::clear_area(frame, poster_area, theme);
                        if let Some((proto_area, proto)) = &mut state.poster_protocol {
                            if proto_area.width == img_width && proto_area.height == img_height {
                                let image_widget = ratatui_image::Image::new(proto);
                                frame.render_widget(image_widget, poster_area);
                            } else if let Ok(protocol) = picker.new_protocol(
                                (**img).clone(),
                                poster_area.into(),
                                ratatui_image::Resize::Fit(None),
                            ) {
                                state.poster_protocol = Some((poster_area, protocol));
                                if let Some((_, p)) = &state.poster_protocol {
                                    let image_widget = ratatui_image::Image::new(p);
                                    frame.render_widget(image_widget, poster_area);
                                }
                            }
                        } else if let Ok(protocol) = picker.new_protocol(
                            (**img).clone(),
                            poster_area.into(),
                            ratatui_image::Resize::Fit(None),
                        ) {
                            state.poster_protocol = Some((poster_area, protocol));
                            if let Some((_, p)) = &state.poster_protocol {
                                let image_widget = ratatui_image::Image::new(p);
                                frame.render_widget(image_widget, poster_area);
                            }
                        }
                    }
                }
            }
        } else {
            let is_in_flight = state.image_supported && (state.is_loading || state.preview_loading);
            render_poster_placeholder(
                frame,
                poster_area,
                theme,
                state.basic_terminal,
                is_in_flight,
                state.tick_count,
                modal_active,
            );
        }

        chunks[2]
    } else {
        inner_area
    };

    let text_width = meta_area.width as usize;
    let total_height = meta_area.height as usize;

    let mut rendered_lines: Vec<Line> = Vec::new();
    let title_style = if modal_active {
        theme.muted
    } else {
        theme.text.add_modifier(Modifier::BOLD)
    };
    let title_w = crate::tui::text::width(title);
    if title_w <= text_width {
        rendered_lines.push(Line::from(vec![Span::styled(title, title_style)]));
    } else {
        let wrapped_title = crate::tui::text::wrap_text(title, text_width);
        for line in wrapped_title.into_iter().take(2) {
            rendered_lines.push(Line::from(vec![Span::styled(line, title_style)]));
        }
    }

    let bullet_sep = if state.basic_terminal { " - " } else { "  " };
    let (b_year_s, b_sep_s, b_type_s, b_dur_s, b_rating_s, b_audio_lbl_s, b_audio_val_s, b_prov_s) =
        if modal_active {
            (
                theme.muted,
                theme.muted,
                theme.muted,
                theme.muted,
                theme.muted,
                theme.muted,
                theme.muted,
                theme.muted,
            )
        } else {
            (
                theme.subtext1,
                theme.overlay0,
                theme.accent.add_modifier(Modifier::BOLD),
                theme.subtext1,
                theme.rating.add_modifier(Modifier::BOLD),
                theme.subtext1.add_modifier(Modifier::BOLD),
                theme.accent,
                theme.subtext1,
            )
        };
    let pill_bg = theme.surface0_color();
    let make_pill = |label: String, style: Style| -> Span<'static> {
        if state.basic_terminal || modal_active {
            Span::styled(label, style)
        } else {
            Span::styled(format!(" {label} "), style.bg(pill_bg))
        }
    };
    let mut badge_spans: Vec<Span<'static>> = Vec::new();
    if !year.is_empty() && year != "N/A" {
        badge_spans.push(make_pill(year.to_string(), b_year_s));
        badge_spans.push(Span::styled(bullet_sep, b_sep_s));
    }
    badge_spans.push(make_pill(type_str.to_string(), b_type_s));

    if !duration.trim().is_empty() && duration != "N/A" {
        badge_spans.push(Span::styled(bullet_sep, b_sep_s));
        badge_spans.push(make_pill(duration.to_string(), b_dur_s));
    }

    if !imdb_rating.trim().is_empty() && imdb_rating != "N/A" {
        badge_spans.push(Span::styled(bullet_sep, b_sep_s));
        let rating_txt = if state.basic_terminal {
            format!("IMDb {imdb_rating}")
        } else {
            format!("★ {imdb_rating}")
        };
        badge_spans.push(make_pill(rating_txt, b_rating_s));
    }

    let audio_str = if has_languages {
        None
    } else {
        details
            .audios
            .as_deref()
            .filter(|s| !s.trim().is_empty() && *s != "N/A")
            .map(|s| s.to_string())
    };

    let bullet_w = crate::tui::text::width(bullet_sep);
    let provider_name = details.id.provider.label();
    let provider_w = if !provider_name.is_empty() {
        bullet_w + crate::tui::text::width(provider_name)
    } else {
        0
    };
    let current_badge_w: usize = badge_spans
        .iter()
        .map(|s| crate::tui::text::width(&s.content))
        .sum();

    if let Some(audios) = audio_str {
        let label_w = 7;
        if current_badge_w + provider_w + bullet_w + label_w + 4 <= text_width {
            badge_spans.push(Span::styled(bullet_sep, b_sep_s));
            badge_spans.push(Span::styled("Audio: ", b_audio_lbl_s));
            let available_audio_w =
                text_width.saturating_sub(current_badge_w + provider_w + bullet_w + label_w);
            let display_audios = if crate::tui::text::width(&audios) > available_audio_w {
                crate::tui::text::truncate_width(&audios, available_audio_w).into_owned()
            } else {
                audios
            };
            badge_spans.push(Span::styled(display_audios, b_audio_val_s));
        }
    }

    if !provider_name.is_empty() {
        badge_spans.push(Span::styled(bullet_sep, b_sep_s));
        badge_spans.push(Span::styled(provider_name.to_string(), b_prov_s));
    }

    rendered_lines.push(Line::from(badge_spans));

    if let Some(t) = tagline.filter(|t| !t.trim().is_empty()) {
        rendered_lines.push(Line::from(vec![Span::styled(
            format!("\"{t}\""),
            if modal_active {
                theme.muted
            } else {
                theme.subtext1.add_modifier(Modifier::ITALIC)
            },
        )]));
    }

    let mut extra_meta_spans = Vec::new();
    let mut extra_meta_w = 0;
    let (meta_lbl_s, meta_val_s, meta_sep_s) = if modal_active {
        (theme.muted, theme.muted, theme.muted)
    } else {
        (
            theme.subtext1.add_modifier(Modifier::BOLD),
            Style::default().fg(theme_color(
                theme.subtext1,
                theme.text.fg.unwrap_or(theme.base),
            )),
            theme.overlay1,
        )
    };
    if !details.genres.is_empty() {
        let label_w = 7;
        let val_w = crate::tui::text::width(&genres);
        if label_w + 4 <= text_width {
            extra_meta_spans.push(Span::styled("Genre: ", meta_lbl_s));
            let available_genre_w = text_width.saturating_sub(label_w);
            let display_genres = if val_w > available_genre_w {
                crate::tui::text::truncate_width(&genres, available_genre_w)
            } else {
                std::borrow::Cow::Borrowed(genres.as_str())
            };
            extra_meta_w += label_w + crate::tui::text::width(&display_genres);
            extra_meta_spans.push(Span::styled(display_genres, meta_val_s));
        }
    }
    if let Some(dir) = details
        .director
        .as_deref()
        .filter(|d| !d.trim().is_empty() && *d != "N/A")
    {
        let sep_w = if !extra_meta_spans.is_empty() {
            bullet_w
        } else {
            0
        };
        let label_w = 10;
        let val_w = crate::tui::text::width(dir);
        if extra_meta_w + sep_w + label_w + 4 <= text_width {
            if !extra_meta_spans.is_empty() {
                extra_meta_spans.push(Span::styled(bullet_sep, meta_sep_s));
            }
            extra_meta_spans.push(Span::styled("Director: ", meta_lbl_s));
            let available_dir_w = text_width.saturating_sub(extra_meta_w + sep_w + label_w);
            let display_dir = if val_w > available_dir_w {
                crate::tui::text::truncate_width(dir, available_dir_w)
            } else {
                std::borrow::Cow::Borrowed(dir)
            };
            extra_meta_w += sep_w + label_w + crate::tui::text::width(&display_dir);
            extra_meta_spans.push(Span::styled(display_dir, meta_val_s));
        }
    }
    if let Some(cast) = details
        .stars
        .as_deref()
        .filter(|s| !s.trim().is_empty() && *s != "N/A")
    {
        let sep_w = if !extra_meta_spans.is_empty() {
            bullet_w
        } else {
            0
        };
        let label_w = 6;
        let val_w = crate::tui::text::width(cast);
        if extra_meta_w + sep_w + label_w + 4 <= text_width {
            if !extra_meta_spans.is_empty() {
                extra_meta_spans.push(Span::styled(bullet_sep, meta_sep_s));
            }
            extra_meta_spans.push(Span::styled("Cast: ", meta_lbl_s));
            let available_cast_w = text_width.saturating_sub(extra_meta_w + sep_w + label_w);
            let display_cast = if val_w > available_cast_w {
                crate::tui::text::truncate_width(cast, available_cast_w)
            } else {
                std::borrow::Cow::Borrowed(cast)
            };
            extra_meta_spans.push(Span::styled(display_cast, meta_val_s));
        }
    }
    let has_extra_meta = !extra_meta_spans.is_empty();

    let reserved_bottom = if has_extra_meta { 1 } else { 0 };
    let remaining_height = total_height.saturating_sub(rendered_lines.len() + reserved_bottom);
    let (include_spacer, max_synopsis_lines) = if remaining_height >= 2 {
        (true, remaining_height.saturating_sub(1))
    } else {
        (false, remaining_height)
    };

    if include_spacer {
        rendered_lines.push(Line::from(""));
    }

    if max_synopsis_lines > 0 {
        let mut wrapped_synopsis = crate::tui::text::wrap_text(intro, text_width);
        if wrapped_synopsis.len() > max_synopsis_lines {
            wrapped_synopsis.truncate(max_synopsis_lines);
            if let Some(last) = wrapped_synopsis.last_mut() {
                let hint = " ... [i: More]";
                let hint_w = crate::tui::text::width(hint);
                if crate::tui::text::width(last) + hint_w <= text_width {
                    last.push_str(hint);
                } else {
                    let truncated =
                        crate::tui::text::truncate_width(last, text_width.saturating_sub(hint_w));
                    *last = format!("{truncated}{hint}");
                }
            }
        }
        for line in wrapped_synopsis {
            rendered_lines.push(Line::from(vec![Span::styled(
                line,
                if modal_active {
                    theme.muted
                } else {
                    theme.subtext1
                },
            )]));
        }
    }

    if has_extra_meta {
        rendered_lines.push(Line::from(extra_meta_spans));
    }
    if !state.basic_terminal && rendered_lines.len() < total_height {
        let fav_active = state.is_selected_details_favorited();
        let fav_label = if fav_active { " ★ Favorited " } else { " ★ Favorite " };
        let action_line = if modal_active {
            Line::from(vec![
                Span::styled(" ▶ Play ", theme.muted),
                Span::raw("  "),
                Span::styled(fav_label, theme.muted),
                Span::raw("  "),
                Span::styled(" ⬇ Download ", theme.muted),
                Span::raw("  "),
                Span::styled(" Sources ", theme.muted),
            ])
        } else {
            let dark_pill = Style::default()
                .bg(Color::Rgb(28, 28, 34))
                .fg(Color::Rgb(228, 232, 240))
                .add_modifier(Modifier::BOLD);
            Line::from(vec![
                Span::styled(
                    " ▶ Play ",
                    Style::default()
                        .bg(Color::Rgb(255, 255, 255))
                        .fg(Color::Rgb(0, 0, 0))
                        .add_modifier(Modifier::BOLD),
                ),
                Span::raw("  "),
                Span::styled(
                    fav_label,
                    if fav_active {
                        dark_pill.fg(Color::Rgb(250, 204, 21))
                    } else {
                        dark_pill
                    },
                ),
                Span::raw("  "),
                Span::styled(" ⬇ Download ", dark_pill),
                Span::raw("  "),
                Span::styled(" Sources ", dark_pill),
            ])
        };
        rendered_lines.push(action_line);
    }

    let meta_p = Paragraph::new(rendered_lines);
    frame.render_widget(meta_p, meta_area);
    let streams_count = state.selected_resources.len();

    render_workflow(
        frame,
        workflow_area,
        state,
        details,
        has_languages,
        is_series,
        streams_count,
        theme,
        modal_active,
    );

    let mut available_selector_panes = Vec::new();
    if has_languages {
        available_selector_panes.push(crate::tui::state::DetailsPane::Languages);
    }
    if is_series {
        available_selector_panes.push(crate::tui::state::DetailsPane::Seasons);
        available_selector_panes.push(crate::tui::state::DetailsPane::Episodes);
    }

    let visible_selector_panes =
        visible_selector_panes(&available_selector_panes, state.details_pane, area.width);

    let selector_height = if visible_selector_panes.is_empty() {
        0
    } else {
        let episode_count = state
            .available_episode_numbers
            .get(state.season_list_state.selected().unwrap_or(0))
            .map_or(0, Vec::len);
        let language_count = details.dubs.len();
        let max_visible_items = visible_selector_panes
            .iter()
            .map(|pane| match pane {
                crate::tui::state::DetailsPane::Languages => language_count,
                crate::tui::state::DetailsPane::Seasons => state.available_seasons.len(),
                crate::tui::state::DetailsPane::Episodes => episode_count,
                crate::tui::state::DetailsPane::Streams => 0,
            })
            .max()
            .unwrap_or(0);
        let max_rows = (bottom_area.height / 3).clamp(4, 10) as usize;
        (max_visible_items.min(max_rows) as u16) + 2
    };

    let addon_bar_shown = addon_filter_bar_visible(state);
    let streams_height_cap = if state.has_streams_settled && streams_count > 0 {
        let overhead = if addon_bar_shown { 4 } else { 3 };
        let min_rows = if addon_bar_shown && state.visible_resources().is_empty() {
            streams_count.max(2)
        } else {
            streams_count
        };
        let capped = (min_rows as u16 + overhead)
            .min(bottom_area.height.saturating_sub(selector_height));
        Constraint::Length(capped)
    } else {
        Constraint::Min(3)
    };

    let lower_chunks = Layout::vertical([Constraint::Length(selector_height), streams_height_cap])
        .split(bottom_area);
    let selector_area = lower_chunks[0];
    let streams_area = lower_chunks[1];

    let selector_chunks = if visible_selector_panes.is_empty() {
        Vec::new()
    } else {
        Layout::horizontal(selector_pane_constraints(
            &visible_selector_panes,
            selector_area.width,
        ))
        .split(selector_area)
        .to_vec()
    };

    let mut lang_area = None;
    let mut seasons_area = None;
    let mut eps_area = None;
    for (pane, pane_area) in visible_selector_panes
        .iter()
        .copied()
        .zip(selector_chunks.iter().copied())
    {
        match pane {
            crate::tui::state::DetailsPane::Languages => lang_area = Some(pane_area),
            crate::tui::state::DetailsPane::Seasons => seasons_area = Some(pane_area),
            crate::tui::state::DetailsPane::Episodes => eps_area = Some(pane_area),
            crate::tui::state::DetailsPane::Streams => {}
        }
    }

    if has_languages {
        use ratatui::widgets::{List, ListItem};
        let language_focused =
            !modal_active && state.details_pane == crate::tui::state::DetailsPane::Languages;
        let selected_lang = state.language_list_state.selected();
        let mut lang_items = Vec::new();
        for (i, dub) in details.dubs.iter().enumerate() {
            let name = clean_language_name(&dub.language);
            let is_selected = Some(i) == selected_lang;
            let item_style = if modal_active {
                theme.muted
            } else if is_selected && language_focused {
                crate::tui::overlay::selection_style(theme, state.basic_terminal)
            } else if is_selected {
                theme.subtext1.add_modifier(Modifier::BOLD)
            } else {
                theme.text
            };
            lang_items.push(ListItem::new(name).style(item_style));
        }
        let language_count = lang_items.len();

        let (lang_border, lang_title_style, _lang_highlight_style, _lang_highlight_symbol) =
            pane_styles(language_focused, modal_active, state.basic_terminal, theme);
        let lang_list = List::new(lang_items).block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(crate::tui::overlay::focus_border_type(language_focused, state.basic_terminal))
                .title(pane_title(
                    "Audio",
                    language_count,
                    crate::tui::state::DetailsPane::Languages,
                    language_focused,
                    state,
                    lang_area.map_or(0, |a| a.width),
                    modal_active,
                ))
                .title_style(lang_title_style)
                .border_style(lang_border)
                .padding(ratatui::widgets::Padding::horizontal(1)),
        );

        if let Some(area) = lang_area {
            frame.render_stateful_widget(lang_list, area, &mut state.language_list_state);
            render_scroll_indicator(
                frame,
                area,
                language_count,
                state.language_list_state.selected().unwrap_or(0),
                theme,
                state.basic_terminal,
                modal_active,
            );
        }
    }

    if is_series {
        use ratatui::widgets::{List, ListItem};
        let seasons_focused =
            !modal_active && state.details_pane == crate::tui::state::DetailsPane::Seasons;
        let selected_season = state.season_list_state.selected();
        let seasons_items: Vec<ListItem> = state
            .available_seasons
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let is_selected = Some(i) == selected_season;
                let item_style = if modal_active {
                    theme.muted
                } else if is_selected && seasons_focused {
                    crate::tui::overlay::selection_style(theme, state.basic_terminal)
                } else if is_selected {
                    theme.subtext1.add_modifier(Modifier::BOLD)
                } else {
                    theme.text
                };
                ListItem::new(format!("Season {}", s.number)).style(item_style)
            })
            .collect();
        let (
            seasons_border,
            seasons_title_style,
            _seasons_highlight_style,
            _seasons_highlight_symbol,
        ) = pane_styles(seasons_focused, modal_active, state.basic_terminal, theme);
        let seasons_list = List::new(seasons_items).block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(crate::tui::overlay::focus_border_type(seasons_focused, state.basic_terminal))
                .title(pane_title(
                    "Seasons",
                    state.available_seasons.len(),
                    crate::tui::state::DetailsPane::Seasons,
                    seasons_focused,
                    state,
                    seasons_area.map_or(0, |a| a.width),
                    modal_active,
                ))
                .title_style(seasons_title_style)
                .border_style(seasons_border)
                .padding(ratatui::widgets::Padding::horizontal(1)),
        );

        if let Some(area) = seasons_area {
            frame.render_stateful_widget(seasons_list, area, &mut state.season_list_state);
            render_scroll_indicator(
                frame,
                area,
                state.available_seasons.len(),
                state.season_list_state.selected().unwrap_or(0),
                theme,
                state.basic_terminal,
                modal_active,
            );
        }

        let episodes_focused =
            !modal_active && state.details_pane == crate::tui::state::DetailsPane::Episodes;
        let (eps_border, eps_title_style, _eps_highlight_style, _eps_highlight_symbol) =
            pane_styles(episodes_focused, modal_active, state.basic_terminal, theme);
        let selected_ep = state.episode_list_state.selected();

        let ep_items: Vec<ListItem> = if let Some(ep_numbers) = state
            .available_episode_numbers
            .get(state.season_list_state.selected().unwrap_or(0))
        {
            let season_idx = state.season_list_state.selected().unwrap_or(0);
            let se_num = state
                .available_seasons
                .get(season_idx)
                .map(|s| s.number)
                .unwrap_or(1);
            let subject_id = state.active_subject_id.as_deref().unwrap_or("");
            let provider = state.provider_for_subject(subject_id).cache_key();

            let check_sym = if state.basic_terminal { "[x] " } else { "✓ " };
            let play_sym = if state.basic_terminal { "[>] " } else { "▶ " };
            let unwatched_sym = if state.basic_terminal { "    " } else { "  " };
            let ep_max_w = eps_area.map_or(40, |a| a.width.saturating_sub(6)) as usize;
            ep_numbers
                .iter()
                .enumerate()
                .map(|(i, &ep)| {
                    let is_selected = Some(i) == selected_ep;
                    let ep_title_opt = details
                        .seasons
                        .iter()
                        .find(|s| s.number == se_num)
                        .and_then(|s| s.episodes.iter().find(|e| e.number == ep))
                        .and_then(|e| e.title.as_deref())
                        .filter(|t| {
                            let trim = t.trim();
                            !trim.is_empty()
                                && !trim.eq_ignore_ascii_case(&format!("Episode {ep}"))
                                && !trim.eq_ignore_ascii_case(&format!("EP {ep}"))
                        });
                    let sym = if let Some(hist) =
                        state
                            .history
                            .get_item(provider, subject_id, se_num, ep, Some(title))
                    {
                        if hist.completed {
                            check_sym
                        } else if hist.is_in_progress() {
                            play_sym
                        } else {
                            unwatched_sym
                        }
                    } else if state.history.is_watched(provider, subject_id, se_num, ep) {
                        check_sym
                    } else {
                        unwatched_sym
                    };
                    let progress_info = state
                        .history
                        .get_item(provider, subject_id, se_num, ep, Some(title))
                        .filter(|h| !h.completed && h.is_in_progress())
                        .map(
                            |h| match (h.progress_percentage(), h.formatted_remaining()) {
                                (Some(p), Some(r)) => format!(" ({:.0}% · {r})", p),
                                (Some(p), None) => format!(" ({:.0}%)", p),
                                (None, Some(r)) => format!(" ({r})"),
                                (None, None) => String::new(),
                            },
                        )
                        .unwrap_or_default();
                    let sym_w = crate::tui::text::width(sym);
                    let prog_w = crate::tui::text::width(&progress_info);
                    let title_budget = ep_max_w.saturating_sub(sym_w + prog_w).max(8);
                    let ep_base = if let Some(t) = ep_title_opt {
                        let candidate = format!("Episode {ep:02} · {t}");
                        crate::tui::text::truncate_width(&candidate, title_budget).into_owned()
                    } else {
                        format!("Episode {ep:02}")
                    };
                    let item_style = if modal_active {
                        theme.muted
                    } else if is_selected && episodes_focused {
                        crate::tui::overlay::selection_style(theme, state.basic_terminal)
                    } else if is_selected {
                        theme.subtext1.add_modifier(Modifier::BOLD)
                    } else if let Some(hist) =
                        state
                            .history
                            .get_item(provider, subject_id, se_num, ep, Some(title))
                    {
                        if hist.completed {
                            theme.text_dim
                        } else if hist.is_in_progress() {
                            theme.accent
                        } else {
                            theme.text
                        }
                    } else if state.history.is_watched(provider, subject_id, se_num, ep) {
                        theme.text_dim
                    } else {
                        theme.text
                    };
                    ListItem::new(format!("{sym}{ep_base}{progress_info}")).style(item_style)
                })
                .collect()
        } else {
            vec![]
        };
        let episode_count = ep_items.len();

        let eps_list = List::new(ep_items).block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(crate::tui::overlay::focus_border_type(episodes_focused, state.basic_terminal))
                .title(pane_title(
                    "Episodes",
                    episode_count,
                    crate::tui::state::DetailsPane::Episodes,
                    episodes_focused,
                    state,
                    eps_area.map_or(0, |a| a.width),
                    modal_active,
                ))
                .title_style(eps_title_style)
                .border_style(eps_border)
                .padding(ratatui::widgets::Padding::horizontal(1)),
        );
        if let Some(area) = eps_area {
            frame.render_stateful_widget(eps_list, area, &mut state.episode_list_state);
            let episode_count = state
                .available_episode_numbers
                .get(state.season_list_state.selected().unwrap_or(0))
                .map_or(0, Vec::len);
            render_scroll_indicator(
                frame,
                area,
                episode_count,
                state.episode_list_state.selected().unwrap_or(0),
                theme,
                state.basic_terminal,
                modal_active,
            );
        }
    }

    let streams_focused =
        !modal_active && state.details_pane == crate::tui::state::DetailsPane::Streams;
    let (streams_border, streams_title_style, streams_highlight_style, streams_highlight_symbol) =
        pane_styles(streams_focused, modal_active, state.basic_terminal, theme);

    let list = state.visible_resources();
    let visible_count = list.len();
    let show_addon_bar = addon_filter_bar_visible(state) && streams_area.height >= 4;

    let badge_suffix = if state.stream_badge_filter != crate::tui::state::StreamBadgeFilter::All {
        format!(" [{}]", state.stream_badge_filter.label())
    } else {
        String::new()
    };
    let streams_title = if visible_count > 0 {
        let selected = state
            .resource_list_state
            .selected()
            .unwrap_or(0)
            .min(visible_count.saturating_sub(1));
        let marker = if streams_focused && !modal_active {
            focus_title_marker(state.basic_terminal)
        } else {
            ""
        };
        let avail = streams_area.width.saturating_sub(4) as usize;
        let title_full = if visible_count > 1 {
            format!(
                " {marker}STREAM SELECTOR — {visible_count} SOURCES AVAILABLE{badge_suffix} · {}/{} ",
                selected + 1,
                visible_count
            )
        } else {
            format!(" {marker}STREAM SELECTOR — 1 SOURCE AVAILABLE{badge_suffix} ")
        };
        if avail > 0 && crate::tui::text::width(&title_full) > avail {
            let title_medium = format!(" {marker}Streams ({visible_count}){badge_suffix} ");
            if crate::tui::text::width(&title_medium) <= avail {
                title_medium
            } else {
                format!(" {marker}Streams{badge_suffix} ")
            }
        } else {
            title_full
        }
    } else if streams_focused && !modal_active {
        format!(
            " {}Streams{badge_suffix} ",
            focus_title_marker(state.basic_terminal)
        )
    } else {
        format!(" Streams{badge_suffix} ")
    };
    let streams_block = Block::default()
        .borders(Borders::ALL)
        .border_type(crate::tui::overlay::focus_border_type(streams_focused, state.basic_terminal))
        .title(ratatui::text::Line::from(streams_title).alignment(Alignment::Left))
        .title_style(streams_title_style)
        .border_style(streams_border)
        .padding(ratatui::widgets::Padding::horizontal(1));

    if !list.is_empty() {
        let selected_idx = state.resource_list_state.selected();

        use ratatui::widgets::{Cell, Row, Table};

        let show_release_col = streams_area.width >= 95;

        let header_style = if modal_active {
            theme.muted
        } else {
            theme.subtext1.add_modifier(Modifier::BOLD)
        };

        let (header_cells, widths): (Vec<Cell<'static>>, Vec<Constraint>) = if show_release_col {
            (
                vec![
                    Cell::from("RES"),
                    Cell::from("CODEC"),
                    Cell::from("FORMAT"),
                    Cell::from("LANG"),
                    Cell::from("SIZE"),
                    Cell::from("RELEASE"),
                ],
                vec![
                    Constraint::Length(7),
                    Constraint::Length(7),
                    Constraint::Length(12),
                    Constraint::Length(10),
                    Constraint::Length(8),
                    Constraint::Min(16),
                ],
            )
        } else {
            (
                vec![
                    Cell::from("RES"),
                    Cell::from("CODEC"),
                    Cell::from("FORMAT"),
                    Cell::from("LANG"),
                    Cell::from("SIZE"),
                ],
                vec![
                    Constraint::Length(7),
                    Constraint::Length(7),
                    Constraint::Length(12),
                    Constraint::Min(8),
                    Constraint::Length(8),
                ],
            )
        };

        let inner_preview_h = streams_area.height.saturating_sub(2);
        let header_gap = if inner_preview_h >= 12 { 1 } else { 0 };
        let header = Row::new(header_cells)
            .style(header_style)
            .bottom_margin(header_gap);

        let moviebox_dub_lang = details
            .dubs
            .get(state.language_list_state.selected().unwrap_or(0))
            .map(|d| d.language.clone());

        let resolve_source_label = |file: &crate::providers::models::Release| -> String {
            let source_label = state
                .addon_stream_filter
                .as_deref()
                .and_then(|addon_name| {
                    file.mirrors
                        .iter()
                        .find(|m| {
                            crate::providers::addons::mirror_matches_addon(&m.label, addon_name)
                        })
                        .map(|m| m.label.as_str())
                })
                .unwrap_or_else(|| file.source_label());
            let clean_source = crate::tui::text::clean_stream_text(source_label);
            let is_redundant_source = {
                let l = clean_source.to_ascii_lowercase();
                let parts: Vec<&str> = l
                    .split(|c: char| c == '-' || c.is_whitespace())
                    .filter(|p| !p.is_empty())
                    .collect();
                !parts.is_empty()
                    && parts.iter().all(|p| {
                        matches!(
                            *p,
                            "multi"
                                | "res"
                                | "hevc"
                                | "h264"
                                | "x265"
                                | "x264"
                                | "1080p"
                                | "720p"
                                | "480p"
                                | "360p"
                                | "4k"
                                | "direct"
                        )
                    })
            };
            if !clean_source.is_empty() && !is_redundant_source {
                clean_source
            } else {
                match file.provider {
                    crate::providers::models::ProviderKind::MovieBox => "MovieBox CDN".to_string(),
                    crate::providers::models::ProviderKind::FourKHdHub => "4KHDHub".to_string(),
                    crate::providers::models::ProviderKind::BdixCircleFtp => {
                        "CircleFTP".to_string()
                    }
                    crate::providers::models::ProviderKind::BdixDhakaFlix => {
                        "DhakaFlix".to_string()
                    }
                    crate::providers::models::ProviderKind::Addons => "Addon".to_string(),
                    crate::providers::models::ProviderKind::Dramachi => "Dramachi CDN".to_string(),
                    crate::providers::models::ProviderKind::MxPlayer => "MX Player CDN".to_string(),
                    crate::providers::models::ProviderKind::AniFam => "AniFam".to_string(),
                }
            }
        };

        let table_rows: Vec<Row> = list
            .iter()
            .enumerate()
            .map(|(i, file)| {
                let resolution = file.resolution_i64();
                let codec = file.codec.as_deref().unwrap_or("None");

                let size_formatted = file
                    .size_bytes
                    .map(|s| crate::tui::text::format_file_size(s as f64))
                    .unwrap_or_else(|| "--".to_string());

                let is_selected = Some(i) == selected_idx;

                let row_style = if modal_active {
                    theme.muted
                } else if is_selected {
                    selection_style(streams_focused, state.basic_terminal, theme)
                } else {
                    metadata_style(theme)
                };
                let primary_style = if modal_active {
                    theme.muted
                } else if is_selected {
                    with_selection_surface(theme.text, state.basic_terminal, theme)
                        .add_modifier(Modifier::BOLD)
                } else {
                    theme.text
                };
                let secondary_style = if modal_active {
                    theme.muted
                } else if is_selected {
                    with_selection_surface(metadata_style(theme), state.basic_terminal, theme)
                } else {
                    metadata_style(theme)
                };

                let res_badge = resolution_badge_spans(
                    resolution,
                    theme,
                    state.basic_terminal,
                    modal_active,
                    is_selected && streams_focused,
                );

                let codec_str = codec.to_uppercase();
                let tags = extract_media_tags(&file.filename, &codec_str);
                let codec_display = tags
                    .codec
                    .map(str::to_string)
                    .or_else(|| {
                        if codec != "None" && !codec.is_empty() {
                            Some(codec_str.clone())
                        } else {
                            None
                        }
                    })
                    .unwrap_or_else(|| "-".to_string());
                let format_display = tags.source.unwrap_or("-").to_string();
                let lang_display = file
                    .language
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .or_else(|| {
                        crate::providers::fourkhdhub::parser::detect_language(&file.filename)
                    })
                    .or_else(|| {
                        if file.provider == crate::providers::models::ProviderKind::MovieBox {
                            moviebox_dub_lang.clone()
                        } else {
                            None
                        }
                    })
                    .unwrap_or_else(|| "-".to_string());

                let codec_cell = if modal_active || state.basic_terminal || codec_display == "-" {
                    Cell::from(Span::styled(codec_display, primary_style))
                } else {
                    let c_bg = if codec_display.contains("HEVC") || codec_display.contains("265") {
                        Color::Rgb(109, 40, 217)
                    } else {
                        Color::Rgb(76, 29, 149)
                    };
                    Cell::from(Span::styled(
                        format!(" {codec_display} "),
                        Style::default()
                            .bg(c_bg)
                            .fg(Color::Rgb(255, 255, 255))
                            .add_modifier(Modifier::BOLD),
                    ))
                };
                let format_cell = if modal_active || state.basic_terminal || format_display == "-" {
                    Cell::from(Span::styled(format_display, primary_style))
                } else {
                    Cell::from(Span::styled(
                        format!(" {format_display} "),
                        Style::default()
                            .bg(Color::Rgb(29, 78, 216))
                            .fg(Color::Rgb(255, 255, 255))
                            .add_modifier(Modifier::BOLD),
                    ))
                };
                let lang_cell = if modal_active || state.basic_terminal || lang_display == "-" {
                    Cell::from(Span::styled(lang_display, secondary_style))
                } else {
                    Cell::from(Span::styled(
                        format!(" {lang_display} "),
                        Style::default()
                            .bg(Color::Rgb(39, 39, 42))
                            .fg(Color::Rgb(228, 228, 231))
                            .add_modifier(Modifier::BOLD),
                    ))
                };
                let mut cells = vec![
                    Cell::from(ratatui::text::Line::from(res_badge)),
                    codec_cell,
                    format_cell,
                    lang_cell,
                    Cell::from(Span::styled(size_formatted, primary_style)),
                ];
                if show_release_col {
                    let clean_name = crate::tui::text::clean_stream_text(&file.filename);
                    let display_name = if clean_name.is_empty() {
                        resolve_source_label(file)
                    } else {
                        clean_name
                    };
                    cells.push(Cell::from(Span::styled(display_name, secondary_style)));
                }

                Row::new(cells).style(row_style)
            })
            .collect();

        let selected_detail_paragraph = selected_idx.and_then(|idx| list.get(idx)).map(|file| {
            let nuvio_badges = extract_nuvio_badges(file);
            let badge_spans =
                render_nuvio_badge_bar(&nuvio_badges, theme, state.basic_terminal, modal_active);
            let upload_by = resolve_source_label(file);
            let full_name = crate::tui::text::clean_stream_text(&file.filename);
            let name_display = if full_name.is_empty() {
                file.filename.clone()
            } else {
                full_name
            };
            let detail_style = if modal_active {
                theme.muted
            } else {
                theme.subtext1
            };
            let tag_style = if modal_active {
                theme.muted
            } else {
                theme.teal
            };
            let framed_card = inner_preview_h >= 10 && !state.basic_terminal;
            let mut lines = Vec::with_capacity(2);
            if !badge_spans.is_empty() {
                let mut badge_line = Vec::with_capacity(badge_spans.len() + 1);
                if framed_card {
                    badge_line.push(Span::raw(" "));
                }
                badge_line.extend(badge_spans);
                lines.push(Line::from(badge_line));
            }
            let mut source_line = Vec::with_capacity(3);
            if framed_card {
                source_line.push(Span::raw(" "));
            }
            source_line.push(Span::styled(format!("[{upload_by}] "), tag_style));
            source_line.push(Span::styled(name_display, detail_style));
            lines.push(Line::from(source_line));

            let para = Paragraph::new(lines).wrap(Wrap { trim: true });
            if framed_card {
                let card_border = if modal_active {
                    theme.muted
                } else {
                    theme.surface1
                };
                para.block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_type(ratatui::widgets::BorderType::Rounded)
                        .border_style(card_border),
                )
            } else {
                para
            }
        });

        let inner = streams_block.inner(streams_area);
        frame.render_widget(streams_block, streams_area);

        let show_addon_gap = show_addon_bar && inner.height >= 13;
        let framed_detail_card =
            selected_detail_paragraph.is_some() && inner.height >= 10 && !state.basic_terminal;
        let show_detail_strip = selected_detail_paragraph.is_some() && inner.height >= 7;

        let mut vertical_constraints = Vec::new();
        if show_addon_bar {
            vertical_constraints.push(Constraint::Length(1));
        }
        if show_addon_gap {
            vertical_constraints.push(Constraint::Length(1));
        }
        vertical_constraints.push(Constraint::Min(3));
        if show_detail_strip {
            let strip_height = if framed_detail_card {
                4
            } else if inner.height >= 9 {
                3
            } else {
                2
            };
            vertical_constraints.push(Constraint::Length(strip_height));
        }

        let inner_chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints(vertical_constraints)
            .split(inner);

        let mut chunk_idx = 0;
        if show_addon_bar {
            let (_, filter_line) =
                layout_addon_filter_pills(state, inner_chunks[chunk_idx], theme, modal_active);
            frame.render_widget(Paragraph::new(filter_line), inner_chunks[chunk_idx]);
            chunk_idx += 1;
            if show_addon_gap {
                chunk_idx += 1;
            }
        }

        let col_gap = if inner.width >= 72 { 2 } else { 1 };
        let streams_table = Table::new(table_rows, widths)
            .header(header)
            .column_spacing(col_gap)
            .row_highlight_style(streams_highlight_style)
            .highlight_symbol(
                if modal_active && state.details_pane == crate::tui::state::DetailsPane::Streams {
                    "  "
                } else {
                    streams_highlight_symbol
                },
            );
        frame.render_stateful_widget(
            streams_table,
            inner_chunks[chunk_idx],
            &mut state.resource_list_state,
        );
        chunk_idx += 1;

        if show_detail_strip && let Some(detail_para) = selected_detail_paragraph {
            frame.render_widget(detail_para, inner_chunks[chunk_idx]);
        }

        render_scroll_indicator(
            frame,
            streams_area,
            visible_count,
            selected_idx.unwrap_or(0),
            theme,
            state.basic_terminal,
            modal_active,
        );
    } else {
        let has_multiple_dubs = details.has_languages();
        let provider_label = state.current_subject_provider().label();

        let waiting_for_language = has_multiple_dubs && !state.language_chosen;
        let has_error = state.stream_error.is_some();

        let is_loading_streams = state.is_fetching_streams
            || state.is_loading
            || state.pending_episode_fetch.is_some()
            || !state.has_streams_settled;

        let active_addon_empty_msg = state.addon_stream_filter.as_deref().map(|addon_name| {
            let status = state
                .addon_filter_tabs()
                .into_iter()
                .find(|t| t.name.eq_ignore_ascii_case(addon_name));
            match status.map(|s| s.state) {
                Some(crate::providers::addons::AddonStreamState::Loading) => {
                    format!("Still fetching streams from {addon_name}...")
                }
                Some(crate::providers::addons::AddonStreamState::Failed(reason)) => {
                    format!("{addon_name} failed: {reason}  (Press [ or ] to switch, 0 for All)")
                }
                Some(crate::providers::addons::AddonStreamState::Blocked) => {
                    format!("{addon_name} returned no playable streams.  (Press [ or ] to switch, 0 for All)")
                }
                _ => {
                    format!("No streams from {addon_name}.  (Press [ or ] to switch, 0 for All)")
                }
            }
        });

        let active_badge_empty_msg = (state.stream_badge_filter
            != crate::tui::state::StreamBadgeFilter::All
            && !state.selected_resources.is_empty())
        .then(|| {
            format!(
                "No streams match badge filter [{}].  (Press b to cycle, 0 for All)",
                state.stream_badge_filter.label()
            )
        });

        let msg = if let Some(badge_msg) = active_badge_empty_msg {
            badge_msg
        } else if let Some(filtered_msg) = active_addon_empty_msg {
            filtered_msg
        } else if waiting_for_language {
            "Choose an audio track to load streams.".to_string()
        } else if let Some(error) = &state.stream_error {
            if error.contains("No stream sources") || error.contains("No streams available") {
                format!("No streams available on {provider_label}.")
            } else if let Some(stripped) =
                error.strip_prefix("Provider is temporarily unavailable: ")
            {
                stripped.trim_end_matches('.').to_string()
            } else {
                error.trim_end_matches('.').to_string()
            }
        } else if is_loading_streams {
            let spinner = stream_loading_spinner(state.tick_count, state.basic_terminal);
            if state.basic_terminal {
                format!("Loading streams {spinner}")
            } else {
                format!("{spinner}  Loading streams...")
            }
        } else if state.has_streams_settled && state.selected_resources.is_empty() {
            format!("No stream sources found on {provider_label}.")
        } else {
            let spinner = stream_loading_spinner(state.tick_count, state.basic_terminal);
            if state.basic_terminal {
                format!("Loading streams {spinner}")
            } else {
                format!("{spinner}  Loading streams...")
            }
        };

        let style = if modal_active {
            theme.muted
        } else if has_error {
            theme.error
        } else if waiting_for_language {
            theme.text_dim
        } else if is_loading_streams {
            theme.lavender
        } else {
            theme.text_dim
        };
        if show_addon_bar {
            let inner = streams_block.inner(streams_area);
            frame.render_widget(streams_block.clone(), streams_area);
            let inner_chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Length(1), Constraint::Min(1)])
                .split(inner);
            let (_, filter_line) =
                layout_addon_filter_pills(state, inner_chunks[0], theme, modal_active);
            frame.render_widget(Paragraph::new(filter_line), inner_chunks[0]);

            let pad = "\n".repeat((inner_chunks[1].height.saturating_sub(1) / 2) as usize);
            let p = Paragraph::new(format!("{}{}", pad, msg))
                .style(style)
                .alignment(Alignment::Center)
                .wrap(Wrap { trim: true });
            frame.render_widget(p, inner_chunks[1]);
        } else {
            let inner = streams_block.inner(streams_area);
            let pad = "\n".repeat((inner.height.saturating_sub(1) / 2) as usize);
            let p = Paragraph::new(format!("{}{}", pad, msg))
                .style(style)
                .alignment(Alignment::Center)
                .wrap(Wrap { trim: true })
                .block(streams_block.clone());
            frame.render_widget(p, streams_area);
        }
    }

    let (mut primary_footer, secondary_footer) =
        details_footer(state, theme, area.width, modal_active);
    let footer_p = if area.width >= DETAILS_FOOTER_SPLIT_THRESHOLD {
        primary_footer.extend(secondary_footer);
        Paragraph::new(Line::from(primary_footer))
    } else {
        if let Some(last) = primary_footer.last_mut() {
            *last = Span::raw("");
        }
        Paragraph::new(vec![
            Line::from(primary_footer),
            Line::from(secondary_footer),
        ])
    }
    .alignment(Alignment::Center);
    frame.render_widget(footer_p, footer_area);

    if state.show_overview_modal {
        crate::tui::overlay::overview_modal(
            frame,
            area,
            &state.overview_modal_title,
            &state.overview_modal_content,
            state.overview_modal_scroll,
            theme,
            state.basic_terminal,
        );
    }
}

include!("widgets.rs");

#[cfg(test)]
mod tests;
