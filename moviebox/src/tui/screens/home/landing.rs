pub fn landing_split(
    area: Rect,
    tv_mode: bool,
    basic_terminal: bool,
    favorites_visible: bool,
) -> (HomeLayoutTier, LandingRows) {
    let tier = HomeLayoutTier::for_width(area.width);
    let compact_logo = tier.is_compact() || (tv_mode && area.width < 80);
    let effective_basic = basic_terminal || compact_logo;
    let logo_height = if effective_basic { 2 } else { 6 };
    let logo_width = if effective_basic {
        if tv_mode { 33 } else { 31 }
    } else if tv_mode {
        75
    } else {
        73
    };
    let top_pad = if area.height < 24 { 1 } else { 2 };
    let header_gap = if area.height < 24 { 1 } else { 2 };
    let favorites_gap = if favorites_visible { 1 } else { 0 };
    let rects = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(top_pad),
            Constraint::Length(logo_height),
            Constraint::Length(1),
            Constraint::Length(header_gap),
            Constraint::Length(3),
            Constraint::Length(favorites_gap),
            Constraint::Min(0),
            Constraint::Length(1),
        ])
        .split(area);
    (
        tier,
        LandingRows {
            rects,
            logo: 1,
            version: 2,
            search: 4,
            favorites: 6,
            mode_row: 7,
            logo_width,
        },
    )
}

pub fn search_deck_width(area: Rect, state: &AppState, landing: bool) -> u16 {
    let tier = HomeLayoutTier::for_width(area.width);
    if landing {
        let target_width = if state.is_tv_mode {
            match tier {
                HomeLayoutTier::Compact => 44,
                HomeLayoutTier::Normal | HomeLayoutTier::Wide => 48,
            }
        } else {
            match tier {
                HomeLayoutTier::Compact => 54,
                HomeLayoutTier::Normal | HomeLayoutTier::Wide => 64,
            }
        };
        target_width.min(area.width.saturating_sub(4)).max(24)
    } else {
        let target_width = match tier {
            HomeLayoutTier::Compact => 64,
            HomeLayoutTier::Normal => 84,
            HomeLayoutTier::Wide => 104,
        };
        target_width.min(area.width.saturating_sub(4)).max(30)
    }
}

