fn clean_language_name(value: &str) -> String {
    let mut name = if value.to_ascii_lowercase().starts_with("original") {
        "Original".to_string()
    } else if value.eq_ignore_ascii_case("dub") {
        "English Dub".to_string()
    } else {
        value
            .replace("dub", "")
            .replace("Dub", "")
            .trim()
            .to_string()
    };
    if name.eq_ignore_ascii_case("ptbr") {
        name = "Portuguese (BR)".to_string();
    } else if name.eq_ignore_ascii_case("esla") {
        name = "Spanish (LA)".to_string();
    }
    name
}

pub fn clean_stream_release_title(filename: &str) -> String {
    let clean = crate::tui::text::clean_stream_text(filename);
    let mut title = clean.as_str();
    let redundant_suffixes = [
        "Multi-Res hevc",
        "Multi-Res h264",
        "Multi-Res",
        "multi-res hevc",
        "multi-res h264",
        "multi-res",
        "HEVC",
        "hevc",
        "H264",
        "h264",
        "x265",
        "x264",
        "X265",
        "X264",
        "1080p",
        "720p",
        "480p",
        "2160p",
        "4K",
    ];
    for _ in 0..3 {
        let before = title;
        for suffix in &redundant_suffixes {
            if let Some(stripped) = title.strip_suffix(suffix) {
                title = stripped.trim_end_matches([' ', '-', '.', '_']);
            }
        }
        if title == before {
            break;
        }
    }
    if title.is_empty() {
        clean
    } else {
        title.to_string()
    }
}

fn pane_title(
    label: &str,
    count: usize,
    _pane: crate::tui::state::DetailsPane,
    focused: bool,
    state: &AppState,
    max_width: u16,
    modal_active: bool,
) -> Line<'static> {
    let marker = if focused && !modal_active {
        focus_title_marker(state.basic_terminal)
    } else {
        ""
    };
    let count_suffix = if count > 0 {
        format!(" ({count})")
    } else {
        String::new()
    };

    let title_full = format!(" {marker}{label}{count_suffix} ");
    let avail = max_width.saturating_sub(2) as usize;
    let title = if avail > 0 && crate::tui::text::width(&title_full) > avail {
        format!(" {marker}{label} ")
    } else {
        title_full
    };

    Line::from(title)
}

fn focused_border_style(theme: &Theme) -> Style {
    theme.lavender
}

fn unfocused_border_style(theme: &Theme) -> Style {
    theme.surface1
}

fn focused_title_style(theme: &Theme) -> Style {
    theme.title
}

fn unfocused_title_style(theme: &Theme) -> Style {
    theme.subtext1
}

fn pane_styles(
    focused: bool,
    modal_active: bool,
    basic_terminal: bool,
    theme: &Theme,
) -> (Style, Style, Style, &'static str) {
    if modal_active {
        (theme.muted, theme.muted, theme.muted, "")
    } else {
        (
            if focused {
                focused_border_style(theme)
            } else {
                unfocused_border_style(theme)
            },
            if focused {
                focused_title_style(theme)
            } else {
                unfocused_title_style(theme)
            },
            selection_style(focused, basic_terminal, theme),
            if focused {
                if basic_terminal { "> " } else { "▶ " }
            } else {
                ""
            },
        )
    }
}

fn metadata_style(theme: &Theme) -> Style {
    theme.subtext1
}

fn with_selection_surface(style: Style, basic_terminal: bool, _theme: &Theme) -> Style {
    if basic_terminal {
        style
    } else {
        style.add_modifier(Modifier::BOLD)
    }
}

fn selection_style(focused: bool, basic_terminal: bool, theme: &Theme) -> Style {
    if focused {
        crate::tui::overlay::selection_style(theme, basic_terminal)
    } else {
        theme.subtext1.add_modifier(Modifier::BOLD)
    }
}

fn focus_title_marker(basic_terminal: bool) -> &'static str {
    if basic_terminal { "> " } else { "› " }
}

