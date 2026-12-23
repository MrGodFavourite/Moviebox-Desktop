pub(crate) fn visible_selector_panes(
    available_panes: &[crate::tui::state::DetailsPane],
    current_pane: crate::tui::state::DetailsPane,
    width: u16,
) -> Vec<crate::tui::state::DetailsPane> {
    if available_panes.is_empty() {
        return Vec::new();
    }
    if width < 85 {
        if available_panes.contains(&current_pane) {
            vec![current_pane]
        } else if let Some(last) = available_panes.last() {
            vec![*last]
        } else {
            Vec::new()
        }
    } else {
        available_panes.to_vec()
    }
}

pub(crate) fn selector_pane_constraints(
    visible_panes: &[crate::tui::state::DetailsPane],
    total_width: u16,
) -> Vec<Constraint> {
    use crate::tui::state::DetailsPane;
    match visible_panes.len() {
        0 => Vec::new(),
        1 => vec![Constraint::Min(20)],
        2 => {
            if visible_panes.contains(&DetailsPane::Languages) {
                if total_width < 100 {
                    vec![Constraint::Percentage(38), Constraint::Percentage(62)]
                } else {
                    vec![Constraint::Length(24), Constraint::Min(30)]
                }
            } else if visible_panes.contains(&DetailsPane::Seasons)
                && visible_panes.contains(&DetailsPane::Episodes)
            {
                if total_width < 100 {
                    vec![Constraint::Percentage(34), Constraint::Percentage(66)]
                } else {
                    vec![Constraint::Length(18), Constraint::Min(24)]
                }
            } else {
                vec![Constraint::Percentage(50), Constraint::Percentage(50)]
            }
        }
        3 => {
            if total_width < 115 {
                vec![
                    Constraint::Percentage(30),
                    Constraint::Percentage(26),
                    Constraint::Percentage(44),
                ]
            } else {
                vec![
                    Constraint::Length(24),
                    Constraint::Length(18),
                    Constraint::Min(28),
                ]
            }
        }
        _ => visible_panes
            .iter()
            .map(|_| Constraint::Ratio(1, visible_panes.len() as u32))
            .collect(),
    }
}

#[derive(Debug, Clone, Copy)]
pub struct DetailsScreenLayout {
    pub tier: DetailsLayoutTier,
    pub header_area: Rect,
    pub synopsis_area: Rect,
    pub workflow_area: Rect,
    pub bottom_area: Rect,
    pub footer_area: Rect,
}

pub fn details_screen_layout(
    area: Rect,
    selected_details: Option<&MediaDetails>,
) -> DetailsScreenLayout {
    let tier = DetailsLayoutTier::for_area(area);
    let header_height = tier.header_height(area, selected_details);
    let footer_height = tier.footer_height(area.width);
    let workflow_height = if area.width < 85 { 1 } else { 0 };
    let chunks = Layout::vertical([
        Constraint::Length(header_height),
        Constraint::Length(workflow_height),
        Constraint::Min(5),
        Constraint::Length(footer_height),
    ])
    .split(area);

    let header_area = chunks[0];
    let synopsis_area = compute_synopsis_area(header_area, tier, selected_details);

    DetailsScreenLayout {
        tier,
        header_area,
        synopsis_area,
        workflow_area: chunks[1],
        bottom_area: chunks[2],
        footer_area: chunks[3],
    }
}