fn render_search_state(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    theme: &Theme,
    view: SearchViewState,
) {
    if area.height < 3 || area.width < 20 {
        return;
    }

    let query = crate::tui::text::truncate_width(
        &state.search_query,
        area.width.min(64).saturating_sub(10) as usize,
    );

    let ctrl_p = crate::tui::text::CTRL_P_STR;
    let bullet = if state.basic_terminal {
        " - "
    } else {
        "  •  "
    };

    let modal_active = state.has_active_modal();
    let mut lines: Vec<Line> = Vec::new();

    match view {
        SearchViewState::Loading => {
            if state.basic_terminal {
                let dots = match (state.tick_count / 4) % 3 {
                    0 => ".",
                    1 => "..",
                    _ => "...",
                };
                let text = if let Some(preset) = state.active_browse_preset {
                    format!("Loading {}{dots}", preset.label())
                } else if let Some(catalog) = &state.active_addon_catalog {
                    format!("Loading {}{dots}", catalog.label)
                } else if state.is_homepage_mode {
                    format!("Loading discover{dots}")
                } else if !state.search_query.trim().is_empty() {
                    format!("Searching for “{query}”{dots}")
                } else {
                    format!("Loading{dots}")
                };
                lines.push(Line::from(vec![Span::styled(
                    text,
                    if modal_active {
                        theme.muted
                    } else {
                        theme.lavender
                    },
                )]));
            } else {
                let spinner =
                    crate::tui::widgets::loading_spinner(state.tick_count, state.basic_terminal);
                let text = if let Some(preset) = state.active_browse_preset {
                    format!("Loading {}", preset.label())
                } else if let Some(catalog) = &state.active_addon_catalog {
                    format!("Loading {}", catalog.label)
                } else if state.is_homepage_mode {
                    "Loading discover".to_string()
                } else if !state.search_query.trim().is_empty() {
                    format!("Searching for “{query}”")
                } else {
                    "Loading".to_string()
                };

                lines.push(Line::from(vec![
                    Span::styled(
                        format!("{spinner} "),
                        if modal_active {
                            theme.muted
                        } else {
                            theme.accent.add_modifier(Modifier::BOLD)
                        },
                    ),
                    Span::raw(" "),
                    Span::styled(
                        text,
                        if modal_active {
                            theme.muted
                        } else {
                            theme.subtext1.add_modifier(Modifier::BOLD)
                        },
                    ),
                ]));
            }
        }
        SearchViewState::NoResults => {
            let provider_label = state.active_provider.label();
            let next_provider = state.next_provider();
            let msg = if let Some(preset) = state.active_browse_preset {
                format!("No items found for {}", preset.label())
            } else if let Some(catalog) = &state.active_addon_catalog {
                format!("No items found for {}", catalog.label)
            } else if state.search_query.trim().eq_ignore_ascii_case("/history") {
                "No watch history found".to_string()
            } else if state.search_query.trim().eq_ignore_ascii_case("/favorites") {
                "No favorites saved yet".to_string()
            } else if state.is_tv_mode && !state.search_query.trim().is_empty() {
                format!("No TV channels found matching “{query}”")
            } else if !state.search_query.trim().is_empty() {
                format!("No results for “{query}” on {provider_label}")
            } else {
                "No results found".to_string()
            };
            lines.push(Line::from(vec![Span::styled(
                msg,
                if modal_active {
                    theme.muted
                } else {
                    theme.text.add_modifier(Modifier::BOLD)
                },
            )]));
            lines.push(Line::from(""));

            let is_compact_btn = area.width < 56;
            let sep = if is_compact_btn { "  " } else { "        " };
            let is_history_or_fav = state.search_query.trim().eq_ignore_ascii_case("/history")
                || state.search_query.trim().eq_ignore_ascii_case("/favorites");
            let sub_s = if modal_active {
                theme.muted
            } else {
                theme.subtext1
            };
            let key_s = if modal_active {
                theme.muted
            } else {
                theme.shortcut
            };
            let pills = if is_history_or_fav {
                vec![]
            } else if state.is_tv_mode {
                let btn_label = if is_compact_btn {
                    "[ Clear ("
                } else {
                    "[ Clear Search ("
                };
                vec![
                    Span::styled(btn_label, sub_s),
                    Span::styled("c", key_s),
                    Span::styled(") ]", sub_s),
                ]
            } else {
                let btn2_label = if is_compact_btn {
                    "[ Clear ("
                } else {
                    "[ Clear Search ("
                };
                let btn1_label = if is_compact_btn {
                    "[ Try Provider (".to_string()
                } else {
                    format!("[ Try on {} (", next_provider.label())
                };
                vec![
                    Span::styled(btn1_label, sub_s),
                    Span::styled(ctrl_p, key_s),
                    Span::styled(") ]", sub_s),
                    Span::raw(sep),
                    Span::styled(btn2_label, sub_s),
                    Span::styled("c", key_s),
                    Span::styled(") ]", sub_s),
                ]
            };

            if !pills.is_empty() {
                lines.push(Line::from(pills));
            }
        }
        SearchViewState::Error => {
            let symbol = if state.basic_terminal { "!" } else { "×" };
            let err_text = state.search_error.as_deref().unwrap_or_else(|| {
                if !state.status_message.is_empty() {
                    &state.status_message
                } else {
                    "Search request failed"
                }
            });
            let wrap_width = area.width.min(72).saturating_sub(8).max(10) as usize;
            let wrapped_err_lines = crate::tui::text::wrap_text(err_text, wrap_width);

            let err_s = if modal_active {
                theme.muted
            } else {
                theme.error
            };
            let err_bold_s = if modal_active {
                theme.muted
            } else {
                theme.error.add_modifier(Modifier::BOLD)
            };
            let sub_s = if modal_active {
                theme.muted
            } else {
                theme.subtext1
            };
            let dim_s = if modal_active {
                theme.muted
            } else {
                theme.text_dim
            };
            let key_s = if modal_active {
                theme.muted
            } else {
                theme.shortcut
            };
            lines.push(Line::from(vec![
                Span::styled(format!("{symbol} "), err_s),
                Span::styled("Search Request Error", err_bold_s),
            ]));
            if !wrapped_err_lines.is_empty() {
                for eline in wrapped_err_lines {
                    lines.push(Line::from(vec![Span::styled(eline, sub_s)]));
                }
            } else {
                lines.push(Line::from(vec![Span::styled(
                    "Unable to complete search request with the current provider.",
                    sub_s,
                )]));
            }
            lines.push(Line::from(""));
            lines.push(Line::from(vec![
                Span::styled("[", dim_s),
                Span::styled("r", key_s),
                Span::styled("] ", dim_s),
                Span::styled("Retry", sub_s),
                Span::styled(bullet, dim_s),
                Span::styled("[", dim_s),
                Span::styled(ctrl_p, key_s),
                Span::styled("] ", dim_s),
                Span::styled("Switch Provider", sub_s),
                Span::styled(bullet, dim_s),
                Span::styled("[", dim_s),
                Span::styled("Esc", key_s),
                Span::styled("] ", dim_s),
                Span::styled("Back", sub_s),
            ]));
        }
        _ => return,
    };

    let is_boxed = view == SearchViewState::Error;
    let card_height = if is_boxed {
        (lines.len() as u16 + 4).min(area.height)
    } else {
        lines.len() as u16
    };
    let card_y = if is_boxed {
        area.y + area.height.saturating_sub(card_height) / 2
    } else {
        area.y + area.height.saturating_sub(card_height) / 3
    };
    let card = Rect {
        x: area.x,
        y: card_y,
        width: area.width,
        height: card_height,
    };

    if is_boxed && card.height >= 3 {
        let (border_style, title_text, title_style) = if modal_active {
            (theme.muted, " Error ", theme.muted)
        } else {
            (
                theme.error,
                " Error ",
                theme.error.add_modifier(Modifier::BOLD),
            )
        };
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(crate::tui::overlay::border_type(state.basic_terminal))
            .border_style(border_style)
            .title(Line::from(vec![Span::styled(title_text, title_style)]))
            .padding(ratatui::widgets::Padding::new(2, 2, 1, 1));
        frame.render_widget(
            Paragraph::new(lines)
                .block(block)
                .alignment(Alignment::Left),
            card,
        );
    } else {
        frame.render_widget(Paragraph::new(lines).alignment(Alignment::Center), card);
    }
}