#[allow(clippy::too_many_arguments)]
fn render_workflow(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    details: &MediaDetails,
    has_languages: bool,
    is_series: bool,
    streams_count: usize,
    theme: &Theme,
    modal_active: bool,
) {
    if area.height == 0 || area.width == 0 {
        return;
    }
    let (steps, _step_ranges) = workflow_step_ranges(
        area.width,
        state,
        details,
        has_languages,
        is_series,
        streams_count,
    );

    if area.width < 60 {
        let position = steps
            .iter()
            .position(|(pane, _)| *pane == state.details_pane)
            .unwrap_or(0);
        let label = steps
            .get(position)
            .map(|(_, label)| label.as_str())
            .unwrap_or("Streams");
        let text = format!("{label}  ·  {}/{}", position + 1, steps.len());
        frame.render_widget(
            Paragraph::new(text)
                .style(if modal_active {
                    theme.muted
                } else {
                    focused_title_style(theme)
                })
                .alignment(Alignment::Center),
            area,
        );
        return;
    }

    let mut spans = Vec::new();
    let active_index = steps
        .iter()
        .position(|(pane, _)| *pane == state.details_pane)
        .unwrap_or(0);
    for (index, (pane, label)) in steps.iter().enumerate() {
        if index > 0 {
            spans.push(Span::styled(
                if state.basic_terminal {
                    " > "
                } else {
                    "  ›  "
                },
                if modal_active {
                    theme.muted
                } else {
                    theme.overlay0
                },
            ));
        }
        if *pane == state.details_pane && !modal_active {
            spans.push(Span::styled(
                focus_title_marker(state.basic_terminal),
                theme.lavender.add_modifier(Modifier::BOLD),
            ));
            spans.push(Span::styled(label.clone(), focused_title_style(theme)));
        } else {
            spans.push(Span::styled(
                label.clone(),
                if modal_active {
                    theme.muted
                } else if index < active_index {
                    theme.text
                } else {
                    theme.overlay0
                },
            ));
        }
    }
    frame.render_widget(
        Paragraph::new(Line::from(spans)).alignment(Alignment::Center),
        area,
    );
}

pub type WorkflowStep = (crate::tui::state::DetailsPane, String);
pub type WorkflowRange = (crate::tui::state::DetailsPane, u16, u16);

pub fn workflow_step_ranges(
    area_width: u16,
    state: &AppState,
    details: &MediaDetails,
    has_languages: bool,
    is_series: bool,
    streams_count: usize,
) -> (Vec<WorkflowStep>, Vec<WorkflowRange>) {
    let compact = area_width < 100;
    let mut steps = Vec::new();

    if has_languages {
        let active_idx = details
            .dubs
            .iter()
            .position(|dub| {
                dub.subject_id == state.active_subject_id.as_deref().unwrap_or_default()
            })
            .or_else(|| state.language_list_state.selected())
            .unwrap_or(0);

        let language = details
            .dubs
            .get(active_idx)
            .map(|dub| clean_language_name(&dub.language))
            .unwrap_or_else(|| "Choose".to_string());
        steps.push((
            crate::tui::state::DetailsPane::Languages,
            format!("Audio: {language}"),
        ));
    }
    if is_series {
        steps.push((
            crate::tui::state::DetailsPane::Seasons,
            if compact {
                format!("S{}", state.selected_season)
            } else {
                format!("Season {}", state.selected_season)
            },
        ));

        let ep_label = if compact {
            format!("E{}", state.selected_episode)
        } else {
            format!("Episode {}", state.selected_episode)
        };

        steps.push((crate::tui::state::DetailsPane::Episodes, ep_label));
    }
    steps.push((
        crate::tui::state::DetailsPane::Streams,
        format!("Streams: {streams_count}"),
    ));

    let sep_len = if state.basic_terminal { 3 } else { 5 };
    let marker_len = 2;
    let mut total_w = 0;
    for (idx, (pane, label)) in steps.iter().enumerate() {
        if idx > 0 {
            total_w += sep_len;
        }
        if *pane == state.details_pane {
            total_w += marker_len;
        }
        total_w += crate::tui::text::width(label) as u16;
    }

    let start_x = area_width.saturating_sub(total_w) / 2;
    let mut current_x = start_x;
    let mut ranges = Vec::new();

    for (idx, (pane, label)) in steps.iter().enumerate() {
        if idx > 0 {
            current_x += sep_len;
        }
        let step_start = current_x;
        let mut step_w = crate::tui::text::width(label) as u16;
        if *pane == state.details_pane {
            step_w += marker_len;
        }
        current_x += step_w;
        ranges.push((*pane, step_start, current_x));
    }

    (steps, ranges)
}