fn compute_synopsis_area(
    header_area: Rect,
    tier: DetailsLayoutTier,
    selected_details: Option<&MediaDetails>,
) -> Rect {
    let Some(details) = selected_details else {
        return Rect::default();
    };
    let intro = details
        .description
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("");
    if intro.is_empty() {
        return Rect::default();
    }

    let details_block =
        Block::default()
            .borders(Borders::ALL)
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
    let show_poster = !matches!(tier, DetailsLayoutTier::Tiny | DetailsLayoutTier::Narrow)
        && inner_area.height >= 5
        && inner_area.width >= 75;

    let poster_width = if show_poster {
        let default_w = ((inner_area.height as f32 * (4.0 / 3.0)).round() as u16).max(6);
        default_w.clamp(12, 22)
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
        chunks[2]
    } else {
        inner_area
    };

    let text_width = meta_area.width as usize;
    let total_height = meta_area.height as usize;
    if text_width == 0 || total_height == 0 {
        return Rect::default();
    }

    let mut fixed_lines = 0;
    let title = &details.title;
    let title_w = crate::tui::text::width(title);
    if title_w <= text_width {
        fixed_lines += 1;
    } else {
        let wrapped_title = crate::tui::text::wrap_text(title, text_width);
        fixed_lines += wrapped_title.len().min(2);
    }
    fixed_lines += 1;
    if details
        .tagline
        .as_deref()
        .is_some_and(|t| !t.trim().is_empty())
    {
        fixed_lines += 1;
    }

    let has_extra_meta = !details.genres.is_empty()
        || details
            .director
            .as_ref()
            .is_some_and(|d| !d.trim().is_empty() && *d != "N/A")
        || details
            .stars
            .as_ref()
            .is_some_and(|s| !s.trim().is_empty() && *s != "N/A");

    let reserved_bottom = if has_extra_meta { 1 } else { 0 };
    let remaining_height = total_height.saturating_sub(fixed_lines + reserved_bottom);
    let (include_spacer, max_synopsis_lines) = if remaining_height >= 2 {
        (true, remaining_height.saturating_sub(1))
    } else {
        (false, remaining_height)
    };

    if max_synopsis_lines == 0 {
        return Rect::default();
    }

    let wrapped_synopsis = crate::tui::text::wrap_text(intro, text_width);
    let actual_synopsis_lines = wrapped_synopsis.len().min(max_synopsis_lines);
    if actual_synopsis_lines == 0 {
        return Rect::default();
    }

    let synopsis_rel_y = fixed_lines + if include_spacer { 1 } else { 0 };

    let abs_y = meta_area.y + synopsis_rel_y as u16;
    let height = actual_synopsis_lines as u16;
    Rect::new(meta_area.x, abs_y, meta_area.width, height)
}


#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddonFilterPill {
    pub filter: Option<String>,
    pub rect: Rect,
}

pub fn addon_filter_bar_visible(state: &AppState) -> bool {
    state.current_subject_provider() == crate::providers::models::ProviderKind::Addons
        && !state.addon_filter_tabs().is_empty()
}