pub(crate) fn no_results_button_hitboxes(
    area: Rect,
    next_provider_label: &str,
    ctrl_p: &str,
    is_tv_mode: bool,
) -> (Rect, Rect) {
    let is_compact_btn = area.width < 56;
    if is_tv_mode {
        let btn_w = if is_compact_btn { 13 } else { 20 };
        let start_x = area.x + area.width.saturating_sub(btn_w) / 2;
        let card_y = area.y + area.height.saturating_sub(3) / 3;
        let btn = Rect {
            x: start_x,
            y: card_y + 2,
            width: btn_w,
            height: 1,
        };
        (Rect::default(), btn)
    } else {
        let (btn1_w, btn2_w, sep_w) = if is_compact_btn {
            (18 + ctrl_p.len() as u16, 13, 2)
        } else {
            (
                (14 + next_provider_label.len() + ctrl_p.len()) as u16,
                20,
                8,
            )
        };
        let total_w = btn1_w + sep_w + btn2_w;
        let start_x = area.x + area.width.saturating_sub(total_w) / 2;
        let card_y = area.y + area.height.saturating_sub(3) / 3;
        let btn_y = card_y + 2;

        let btn1 = Rect {
            x: start_x,
            y: btn_y,
            width: btn1_w,
            height: 1,
        };
        let btn2 = Rect {
            x: start_x + btn1_w + sep_w,
            y: btn_y,
            width: btn2_w,
            height: 1,
        };
        (btn1, btn2)
    }
}