fn footer_group(
    key: &'static str,
    action: &str,
    prominent: bool,
    theme: &Theme,
    modal_active: bool,
) -> Vec<Span<'static>> {
    if modal_active {
        vec![
            Span::styled("[", theme.muted),
            Span::styled(key, theme.muted),
            Span::styled("] ", theme.muted),
            Span::styled(action.to_string(), theme.muted),
            Span::raw("   "),
        ]
    } else {
        vec![
            Span::styled("[", theme.overlay0),
            Span::styled(key, theme.shortcut),
            Span::styled("] ", theme.overlay0),
            Span::styled(
                action.to_string(),
                if prominent {
                    theme.text
                } else {
                    theme.subtext1
                },
            ),
            Span::raw("   "),
        ]
    }
}

fn details_footer(
    state: &AppState,
    theme: &Theme,
    width: u16,
    modal_active: bool,
) -> (Vec<Span<'static>>, Vec<Span<'static>>) {
    let compact = width < DETAILS_FOOTER_SPLIT_THRESHOLD;
    let is_streams = state.details_pane == crate::tui::state::DetailsPane::Streams;
    let is_seasons = state.details_pane == crate::tui::state::DetailsPane::Seasons;
    let is_episodes = state.details_pane == crate::tui::state::DetailsPane::Episodes;

    let is_favorited = state.is_selected_details_favorited();
    let fav_label = if is_favorited {
        "Unfavorite"
    } else {
        "Favorite"
    };

    let (enter_label, d_label) = if is_streams {
        ("Play", Some(if compact { "Save" } else { "Download" }))
    } else if is_seasons {
        (
            "Select",
            Some(if compact {
                "Download"
            } else {
                "Download Season"
            }),
        )
    } else if is_episodes {
        (
            "Select",
            Some(if compact {
                "Download"
            } else {
                "Download Episode"
            }),
        )
    } else {
        ("Select", None)
    };

    let mut primary = footer_group("Enter", enter_label, true, theme, modal_active);
    if let Some(d) = d_label {
        primary.extend(footer_group("d", d, false, theme, modal_active));
    }

    let mut secondary = Vec::new();
    if is_streams {
        if addon_filter_bar_visible(state) {
            secondary.extend(footer_group("[/]", "Addon", false, theme, modal_active));
        }
        secondary.extend(footer_group("b", "Badges", false, theme, modal_active));
    } else {
        secondary.extend(footer_group("Tab", "Streams", false, theme, modal_active));
    }
    secondary.extend(footer_group("f", fav_label, false, theme, modal_active));
    secondary.extend(footer_group("i", "Info", false, theme, modal_active));
    if let Some(last) = secondary.last_mut() {
        *last = Span::raw("");
    }
    (primary, secondary)
}

fn render_scroll_indicator(
    frame: &mut Frame,
    area: Rect,
    content_length: usize,
    position: usize,
    theme: &Theme,
    basic_terminal: bool,
    modal_active: bool,
) {
    if modal_active {
        return;
    }
    let scroll_area = area.inner(ratatui::layout::Margin {
        vertical: 1,
        horizontal: 0,
    });
    crate::tui::widgets::render_scrollbar(
        frame,
        scroll_area,
        content_length,
        scroll_area.height as usize,
        position,
        theme,
        basic_terminal,
    );
}