pub fn layout_addon_filter_pills(
    state: &AppState,
    bar_area: Rect,
    theme: &Theme,
    modal_active: bool,
) -> (Vec<AddonFilterPill>, Line<'static>) {
    use crate::providers::addons::AddonStreamState;

    if bar_area.width == 0 || bar_area.height == 0 {
        return (Vec::new(), Line::default());
    }

    let tabs = state.addon_filter_tabs();
    if tabs.is_empty() {
        return (Vec::new(), Line::default());
    }

    struct RawPill {
        filter: Option<String>,
        label: String,
        is_active: bool,
        style: Style,
    }

    let mut raw_pills = Vec::with_capacity(tabs.len() + 1);
    let all_active = state.addon_stream_filter.is_none();
    let all_label = format!(" All ({}) ", state.selected_resources.len());
    let active_bg = theme.accent.fg.unwrap_or(Color::Cyan);
    let active_style = if modal_active {
        theme.muted
    } else if state.basic_terminal {
        theme.accent.add_modifier(Modifier::BOLD | Modifier::REVERSED)
    } else {
        Style::default()
            .fg(theme.base)
            .bg(active_bg)
            .add_modifier(Modifier::BOLD)
    };
    let inactive_bg = theme.surface0.bg;
    let with_pill_bg = |base: Style| -> Style {
        if state.basic_terminal {
            base
        } else if let Some(bg) = inactive_bg {
            base.bg(bg)
        } else {
            base
        }
    };

    raw_pills.push(RawPill {
        filter: None,
        label: all_label,
        is_active: all_active,
        style: if all_active {
            active_style
        } else if modal_active {
            theme.muted
        } else {
            with_pill_bg(theme.subtext1)
        },
    });

    for tab in tabs {
        let is_active = state
            .addon_stream_filter
            .as_deref()
            .is_some_and(|cur| cur.eq_ignore_ascii_case(&tab.name));
        let label = match &tab.state {
            AddonStreamState::Loading => {
                if state.basic_terminal {
                    format!(" {} ... ", tab.name)
                } else {
                    format!(" {} … ", tab.name)
                }
            }
            AddonStreamState::Found(n) => format!(" {} ({n}) ", tab.name),
            AddonStreamState::Empty | AddonStreamState::Blocked => format!(" {} (0) ", tab.name),
            AddonStreamState::Failed(_) => format!(" {} (!) ", tab.name),
        };
        let style = if is_active {
            active_style
        } else if modal_active {
            theme.muted
        } else {
            match &tab.state {
                AddonStreamState::Loading => with_pill_bg(theme.lavender),
                AddonStreamState::Found(_) => with_pill_bg(theme.success),
                AddonStreamState::Empty => with_pill_bg(theme.text_dim),
                AddonStreamState::Blocked => with_pill_bg(theme.rating),
                AddonStreamState::Failed(_) => with_pill_bg(theme.error),
            }
        };
        raw_pills.push(RawPill {
            filter: Some(tab.name),
            label,
            is_active,
            style,
        });
    }

    let active_idx = raw_pills.iter().position(|p| p.is_active).unwrap_or(0);
    let max_width = bar_area.width as usize;

    let mut start = 0usize;
    loop {
        let left_reserve = if start > 0 { 2 } else { 0 };
        let mut used = left_reserve;
        let mut active_fits = false;
        for (idx, pill) in raw_pills.iter().enumerate().skip(start) {
            let pw = crate::tui::text::width(&pill.label);
            let gap = if idx > start { 1 } else { 0 };
            let right_reserve = if idx + 1 < raw_pills.len() { 2 } else { 0 };
            if used + gap + pw + right_reserve <= max_width || idx == start {
                used += gap + pw;
                if idx == active_idx {
                    active_fits = true;
                }
            } else {
                break;
            }
        }
        if active_fits || start >= active_idx {
            break;
        }
        start += 1;
    }

    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut hit_rects: Vec<AddonFilterPill> = Vec::new();
    let mut cursor_x = bar_area.x;
    let bar_end_x = bar_area.x.saturating_add(bar_area.width);

    if start > 0 {
        let arrow = if state.basic_terminal { "< " } else { "‹ " };
        let arrow_w = crate::tui::text::width(arrow) as u16;
        spans.push(Span::styled(arrow, if modal_active { theme.muted } else { theme.text_dim }));
        cursor_x = cursor_x.saturating_add(arrow_w);
    }

    let mut truncated_right = false;
    for (idx, pill) in raw_pills.into_iter().enumerate().skip(start) {
        let gap_w: u16 = if idx > start { 1 } else { 0 };
        let pill_w = crate::tui::text::width(&pill.label) as u16;
        let needed = cursor_x.saturating_add(gap_w).saturating_add(pill_w);
        if needed > bar_end_x {
            if idx == start {
                let avail = bar_end_x.saturating_sub(cursor_x) as usize;
                let truncated =
                    crate::tui::text::truncate_width(&pill.label, avail).into_owned();
                let tw = crate::tui::text::width(&truncated) as u16;
                if tw > 0 {
                    hit_rects.push(AddonFilterPill {
                        filter: pill.filter,
                        rect: Rect::new(cursor_x, bar_area.y, tw, 1),
                    });
                    spans.push(Span::styled(truncated, pill.style));
                }
            } else {
                truncated_right = true;
            }
            break;
        }
        if gap_w > 0 {
            spans.push(Span::raw(" "));
            cursor_x = cursor_x.saturating_add(gap_w);
        }
        hit_rects.push(AddonFilterPill {
            filter: pill.filter,
            rect: Rect::new(cursor_x, bar_area.y, pill_w, 1),
        });
        spans.push(Span::styled(pill.label, pill.style));
        cursor_x = cursor_x.saturating_add(pill_w);
    }

    if truncated_right && cursor_x < bar_end_x {
        let arrow = if state.basic_terminal { " >" } else { " ›" };
        if cursor_x.saturating_add(2) <= bar_end_x {
            spans.push(Span::styled(arrow, if modal_active { theme.muted } else { theme.text_dim }));
        }
    }

    (hit_rects, Line::from(spans))
}