pub(crate) fn render_landing_deck(frame: &mut Frame, area: Rect, state: &AppState, theme: &Theme) {
    if area.height < 3 || area.width < 20 {
        return;
    }

    let tab = state.effective_home_deck_tab();
    let has_cw = state.continue_watching_available();
    let has_fav = state.favorites_available() && !state.favorites.items.is_empty();

    if !has_cw && !has_fav {
        return;
    }

    let modal_active = state.has_active_modal();
    let is_focused = state.favorites_focus && !modal_active;

    let cw_items = if has_cw {
        state.continue_watching_items()
    } else {
        Vec::new()
    };
    let fav_items = if has_fav {
        state.favorites_landing_items()
    } else {
        Vec::new()
    };

    let (item_count, total_count) = match tab {
        crate::tui::state::HomeDeckTab::ContinueWatching => {
            let total = state
                .history
                .recent
                .iter()
                .filter(|i| i.is_in_progress())
                .count();
            (cw_items.len(), total)
        }
        crate::tui::state::HomeDeckTab::Favorites => (fav_items.len(), state.favorites.items.len()),
    };

    if item_count == 0 {
        return;
    }

    let overflow = total_count.saturating_sub(item_count);
    let card_width = search_deck_width(area, state, true);
    let row_count = item_count as u16;
    let overflow_row = u16::from(overflow > 0);
    let content_height = (row_count + overflow_row + 2).min(area.height);

    let card_area = Rect {
        x: area.x + area.width.saturating_sub(card_width) / 2,
        y: area.y,
        width: card_width,
        height: content_height,
    };

    let border_style = if modal_active {
        theme.muted
    } else if is_focused {
        theme.border_focus
    } else {
        theme.surface1
    };

    let mut title_spans: Vec<Span> = Vec::new();
    let (active_style, inactive_style, hint_bracket_style, hint_key_style, sep_style) =
        if modal_active {
            (
                theme.muted,
                theme.muted,
                theme.muted,
                theme.muted,
                theme.muted,
            )
        } else {
            (
                if is_focused {
                    theme.title.add_modifier(Modifier::BOLD)
                } else {
                    theme.text.add_modifier(Modifier::BOLD)
                },
                theme.subtext1,
                theme.overlay0,
                theme.shortcut,
                theme.surface1,
            )
        };
    if has_cw && has_fav {
        let sep = if state.basic_terminal { " | " } else { " │ " };
        match tab {
            crate::tui::state::HomeDeckTab::ContinueWatching => {
                title_spans.push(Span::styled(" Resume ", active_style));
                title_spans.push(Span::styled(sep, sep_style));
                title_spans.push(Span::styled("Favorites ", inactive_style));
                title_spans.push(Span::styled("[", hint_bracket_style));
                title_spans.push(Span::styled("Tab", hint_key_style));
                title_spans.push(Span::styled("] ", hint_bracket_style));
            }
            crate::tui::state::HomeDeckTab::Favorites => {
                title_spans.push(Span::styled(" Resume ", inactive_style));
                title_spans.push(Span::styled("[", hint_bracket_style));
                title_spans.push(Span::styled("Tab", hint_key_style));
                title_spans.push(Span::styled("]", hint_bracket_style));
                title_spans.push(Span::styled(sep, sep_style));
                title_spans.push(Span::styled(" Favorites ", active_style));
            }
        }
    } else if has_cw {
        title_spans.push(Span::styled(" Resume ", active_style));
    } else {
        title_spans.push(Span::styled(" Favorites ", active_style));
    }

    let block = Block::default()
        .title(Line::from(title_spans))
        .borders(Borders::ALL)
        .border_type(crate::tui::overlay::border_type(state.basic_terminal))
        .border_style(border_style);

    frame.render_widget(block, card_area);

    let inner_area = card_area.inner(Margin {
        vertical: 1,
        horizontal: 1,
    });
    if inner_area.height == 0 || inner_area.width == 0 {
        return;
    }

    let mut list_state = if is_focused {
        state.favorites_landing_state
    } else {
        let mut s = ListState::default();
        s.select(None);
        s
    };

    let hl_sym = "";
    let hl_style = crate::tui::overlay::selection_style(theme, state.basic_terminal);
    let list_height = item_count as u16;
    let list_area = Rect {
        x: inner_area.x,
        y: inner_area.y,
        width: inner_area.width,
        height: list_height.min(inner_area.height),
    };

    let list_items: Vec<ListItem> = match tab {
        crate::tui::state::HomeDeckTab::ContinueWatching => cw_items
            .iter()
            .map(|item| {
                let episode_tag = if item.season > 0 {
                    format!("S{:02}E{:02}", item.season, item.episode)
                } else {
                    String::new()
                };

                let progress_str = if let Some(rem) = item.formatted_remaining() {
                    rem
                } else if let Some(pct) = item.progress_percentage() {
                    format!("{:.0}%", pct)
                } else {
                    item.formatted_progress()
                };

                let right_tag = if !episode_tag.is_empty() {
                    format!("{episode_tag} · {progress_str}")
                } else if !item.release_year.is_empty() {
                    format!("{} · {progress_str}", item.release_year)
                } else {
                    progress_str
                };

                let left_margin = "  ";
                let right_margin = "  ";
                let tag_len = crate::tui::text::width(&right_tag);
                let hl_sym_len = 0;
                let margins_len = 4;
                let fixed_overhead = margins_len + tag_len;

                let max_title_width =
                    (inner_area.width as usize).saturating_sub(fixed_overhead + 1);
                let truncated_title =
                    crate::tui::text::truncate_width(&item.title, max_title_width);
                let title_width = crate::tui::text::width(&truncated_title);
                let pad_len = (inner_area.width as usize)
                    .saturating_sub(margins_len + hl_sym_len + title_width + tag_len);

                let title_style = if modal_active {
                    theme.muted
                } else {
                    theme.text
                };
                let tag_style = if modal_active {
                    theme.muted
                } else {
                    theme.text_dim
                };
                let line = Line::from(vec![
                    Span::raw(left_margin),
                    Span::styled(truncated_title, title_style),
                    Span::raw(" ".repeat(pad_len)),
                    Span::styled(right_tag, tag_style),
                    Span::raw(right_margin),
                ]);
                ListItem::new(line)
            })
            .collect(),
        crate::tui::state::HomeDeckTab::Favorites => fav_items
            .iter()
            .map(|item| {
                let type_tag = if item.stype == 2 { "Series" } else { "Movie" };
                let right_tag = if item.release_year.is_empty() {
                    type_tag.to_string()
                } else {
                    format!("{} {type_tag}", item.release_year)
                };

                let left_margin = "  ";
                let right_margin = "  ";
                let tag_len = crate::tui::text::width(&right_tag);
                let hl_sym_len = 0;
                let margins_len = 4;
                let fixed_overhead = margins_len + tag_len;

                let max_title_width =
                    (inner_area.width as usize).saturating_sub(fixed_overhead + 1);
                let truncated_title =
                    crate::tui::text::truncate_width(&item.title, max_title_width);
                let title_width = crate::tui::text::width(&truncated_title);
                let pad_len = (inner_area.width as usize)
                    .saturating_sub(margins_len + hl_sym_len + title_width + tag_len);

                let title_style = if modal_active {
                    theme.muted
                } else {
                    theme.text
                };
                let tag_style = if modal_active {
                    theme.muted
                } else {
                    theme.text_dim
                };
                let line = Line::from(vec![
                    Span::raw(left_margin),
                    Span::styled(truncated_title, title_style),
                    Span::raw(" ".repeat(pad_len)),
                    Span::styled(right_tag, tag_style),
                    Span::raw(right_margin),
                ]);
                ListItem::new(line)
            })
            .collect(),
    };

    let list = List::new(list_items)
        .highlight_symbol(hl_sym)
        .highlight_style(hl_style);
    frame.render_stateful_widget(list, list_area, &mut list_state);
    let curr_y = list_area.bottom();
    if overflow > 0 && curr_y < inner_area.bottom() {
        let sep = if state.basic_terminal { "-" } else { "·" };
        let cmd = match tab {
            crate::tui::state::HomeDeckTab::ContinueWatching => "/history",
            crate::tui::state::HomeDeckTab::Favorites => "/favorites",
        };
        let pill_text = format!("+{overflow} more {sep} {cmd}");
        let pill_style = if modal_active {
            theme.muted
        } else if state.basic_terminal {
            theme.sapphire
        } else {
            theme.sapphire.add_modifier(Modifier::BOLD)
        };
        let pill_area = Rect {
            x: inner_area.x,
            y: curr_y,
            width: inner_area.width,
            height: 1,
        };
        frame.render_widget(
            Paragraph::new(Line::from(vec![Span::styled(pill_text, pill_style)]))
                .alignment(Alignment::Center),
            pill_area,
        );
    }
}

pub(crate) fn render_discover_landing(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    theme: &Theme,
) {
    if area.height < 3 || area.width < 20 {
        return;
    }

    let presets = if state.active_provider == crate::providers::models::ProviderKind::Addons {
        [
            ("Top Movies", "Cinemeta Curated Catalog"),
            ("Top Series", "Popular & Episodic TV"),
            ("Addon Catalogs", "Installed Community Manifests"),
            ("Community Streams", "Multi-Source Aggregated Feeds"),
        ]
    } else {
        [
            ("Trending Now", "Popular & In-Theaters"),
            ("Top Rated Series", "Critically Acclaimed TV"),
            ("Latest Releases", "Recent 4K & HD Additions"),
            ("Most Watched", "Community Favorites"),
        ]
    };

    let card_width = search_deck_width(area, state, true);
    let row_count = presets.len() as u16;
    let content_height = (row_count + 2).min(area.height);

    let card_area = Rect {
        x: area.x + area.width.saturating_sub(card_width) / 2,
        y: area.y,
        width: card_width,
        height: content_height,
    };
    let modal_active = state.has_active_modal();
    let (bar, compass) = if state.basic_terminal {
        ("-", "*")
    } else {
        ("─", "✦")
    };
    let block = Block::default()
        .title(format!("{bar} {compass}  Discover Categories "))
        .title(
            Line::from(vec![Span::styled(
                "[ /browse ] ",
                if modal_active {
                    theme.muted
                } else {
                    theme.accent.add_modifier(Modifier::BOLD)
                },
            )])
            .alignment(Alignment::Right),
        )
        .title_style(if modal_active {
            theme.muted
        } else {
            theme.subtext1
        })
        .borders(Borders::ALL)
        .border_type(crate::tui::overlay::border_type(state.basic_terminal))
        .border_style(if modal_active {
            theme.muted
        } else {
            theme.surface1
        });

    frame.render_widget(block, card_area);

    let inner_area = card_area.inner(Margin {
        vertical: 1,
        horizontal: 1,
    });
    if inner_area.height == 0 || inner_area.width == 0 {
        return;
    }

    for (row_idx, (curr_y, (title, desc))) in (inner_area.y..inner_area.bottom())
        .zip(presets)
        .enumerate()
    {
        let row_selected = !modal_active && state.discover_focus == Some(row_idx);
        let pointer = if row_selected {
            if state.basic_terminal { " > " } else { " ❯ " }
        } else if state.basic_terminal {
            " - "
        } else {
            " · "
        };
        let pointer_w = crate::tui::text::width(pointer);
        let title_w = crate::tui::text::width(title);
        let margins_len = 2 + pointer_w + 1;
        let max_desc_w = (inner_area.width as usize).saturating_sub(title_w + margins_len + 1);
        let display_desc = if max_desc_w >= 4 && crate::tui::text::width(desc) > max_desc_w {
            crate::tui::text::truncate_width(desc, max_desc_w)
        } else if max_desc_w < 4 {
            std::borrow::Cow::Borrowed("")
        } else {
            std::borrow::Cow::Borrowed(desc)
        };
        let tag_len = crate::tui::text::width(&display_desc);
        let pad_len = (inner_area.width as usize).saturating_sub(margins_len + title_w + tag_len);

        let pointer_style = if modal_active {
            theme.muted
        } else {
            theme.accent
        };
        let title_style = if modal_active {
            theme.muted
        } else if row_selected {
            theme.accent.add_modifier(Modifier::BOLD | Modifier::REVERSED)
        } else {
            theme.text.add_modifier(Modifier::BOLD)
        };
        let desc_style = if modal_active {
            theme.muted
        } else {
            theme.text_dim
        };

        let line = Line::from(vec![
            Span::raw("  "),
            Span::styled(pointer, pointer_style),
            Span::styled(title, title_style),
            Span::raw(" ".repeat(pad_len)),
            Span::styled(display_desc, desc_style),
            Span::raw(" "),
        ]);

        let row_area = Rect {
            x: inner_area.x,
            y: curr_y,
            width: inner_area.width,
            height: 1,
        };
        frame.render_widget(Paragraph::new(line), row_area);
    }
}

pub(crate) fn dynamic_search_placeholder(state: &AppState) -> &'static str {
    if state.is_tv_mode {
        "Search live TV channels…"
    } else if state.active_provider == crate::providers::models::ProviderKind::Addons {
        "Search via addons…"
    } else {
        "Search movies, series & anime…"
    }
}

