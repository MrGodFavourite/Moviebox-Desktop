use crate::tui::widgets::render_poster_placeholder;
use crate::tui::{
    state::{AppState, InputMode},
    theme::Theme,
};
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Margin, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListItem, ListState, Paragraph},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SearchViewState {
    Empty,
    Editing,
    Loading,
    Results,
    NoResults,
    Error,
}

fn search_view_state(state: &AppState) -> SearchViewState {
    if state.input_mode == InputMode::Editing {
        SearchViewState::Editing
    } else if state.is_loading
        || (!state.has_search_settled
            && (!state.search_query.trim().is_empty()
                || state.active_browse_preset.is_some()
                || state.active_addon_catalog.is_some()))
    {
        SearchViewState::Loading
    } else if state.search_error.is_some() {
        SearchViewState::Error
    } else if !state.search_results.is_empty() {
        SearchViewState::Results
    } else if state.has_search_settled
        && (!state.search_query.trim().is_empty()
            || state.active_browse_preset.is_some()
            || state.active_addon_catalog.is_some())
    {
        SearchViewState::NoResults
    } else {
        SearchViewState::Empty
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HomeLayoutTier {
    Compact,
    Normal,
    Wide,
}

impl HomeLayoutTier {
    pub(crate) fn for_width(width: u16) -> Self {
        if width < 76 {
            Self::Compact
        } else if width < 110 {
            Self::Normal
        } else {
            Self::Wide
        }
    }

    pub(crate) fn is_compact(self) -> bool {
        self == Self::Compact
    }
}

pub struct LandingRows {
    pub rects: std::rc::Rc<[Rect]>,
    pub logo: usize,
    pub version: usize,
    pub search: usize,
    pub favorites: usize,
    pub mode_row: usize,
    pub logo_width: u16,
}

include!("landing.rs");

#[cfg(test)]
fn search_content(state: &AppState, view: SearchViewState, width: u16) -> String {
    let prefix = if state.basic_terminal { "> " } else { "❯ " };
    let editing = view == SearchViewState::Editing;
    let available = width
        .saturating_sub(4)
        .saturating_sub(crate::tui::text::width(prefix) as u16) as usize;
    let has_status = state.status_timer > 0 && !state.status_message.is_empty();

    if state.search_query.is_empty() {
        let content = if has_status && !editing {
            crate::tui::text::truncate_width(&state.status_message, available)
        } else {
            std::borrow::Cow::Borrowed(dynamic_search_placeholder(state))
        };
        format!("{prefix}{content}")
    } else {
        let content = crate::tui::text::truncate_width(state.search_query.as_str(), available);
        format!("{prefix}{content}")
    }
}

fn render_search_bar(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    theme: &Theme,
    view: SearchViewState,
    landing: bool,
) {
    if landing {
        let modal_active = state.has_active_modal();
        let top_focused = state.home_top_focus != crate::tui::state::HomeTopFocus::None;
        let search_focused =
            !modal_active && state.home_top_focus == crate::tui::state::HomeTopFocus::Search;
        let provider_focused =
            !modal_active && state.home_top_focus == crate::tui::state::HomeTopFocus::Provider;
        let border_style = if modal_active {
            theme.muted
        } else if state.input_mode == InputMode::Editing || top_focused {
            theme.border_focus
        } else {
            theme.surface1
        };

        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(crate::tui::overlay::focus_border_type(
                !modal_active && (top_focused || state.input_mode == InputMode::Editing),
                state.basic_terminal,
            ))
            .border_style(border_style);
        frame.render_widget(block, area);

        let inner_width = area.width.saturating_sub(4);
        let inner_row_area = Rect {
            x: area.x + 2,
            y: area.y + 1,
            width: inner_width,
            height: 1,
        };

        let is_ultra_compact = area.width < 58;
        let ctrl_p = if is_ultra_compact {
            "P"
        } else {
            crate::tui::text::CTRL_P_STR
        };

        let is_query_empty = state.search_query.is_empty();
        let (pill_text, pill_style) = if state.show_provider_popup {
            let label = state.active_provider.label();
            let text = if is_ultra_compact {
                format!("[{label}]")
            } else {
                let sep = if state.basic_terminal { "-" } else { "·" };
                format!("[{label} {sep} {ctrl_p}]")
            };
            let style = theme.muted;
            (text, style)
        } else if modal_active {
            let text = if !is_query_empty {
                if is_ultra_compact {
                    "[Enter]".to_string()
                } else {
                    "[Enter] Search".to_string()
                }
            } else if state.is_tv_mode {
                String::new()
            } else if state.active_provider == crate::providers::models::ProviderKind::Addons {
                "[Addons]".to_string()
            } else {
                let label = state.active_provider.label();
                if is_ultra_compact {
                    format!("[{label}]")
                } else {
                    let sep = if state.basic_terminal { "-" } else { "·" };
                    format!("[{label} {sep} {ctrl_p}]")
                }
            };
            (text, theme.muted)
        } else if !is_query_empty {
            if is_ultra_compact {
                ("[Enter]".to_string(), theme.accent)
            } else if view == SearchViewState::NoResults {
                ("[0 results]".to_string(), theme.text_dim)
            } else {
                ("[Enter] Search".to_string(), theme.accent)
            }
        } else if state.is_tv_mode {
            (String::new(), Style::default())
        } else if state.active_provider == crate::providers::models::ProviderKind::Addons {
            let text = "[Addons]".to_string();
            let style = if provider_focused {
                theme.accent.add_modifier(Modifier::BOLD | Modifier::REVERSED)
            } else if state.basic_terminal {
                theme.teal
            } else {
                theme.teal.add_modifier(Modifier::BOLD)
            };
            (text, style)
        } else {
            let label = state.active_provider.label();
            let text = if is_ultra_compact {
                format!("[{label}]")
            } else {
                let sep = if state.basic_terminal { "-" } else { "·" };
                format!("[{label} {sep} {ctrl_p}]")
            };
            let style = if provider_focused {
                theme.accent.add_modifier(Modifier::BOLD | Modifier::REVERSED)
            } else if state.basic_terminal {
                theme.sapphire
            } else {
                theme.sapphire.add_modifier(Modifier::BOLD)
            };
            (text, style)
        };

        let pill_rect = search_bar_provider_pill_rect(area, state);
        let search_split = if is_query_empty {
            let left = Rect {
                x: inner_row_area.x,
                y: inner_row_area.y,
                width: inner_row_area.width.saturating_sub(pill_rect.width),
                height: inner_row_area.height,
            };
            vec![left, pill_rect]
        } else {
            let pill_width = crate::tui::text::width(&pill_text) as u16;
            Layout::default()
                .direction(Direction::Horizontal)
                .constraints([
                    Constraint::Min(1),
                    Constraint::Length(pill_width.saturating_add(1)),
                ])
                .split(inner_row_area)
                .to_vec()
        };

        let prefix = if state.basic_terminal { "> " } else { "❯ " };
        let prefix_width = crate::tui::text::width(prefix) as u16;
        let editing = view == SearchViewState::Editing;
        let real_cursor = editing && !state.basic_terminal && !modal_active;
        let prefix_style = if modal_active {
            theme.muted
        } else if editing || search_focused {
            theme.accent.add_modifier(Modifier::BOLD)
        } else {
            theme.text_dim
        };

        let has_status = state.status_timer > 0
            && !state.status_message.is_empty()
            && is_query_empty
            && !editing;
        let available_text_w =
            (search_split[0].width as usize).saturating_sub(prefix_width as usize + 2);
        let raw_placeholder = if has_status {
            state.status_message.as_str()
        } else {
            dynamic_search_placeholder(state)
        };
        let placeholder_text = crate::tui::text::truncate_width(raw_placeholder, available_text_w);
        let search_line = if is_query_empty {
            let placeholder_text: &str = placeholder_text.as_ref();
            if has_status {
                let status_style = if modal_active {
                    theme.muted
                } else {
                    theme.accent
                };
                Line::from(vec![
                    Span::styled(prefix, prefix_style),
                    Span::styled(placeholder_text, status_style),
                ])
            } else {
                let placeholder_style = if modal_active {
                    theme.muted
                } else if search_focused {
                    theme.accent.add_modifier(Modifier::BOLD | Modifier::REVERSED)
                } else {
                    theme.text_dim
                };
                Line::from(vec![
                    Span::styled(prefix, prefix_style),
                    Span::styled(placeholder_text, placeholder_style),
                ])
            }
        } else {
            let text_style = if modal_active {
                theme.muted
            } else {
                theme.text
            };
            Line::from(vec![
                Span::styled(prefix, prefix_style),
                Span::styled(state.search_query.as_str(), text_style),
            ])
        };

        frame.render_widget(Paragraph::new(search_line), search_split[0]);
        frame.render_widget(
            Paragraph::new(Line::from(vec![Span::styled(pill_text, pill_style)]))
                .alignment(Alignment::Right),
            search_split[1],
        );

        if real_cursor {
            let cx = if is_query_empty {
                search_split[0].x + prefix_width
            } else {
                (search_split[0].x
                    + prefix_width
                    + state.search_query.cursor_column_offset() as u16)
                    .min(search_split[0].right().saturating_sub(1))
            };
            frame.set_cursor_position((cx, search_split[0].y));
        }
    } else {
        let result_status = if view == SearchViewState::Results && !state.search_results.is_empty()
        {
            let total = state.search_results.len();
            let selected_idx = state
                .search_list_state
                .selected()
                .unwrap_or(0)
                .min(total.saturating_sub(1));
            let selected_num = selected_idx + 1;
            let visible_items = state
                .last_result_metrics
                .map(|m| m.visible_items)
                .unwrap_or(8)
                .max(1);
            let total_pages = (total.saturating_sub(1) / visible_items) + 1;
            let page = (selected_idx / visible_items) + 1;

            if total_pages > 1 {
                if area.width < 58 {
                    Some(format!(
                        "{}/{} • p{}/{}",
                        selected_num, total, page, total_pages
                    ))
                } else {
                    Some(format!(
                        "Item {} of {} • Page {}/{}",
                        selected_num, total, page, total_pages
                    ))
                }
            } else if total == 1 {
                Some("1 result".to_string())
            } else if area.width < 45 {
                Some(format!("{}/{}", selected_num, total))
            } else {
                Some(format!("Item {} of {}", selected_num, total))
            }
        } else if view == SearchViewState::NoResults {
            Some("0 results".to_string())
        } else {
            None
        };

        let status_width = result_status
            .as_deref()
            .map(crate::tui::text::width)
            .unwrap_or(0) as u16;
        let content_row = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Min(1),
                Constraint::Length(status_width.saturating_add(u16::from(status_width > 0) * 2)),
            ])
            .split(area);

        let modal_active = state.has_active_modal();
        let search_focused =
            !modal_active && state.home_top_focus == crate::tui::state::HomeTopFocus::Search;
        let editing = view == SearchViewState::Editing;
        let real_cursor = editing && !state.basic_terminal && !modal_active;
        let has_status = state.status_timer > 0
            && !state.status_message.is_empty()
            && state.search_query.is_empty()
            && !editing;

        let prefix = if state.basic_terminal { "> " } else { "❯ " };
        let prefix_width = crate::tui::text::width(prefix) as u16;

        let search_line = if state.search_query.is_empty() {
            let placeholder_text = if has_status {
                state.status_message.as_str()
            } else {
                dynamic_search_placeholder(state)
            };

            if modal_active {
                Line::from(vec![
                    Span::styled(prefix, theme.muted),
                    Span::styled(placeholder_text, theme.muted),
                ])
            } else if has_status {
                Line::from(vec![
                    Span::styled(prefix, theme.accent),
                    Span::styled(placeholder_text, theme.accent),
                ])
            } else {
                Line::from(vec![
                    Span::styled(
                        prefix,
                        if editing || search_focused {
                            theme.accent.add_modifier(Modifier::BOLD)
                        } else {
                            theme.text_dim
                        },
                    ),
                    Span::styled(
                        placeholder_text,
                        if search_focused {
                            theme.accent.add_modifier(Modifier::BOLD | Modifier::REVERSED)
                        } else {
                            theme.text_dim
                        },
                    ),
                ])
            }
        } else if modal_active {
            Line::from(vec![
                Span::styled(prefix, theme.muted),
                Span::styled(state.search_query.as_str(), theme.muted),
            ])
        } else {
            Line::from(vec![
                Span::styled(
                    prefix,
                    if editing || search_focused {
                        theme.accent.add_modifier(Modifier::BOLD)
                    } else {
                        theme.text
                    },
                ),
                Span::styled(
                    state.search_query.as_str(),
                    if search_focused {
                        theme.accent.add_modifier(Modifier::BOLD | Modifier::REVERSED)
                    } else {
                        theme.text
                    },
                ),
            ])
        };

        frame.render_widget(Paragraph::new(search_line), content_row[0]);

        if real_cursor {
            let (cursor_x, cursor_y) = if state.search_query.is_empty() {
                let cx =
                    (content_row[0].x + prefix_width).min(content_row[0].right().saturating_sub(1));
                (cx, content_row[0].y)
            } else {
                let cx = (content_row[0].x
                    + prefix_width
                    + state.search_query.cursor_column_offset() as u16)
                    .min(content_row[0].right().saturating_sub(1));
                (cx, content_row[0].y)
            };
            frame.set_cursor_position((cursor_x, cursor_y));
        }

        if let Some(status) = result_status {
            frame.render_widget(
                Paragraph::new(status)
                    .style(if modal_active {
                        theme.muted
                    } else {
                        theme.accent
                    })
                    .alignment(Alignment::Right),
                content_row[1],
            );
        }
    }
}

fn home_bottom_bar_spans(
    state: &AppState,
    theme: &Theme,
    width: u16,
    modal_active: bool,
) -> Vec<Span<'static>> {
    let compact_tabs = width < 76;
    let ultra_compact_tabs = width < 58;

    let ctrl_s = if ultra_compact_tabs || compact_tabs {
        "S"
    } else {
        crate::tui::text::CTRL_S_STR
    };
    let ctrl_t = if ultra_compact_tabs || compact_tabs {
        "T"
    } else {
        crate::tui::text::CTRL_T_STR
    };

    let current_mode = state.mode();
    let mut bar_spans: Vec<Span<'static>> = Vec::new();
    let shortcut_style = if modal_active {
        theme.muted
    } else {
        theme.shortcut
    };
    let bracket_style = if modal_active {
        theme.muted
    } else {
        theme.text_dim
    };
    let text_style = if modal_active {
        theme.muted
    } else {
        theme.text_dim
    };

    let sep = if state.basic_terminal {
        " - "
    } else if compact_tabs {
        " · "
    } else {
        "  ·  "
    };

    if state.streaming_enabled && current_mode != crate::tui::state::AppMode::Streaming {
        bar_spans.push(Span::styled("[", bracket_style));
        bar_spans.push(Span::styled(ctrl_s, shortcut_style));
        bar_spans.push(Span::styled("]", bracket_style));
        if !compact_tabs {
            bar_spans.push(Span::styled(" Stream", text_style));
        }
    }

    if state.tv_enabled && current_mode != crate::tui::state::AppMode::Tv {
        if !bar_spans.is_empty() {
            bar_spans.push(Span::raw(sep));
        }
        bar_spans.push(Span::styled("[", bracket_style));
        bar_spans.push(Span::styled(ctrl_t, shortcut_style));
        bar_spans.push(Span::styled("]", bracket_style));
        if !compact_tabs {
            bar_spans.push(Span::styled(" TV", text_style));
        }
    }

    if !bar_spans.is_empty() {
        let util_gap = if compact_tabs { "    " } else { "       " };
        bar_spans.push(Span::raw(util_gap));
    }

    bar_spans.push(Span::styled("[", bracket_style));
    bar_spans.push(Span::styled("?", shortcut_style));
    bar_spans.push(Span::styled("]", bracket_style));
    if !compact_tabs {
        bar_spans.push(Span::styled(" Help", text_style));
        bar_spans.push(Span::raw("  "));
    } else if !ultra_compact_tabs {
        bar_spans.push(Span::raw(" "));
    }
    bar_spans.push(Span::styled("[", bracket_style));
    bar_spans.push(Span::styled("q", shortcut_style));
    bar_spans.push(Span::styled("]", bracket_style));
    if !compact_tabs {
        bar_spans.push(Span::styled(" Quit", text_style));
    }
    bar_spans
}

pub fn draw(frame: &mut Frame, area: Rect, state: &mut AppState, theme: &Theme) {
    let view = search_view_state(state);
    let search_bar_area;

    if view == SearchViewState::Empty
        || (view == SearchViewState::Editing && state.search_results.is_empty())
    {
        let basic_terminal = state.basic_terminal;
        let (tier, rows) = landing_split(
            area,
            state.is_tv_mode,
            basic_terminal,
            state.landing_deck_visible(),
        );
        let vertical_chunks = &rows.rects;

        let logo_text: &'static str = if basic_terminal || tier.is_compact() {
            if state.is_tv_mode {
                "█▀▄▀█ █▀█ █ █ █ █▀▀ █▀▄ █▀█ ▀▄▀\n█ ▀ █ █▄█ ▀▄▀ █ ██▄ █▄▀ █▄█ █ █TV"
            } else {
                "█▀▄▀█ █▀█ █ █ █ █▀▀ █▀▄ █▀█ ▀▄▀\n█ ▀ █ █▄█ ▀▄▀ █ ██▄ █▄▀ █▄█ █ █"
            }
        } else if state.is_tv_mode {
            r"███╗   ███╗  ██████╗  ██╗   ██╗ ██╗ ███████╗ ██████╗   ██████╗  ██╗  ██╗
████╗ ████║ ██╔═══██╗ ██║   ██║ ██║ ██╔════╝ ██╔══██╗ ██╔═══██╗ ╚██╗██╔╝
██╔████╔██║ ██║   ██║ ██║   ██║ ██║ █████╗   ██████╔╝ ██║   ██║  ╚███╔╝ 
██║╚██╔╝██║ ██║   ██║ ╚██╗ ██╔╝ ██║ ██╔══╝   ██╔══██╗ ██║   ██║  ██╔██╗ TV
██║ ╚═╝ ██║ ╚██████╔╝  ╚████╔╝  ██║ ███████╗ ██████╔╝ ╚██████╔╝ ██╔╝ ██╗
╚═╝     ╚═╝  ╚═════╝    ╚═══╝   ╚═╝ ╚══════╝ ╚═════╝   ╚═════╝  ╚═╝  ╚═╝"
        } else {
            r"███╗   ███╗  ██████╗  ██╗   ██╗ ██╗ ███████╗ ██████╗   ██████╗  ██╗  ██╗
████╗ ████║ ██╔═══██╗ ██║   ██║ ██║ ██╔════╝ ██╔══██╗ ██╔═══██╗ ╚██╗██╔╝
██╔████╔██║ ██║   ██║ ██║   ██║ ██║ █████╗   ██████╔╝ ██║   ██║  ╚███╔╝ 
██║╚██╔╝██║ ██║   ██║ ╚██╗ ██╔╝ ██║ ██╔══╝   ██╔══██╗ ██║   ██║  ██╔██╗ 
██║ ╚═╝ ██║ ╚██████╔╝  ╚████╔╝  ██║ ███████╗ ██████╔╝ ╚██████╔╝ ██╔╝ ██╗
╚═╝     ╚═╝  ╚═════╝    ╚═══╝   ╚═╝ ╚══════╝ ╚═════╝   ╚═════╝  ╚═╝  ╚═╝"
        };

        let logo_width: u16 = rows.logo_width;

        let pad = area.width.saturating_sub(logo_width) / 2;
        let horizontal_chunks = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Length(pad),
                Constraint::Length(logo_width),
                Constraint::Min(0),
            ])
            .split(vertical_chunks[rows.logo]);

        let version_chunks = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Length(pad),
                Constraint::Length(logo_width),
                Constraint::Min(0),
            ])
            .split(vertical_chunks[rows.version]);

        let update_active = (state.update_available.is_some()
            && state.input_mode != InputMode::Editing)
            || state.is_updating;
        let modal_active = state.has_active_modal() || state.show_settings_popup || update_active;
        let logo_style = if modal_active {
            theme.overlay0
        } else {
            theme.title
        };
        let title_art = Paragraph::new(logo_text)
            .alignment(Alignment::Left)
            .style(logo_style);
        frame.render_widget(title_art, horizontal_chunks[1]);

        let version_style = if modal_active {
            theme.muted
        } else {
            theme.text_dim
        };
        let version = Paragraph::new(format!("v{}", env!("CARGO_PKG_VERSION")))
            .alignment(Alignment::Right)
            .style(version_style);
        frame.render_widget(version, version_chunks[1]);

        let card_width = search_deck_width(area, state, true);
        let card_x = area.x + area.width.saturating_sub(card_width) / 2;
        let search_card_area = Rect {
            x: card_x,
            y: vertical_chunks[rows.search].y,
            width: card_width,
            height: vertical_chunks[rows.search].height,
        };

        if !state.tv_config_popup
            && !state.addon_manager_popup
            && !update_active
            && !state.show_settings_popup
            && !state.show_help
        {
            render_search_bar(frame, search_card_area, state, theme, view, true);
        }
        search_bar_area = search_card_area;
        let suggestions_open =
            state.input_mode == InputMode::Editing && !state.search_suggestions.is_empty();

        if state.landing_deck_visible()
            && !state.tv_config_popup
            && !state.addon_manager_popup
            && !update_active
            && !state.show_settings_popup
        {
            render_landing_deck(frame, vertical_chunks[rows.favorites], state, theme);
        } else if !state.is_tv_mode
            && !state.tv_config_popup
            && !state.addon_manager_popup
            && !suggestions_open
            && !update_active
            && !state.show_settings_popup
            && area.height >= 26
        {
            render_discover_landing(frame, vertical_chunks[rows.favorites], state, theme);
        }
        let bar_spans = home_bottom_bar_spans(state, theme, area.width, modal_active);
        let bottom_bar_area = vertical_chunks[rows.mode_row];
        frame.render_widget(
            Paragraph::new(Line::from(bar_spans)).alignment(Alignment::Center),
            bottom_bar_area,
        );
    } else {
        if state.is_loading && state.search_results.is_empty() {
            render_search_state(frame, area, state, theme, SearchViewState::Loading);
            return;
        }

        let (search_bar_area_calc, results_chunk) = search_results_layout(area);
        search_bar_area = search_bar_area_calc;
        if !state.show_help {
            render_search_bar(frame, search_bar_area, state, theme, view, false);
        }
        let list_block = Block::default();
        if !state.search_results.is_empty() {
            let initial_metrics = state.result_metrics(results_chunk.height, results_chunk.width);
            let has_scrollbar = state.search_results.len() > initial_metrics.visible_items;
            let results_area = if has_scrollbar {
                Rect {
                    width: results_chunk.width.saturating_sub(1),
                    ..results_chunk
                }
            } else {
                results_chunk
            };
            crate::tui::clear_area(frame, results_chunk, theme);
            let selected_idx = state.search_list_state.selected();

            let metrics = if has_scrollbar {
                state.result_metrics(results_area.height, results_area.width)
            } else {
                initial_metrics
            };
            let poster_width = if state.image_supported {
                let target_width = state
                    .image_picker
                    .as_ref()
                    .map(|picker| {
                        let font = picker.font_size();
                        let pixel_height =
                            u64::from(state.poster_rows.max(3)) * u64::from(font.height.max(1));
                        let pixel_width = pixel_height * 2 / 3;
                        u16::try_from(pixel_width.div_ceil(u64::from(font.width.max(1))))
                            .unwrap_or(u16::MAX)
                            .max(6)
                    })
                    .unwrap_or_else(|| state.poster_rows.saturating_mul(4).div_ceil(3).max(6));
                target_width
                    .min(metrics.col_width.saturating_sub(18).max(6))
                    .max(6)
            } else {
                0
            };
            state.last_result_metrics = Some(metrics);
            let row_height = metrics.row_height;
            frame.render_widget(list_block, results_area);

            let inner_area = results_area;
            let is_editing = state.input_mode == InputMode::Editing;
            let modal_active = state.has_active_modal();

            for slot in 0..metrics.visible_items {
                let i = state.result_scroll + slot;
                let Some(res) = state.search_results.get(i) else {
                    break;
                };
                let visible_index = slot / metrics.columns as usize;
                let column = (slot % metrics.columns as usize) as u16;
                let current_y =
                    inner_area.y + (visible_index as u16 * row_height).min(inner_area.height);

                let gutter = 1_u16;
                let col_x = inner_area.x + column * (metrics.col_width + gutter);
                let col_w = if column + 1 == metrics.columns {
                    inner_area
                        .width
                        .saturating_sub(column * (metrics.col_width + gutter))
                } else {
                    metrics.col_width
                };
                let item_area = Rect {
                    x: col_x,
                    y: current_y,
                    width: col_w,
                    height: metrics.poster_rows_eff,
                };

                let (poster_area, text_area) = item_slot_rects(item_area, poster_width);

                let is_selected = Some(i) == selected_idx;

                let img_height = poster_area.height.min(state.poster_rows);
                let img_y_offset = item_area.height.saturating_sub(img_height) / 2;
                let p_area = Rect {
                    y: poster_area.y + img_y_offset,
                    height: img_height,
                    ..poster_area
                };
                if state.image_supported && poster_area.width > 0 {
                    if state.native_posters && state.search_posters.peek(&res.id).is_some() {
                        if !state.has_active_modal() && p_area.width > 0 && p_area.height > 0 {
                            if let Some(path) = crate::cache::find_cached_image_path(&res.id) {
                                crate::tui::clear_area(frame, p_area, theme);
                                state.native_poster_slots.push(
                                    crate::tui::state::NativePosterSlot {
                                        path: path.to_string_lossy().into_owned(),
                                        x: p_area.x,
                                        y: p_area.y,
                                        w: p_area.width,
                                        h: p_area.height,
                                    },
                                );
                            }
                        }
                    } else if let Some(img) = state.search_posters.peek(&res.id) {
                        let target_dims = (poster_area.width, state.poster_rows);
                        let needs_protocol =
                            state.search_poster_protocols.peek(&res.id).map(|(d, _)| *d)
                                != Some(target_dims);
                        if needs_protocol {
                            if let Some(picker) = &mut state.image_picker {
                                let size = ratatui::layout::Size::new(target_dims.0, target_dims.1);
                                if let Ok(proto) = picker.new_protocol(
                                    (**img).clone(),
                                    size,
                                    ratatui_image::Resize::Fit(None),
                                ) {
                                    state
                                        .search_poster_protocols
                                        .put(res.id.clone(), (target_dims, proto));
                                }
                            }
                        }
                        if let Some((_, proto)) = state.search_poster_protocols.peek(&res.id) {
                            if !state.has_active_modal() {
                                frame.render_widget(ratatui_image::Image::new(proto), p_area);
                            }
                        }
                    } else {
                        let is_in_flight = state.in_flight_posters.contains(&res.id);
                        render_poster_placeholder(
                            frame,
                            p_area,
                            theme,
                            state.basic_terminal,
                            is_in_flight,
                            state.tick_count,
                            modal_active,
                        );
                    }
                } else if poster_area.width > 0 {
                    render_poster_placeholder(
                        frame,
                        p_area,
                        theme,
                        state.basic_terminal,
                        false,
                        state.tick_count,
                        modal_active,
                    );
                }

                let text_height = text_area.height;
                let (text_top_padding, use_three_rows) = if text_height >= 4 {
                    ((text_height.saturating_sub(3)) / 2, true)
                } else if text_height == 3 {
                    (0, true)
                } else {
                    ((text_height.saturating_sub(2)) / 2, false)
                };

                let r1_y = text_area.y.saturating_add(text_top_padding);
                let r2_y = r1_y.saturating_add(1);
                let r3_y = r2_y.saturating_add(1);
                let text_max_y = text_area.bottom();

                let row1_rect = if r1_y < text_max_y {
                    Rect {
                        y: r1_y,
                        height: 1,
                        ..text_area
                    }
                } else {
                    Rect::default()
                };
                let row2_rect = if r2_y < text_max_y {
                    Rect {
                        y: r2_y,
                        height: 1,
                        ..text_area
                    }
                } else {
                    Rect::default()
                };
                let row3_rect = if use_three_rows && r3_y < text_max_y {
                    Rect {
                        y: r3_y,
                        height: 1,
                        ..text_area
                    }
                } else {
                    Rect::default()
                };

                let is_active_selection = is_selected && !is_editing && !modal_active;
                let title_style = if modal_active {
                    theme.muted
                } else if is_active_selection {
                    crate::tui::overlay::selection_style(theme, state.basic_terminal)
                } else {
                    theme.text
                };
                let is_favorited = res.stype != 3
                    && state
                        .favorites
                        .is_favorite(&crate::models::SubjectIdentity {
                            provider: res.provider.cache_key(),
                            subject_id: &res.id,
                            title: &res.title,
                            stype: res.stype,
                            release_year: &res.release_year,
                        });

                let mut type_tag = if state.is_tv_mode || res.stype == 3 {
                    "TV Channel".to_string()
                } else if res.stype == 1 {
                    "Movie".to_string()
                } else if res.stype == 2 {
                    "Series".to_string()
                } else {
                    "".to_string()
                };

                let is_history = state.search_query.trim().to_lowercase() == "/history";
                if !is_history && type_tag.is_empty() {
                    type_tag = "Unknown".to_string();
                }

                let res_badge = if !is_history {
                    crate::tui::widgets::badge::extract_resolution(&res.title, None)
                } else {
                    None
                };
                let badge_spans = res_badge.map(|r| {
                    crate::tui::widgets::badge::resolution_badge_spans(
                        r,
                        theme,
                        state.basic_terminal,
                        modal_active,
                        is_active_selection,
                    )
                });
                let badge_width = badge_spans.as_ref().map_or(0, |spans| {
                    spans
                        .iter()
                        .map(|s| crate::tui::text::width(s.content.as_ref()))
                        .sum::<usize>()
                });

                let title_reserved = if is_favorited { 3 } else { 1 }
                    + badge_width
                    + if badge_width > 0 { 1 } else { 0 };
                let max_title_width = (text_area.width as usize)
                    .saturating_sub(title_reserved)
                    .max(4);
                let display_title = crate::tui::text::truncate_width(&res.title, max_title_width);

                let mut row1_spans = Vec::new();
                if is_active_selection {
                    row1_spans.push(ratatui::text::Span::styled(" ", title_style));
                } else {
                    row1_spans.push(ratatui::text::Span::raw(" "));
                }
                if is_favorited {
                    row1_spans.push(ratatui::text::Span::styled(
                        if state.basic_terminal { "* " } else { "★ " },
                        if modal_active {
                            theme.muted
                        } else if is_active_selection {
                            title_style
                        } else {
                            theme.rating
                        },
                    ));
                }
                row1_spans.push(ratatui::text::Span::styled(
                    display_title.as_ref(),
                    title_style,
                ));
                if is_active_selection {
                    row1_spans.push(ratatui::text::Span::styled(" ", title_style));
                }

                if let Some(b_spans) = badge_spans {
                    let title_actual_w = 1
                        + if is_favorited { 2 } else { 0 }
                        + crate::tui::text::width(&display_title)
                        + if is_active_selection { 1 } else { 0 };
                    let gap =
                        (text_area.width as usize).saturating_sub(title_actual_w + badge_width);
                    if gap > 0 {
                        row1_spans.push(ratatui::text::Span::raw(" ".repeat(gap)));
                    }
                    row1_spans.extend(b_spans);
                }

                if row1_rect.height > 0 {
                    frame.render_widget(
                        Paragraph::new(ratatui::text::Line::from(row1_spans)),
                        row1_rect,
                    );
                }

                let mut row2_spans = vec![ratatui::text::Span::raw(" ")];
                let mut row3_spans = vec![ratatui::text::Span::raw(" ")];

                if is_history {
                    let hist_text_style = if modal_active {
                        theme.muted
                    } else {
                        theme.text
                    };
                    let hist_dim_style = if modal_active {
                        theme.muted
                    } else {
                        theme.text_dim
                    };
                    if !type_tag.is_empty() {
                        row2_spans.push(ratatui::text::Span::styled(&type_tag, hist_text_style));
                        row2_spans.push(ratatui::text::Span::styled("  ", hist_dim_style));
                    }
                    if res.season > 0 {
                        row2_spans.push(ratatui::text::Span::styled(
                            format!("S{:02}E{:02}", res.season, res.episode),
                            hist_text_style,
                        ));
                        row2_spans.push(ratatui::text::Span::styled("  ", hist_dim_style));
                    }

                    if let Some(hist) = state.history.get_item(
                        res.provider.cache_key(),
                        &res.id,
                        res.season,
                        res.episode,
                        Some(&res.title),
                    ) {
                        if hist.is_in_progress() {
                            let (filled, empty) = hist.progress_bar_parts(8);
                            let filled_style = if modal_active {
                                theme.muted
                            } else {
                                theme.accent.add_modifier(ratatui::style::Modifier::BOLD)
                            };
                            let mut progress_spans = vec![
                                ratatui::text::Span::styled(filled, filled_style),
                                ratatui::text::Span::styled(empty, hist_dim_style),
                            ];
                            let pct = hist
                                .progress_percentage()
                                .map(|p| format!(" {:.0}%", p))
                                .unwrap_or_default();
                            progress_spans.push(ratatui::text::Span::styled(pct, hist_text_style));

                            if let Some(r) = hist.formatted_remaining() {
                                progress_spans.push(ratatui::text::Span::styled(
                                    format!(" ({r})"),
                                    hist_dim_style,
                                ));
                            }

                            if use_three_rows {
                                row3_spans.extend(progress_spans);
                                row3_spans.push(ratatui::text::Span::styled("  ", hist_dim_style));
                                row3_spans.push(ratatui::text::Span::styled(
                                    format!("Watched {}", hist.formatted_relative_time()),
                                    hist_dim_style,
                                ));
                            } else {
                                row2_spans.extend(progress_spans);
                                row2_spans.push(ratatui::text::Span::styled("  ", hist_dim_style));
                            }
                        } else if hist.completed {
                            let comp_span = ratatui::text::Span::styled(
                                if state.basic_terminal {
                                    "[Completed]"
                                } else {
                                    "[✓ Completed]"
                                },
                                hist_dim_style,
                            );
                            if use_three_rows {
                                row3_spans.push(comp_span);
                                row3_spans.push(ratatui::text::Span::styled("  ", hist_dim_style));
                                row3_spans.push(ratatui::text::Span::styled(
                                    format!("Watched {}", hist.formatted_relative_time()),
                                    hist_dim_style,
                                ));
                            } else {
                                row2_spans.push(comp_span);
                                row2_spans.push(ratatui::text::Span::styled("  ", hist_dim_style));
                            }
                        }
                    }
                    row2_spans.push(crate::tui::widgets::badge::provider_badge_span(
                        res.provider,
                        theme,
                        state.basic_terminal,
                        modal_active,
                    ));
                } else {
                    let matching_meta = state
                        .search_preview
                        .as_ref()
                        .filter(|m| m.id.value == res.id && m.id.provider == res.provider)
                        .or_else(|| state.preview_cache.peek(&res.id));
                    if let Some(r) = matching_meta.and_then(|m| m.imdb_rating.as_deref()) {
                        let star = if state.basic_terminal { "* " } else { "★ " };
                        row2_spans.push(ratatui::text::Span::styled(
                            star,
                            if modal_active {
                                theme.muted
                            } else {
                                theme.rating
                            },
                        ));
                        row2_spans.push(ratatui::text::Span::styled(
                            r,
                            if modal_active {
                                theme.muted
                            } else {
                                theme.text
                            },
                        ));
                        row2_spans.push(ratatui::text::Span::styled(
                            "  ",
                            if modal_active {
                                theme.muted
                            } else {
                                theme.text_dim
                            },
                        ));
                    }
                    let has_year = res.release_year != "Unknown" && !res.release_year.is_empty();
                    if has_year {
                        row2_spans.push(ratatui::text::Span::styled(
                            &res.release_year,
                            if modal_active {
                                theme.muted
                            } else {
                                theme.text
                            },
                        ));
                        row2_spans.push(ratatui::text::Span::styled(
                            "  ",
                            if modal_active {
                                theme.muted
                            } else {
                                theme.text_dim
                            },
                        ));
                    }

                    if text_area.width >= 36 || !has_year {
                        row2_spans.push(ratatui::text::Span::styled(
                            &type_tag,
                            if modal_active {
                                theme.muted
                            } else {
                                theme.text
                            },
                        ));
                    }

                    if !state.is_tv_mode {
                        row3_spans.push(crate::tui::widgets::badge::provider_badge_span(
                            res.provider,
                            theme,
                            state.basic_terminal,
                            modal_active,
                        ));
                    }

                    if let Some(meta) = matching_meta {
                        if is_selected {
                            let genre_buf = meta.genres.join(", ");
                            if !genre_buf.is_empty() {
                                row3_spans.push(ratatui::text::Span::styled(
                                    "  ",
                                    if modal_active {
                                        theme.muted
                                    } else {
                                        theme.text_dim
                                    },
                                ));
                                let available_w = (text_area.width as usize).saturating_sub(
                                    crate::tui::text::width(res.provider.label()) + 6,
                                );
                                let g_trunc =
                                    crate::tui::text::truncate_width(&genre_buf, available_w)
                                        .into_owned();
                                row3_spans.push(ratatui::text::Span::styled(
                                    g_trunc,
                                    if modal_active {
                                        theme.muted
                                    } else {
                                        theme.subtext1
                                    },
                                ));
                            }
                        }
                    } else if is_selected && state.preview_loading {
                        let dots = match (state.tick_count / 4) % 4 {
                            0 => "",
                            1 => ".",
                            2 => "..",
                            _ => "...",
                        };
                        let load_style = if modal_active {
                            theme.muted
                        } else {
                            theme.text_dim
                        };
                        row3_spans.push(ratatui::text::Span::styled("  ", load_style));
                        row3_spans.push(ratatui::text::Span::styled(
                            format!("Loading{dots}"),
                            load_style,
                        ));
                    }
                }

                if row2_rect.height > 0 && row2_spans.len() > 1 {
                    frame.render_widget(
                        Paragraph::new(ratatui::text::Line::from(row2_spans)),
                        row2_rect,
                    );
                }

                if row3_rect.height > 0 && row3_spans.len() > 1 {
                    frame.render_widget(
                        Paragraph::new(ratatui::text::Line::from(row3_spans)),
                        row3_rect,
                    );
                }
            }

            let cols = (metrics.columns as usize).max(1);
            let total_rows = state.search_results.len().div_ceil(cols);
            let viewport_rows = metrics.visible_items.div_ceil(cols);
            let current_row = state.result_scroll / cols;
            if !modal_active {
                crate::tui::widgets::render_scrollbar(
                    frame,
                    results_chunk,
                    total_rows,
                    viewport_rows,
                    current_row,
                    theme,
                    state.basic_terminal,
                );
            }
        } else {
            render_search_state(frame, results_chunk, state, theme, view);
        }
    }

    if !state.tv_config_popup
        && !state.addon_manager_popup
        && !state.show_settings_popup
        && !state.show_help
    {
        render_search_suggestions(frame, area, search_bar_area, state, theme, view);
    }
    if !state.addon_manager_popup {
        render_provider_popup(frame, area, search_bar_area, state, theme);
    }
    if state.tv_config_popup {
        if state.tv_preset_picker_mode != crate::tui::state::TvPresetPickerMode::None {
            let (title, labels): (&str, Vec<String>) = match state.tv_preset_picker_mode {
                crate::tui::state::TvPresetPickerMode::Languages => (
                    "Live TV Languages (iptv-org)",
                    crate::providers::tv::presets::builtin_language_presets()
                        .into_iter()
                        .map(|p| p.name)
                        .collect(),
                ),
                crate::tui::state::TvPresetPickerMode::Countries => (
                    "Live TV Countries (iptv-org)",
                    state
                        .tv_countries
                        .iter()
                        .map(|c| c.display_label())
                        .collect(),
                ),
                crate::tui::state::TvPresetPickerMode::None => ("", Vec::new()),
            };
            let longest = labels
                .iter()
                .map(|l| crate::tui::text::width(l))
                .max()
                .unwrap_or(32)
                .max(32);
            let popup_area = crate::tui::overlay::tv_config_layout(
                area,
                longest,
                labels.len().min(14),
                false,
            );
            let inner_area =
                crate::tui::widgets::ModalFrame::new(title, theme, state.basic_terminal)
                    .render(frame, popup_area, area);
            let name_budget = (inner_area.width as usize).saturating_sub(6).max(8);
            let items: Vec<ratatui::widgets::ListItem> = labels
                .iter()
                .enumerate()
                .map(|(idx, label)| {
                    let is_sel = idx == state.tv_preset_selected;
                    let style = if is_sel {
                        theme.text.add_modifier(ratatui::style::Modifier::BOLD)
                    } else {
                        theme.text
                    };
                    let truncated = crate::tui::text::truncate_middle_width(label, name_budget);
                    ratatui::widgets::ListItem::new(ratatui::text::Line::from(vec![
                        ratatui::text::Span::raw("  "),
                        ratatui::text::Span::styled("+ ", theme.sapphire),
                        ratatui::text::Span::styled(truncated, style),
                        ratatui::text::Span::raw("  "),
                    ]))
                })
                .collect();
            let list = ratatui::widgets::List::new(items)
                .highlight_style(crate::tui::overlay::selection_style(
                    theme,
                    state.basic_terminal,
                ))
                .highlight_symbol("");
            let mut list_state = ratatui::widgets::ListState::default();
            if !labels.is_empty() {
                list_state.select(Some(state.tv_preset_selected.min(labels.len() - 1)));
            }
            frame.render_stateful_widget(list, inner_area, &mut list_state);
        } else {
            let rows = state.tv_manager_rows();
            let total_rows = rows.len();
            let longest_source_width = state
                .tv_playlists
                .iter()
                .map(|source| crate::tui::text::width(&source.display_label()))
                .max()
                .unwrap_or(34)
                .max(34);
            let popup_area = crate::tui::overlay::tv_config_layout(
                area,
                longest_source_width,
                total_rows,
                state.tv_input_active,
            );
            let title = if state.tv_input_active {
                "Add Custom TV URL / File"
            } else {
                "Live TV Sources"
            };
            let inner_area =
                crate::tui::widgets::ModalFrame::new(title, theme, state.basic_terminal)
                    .render(frame, popup_area, area);

            if state.tv_input_active {
                crate::tui::widgets::render_single_line_input(
                    frame,
                    inner_area,
                    "Enter M3U URL or local file path:",
                    &state.tv_input_buffer,
                    theme,
                    state.basic_terminal,
                );
            } else {
                let mut items = Vec::with_capacity(rows.len());
                let name_budget = (inner_area.width as usize).saturating_sub(6).max(8);

                for (row_idx, row) in rows.iter().enumerate() {
                    let is_selected = state.tv_manager_selected == row_idx;
                    let text_style = if is_selected {
                        theme.text.add_modifier(ratatui::style::Modifier::BOLD)
                    } else {
                        theme.text
                    };
                    let action_style = if is_selected {
                        theme.text.add_modifier(ratatui::style::Modifier::BOLD)
                    } else {
                        theme.sapphire
                    };

                    let item = match row {
                        crate::tui::state::TvManagerRow::Playlist(idx) => {
                            let label = state
                                .tv_playlists
                                .get(*idx)
                                .map(|s| s.display_label())
                                .unwrap_or_default();
                            let prefix = if state.basic_terminal { "* " } else { "✓ " };
                            let prefix_style =
                                theme.success.add_modifier(ratatui::style::Modifier::BOLD);
                            let truncated =
                                crate::tui::text::truncate_middle_width(&label, name_budget);
                            ratatui::widgets::ListItem::new(ratatui::text::Line::from(vec![
                                ratatui::text::Span::raw("  "),
                                ratatui::text::Span::styled(prefix, prefix_style),
                                ratatui::text::Span::styled(truncated, text_style),
                                ratatui::text::Span::raw("  "),
                            ]))
                        }
                        crate::tui::state::TvManagerRow::BrowseLanguages => {
                            ratatui::widgets::ListItem::new(ratatui::text::Line::from(vec![
                                ratatui::text::Span::raw("  "),
                                ratatui::text::Span::styled("+ ", action_style),
                                ratatui::text::Span::styled(
                                    "Add language preset (iptv-org)",
                                    action_style,
                                ),
                                ratatui::text::Span::raw("  "),
                            ]))
                        }
                        crate::tui::state::TvManagerRow::BrowseCountries => {
                            ratatui::widgets::ListItem::new(ratatui::text::Line::from(vec![
                                ratatui::text::Span::raw("  "),
                                ratatui::text::Span::styled("+ ", action_style),
                                ratatui::text::Span::styled(
                                    "Add country preset (iptv-org)",
                                    action_style,
                                ),
                                ratatui::text::Span::raw("  "),
                            ]))
                        }
                        crate::tui::state::TvManagerRow::RefreshAll => {
                            ratatui::widgets::ListItem::new(ratatui::text::Line::from(vec![
                                ratatui::text::Span::raw("  "),
                                ratatui::text::Span::styled("↻ ", action_style),
                                ratatui::text::Span::styled("Refresh channels", action_style),
                                ratatui::text::Span::raw("  "),
                            ]))
                        }
                        crate::tui::state::TvManagerRow::ToggleHealthCheck => {
                            let label = if state.tv_config.hide_dead_streams {
                                "Hide dead streams: ON"
                            } else {
                                "Hide dead streams: OFF"
                            };
                            ratatui::widgets::ListItem::new(ratatui::text::Line::from(vec![
                                ratatui::text::Span::raw("  "),
                                ratatui::text::Span::styled("• ", action_style),
                                ratatui::text::Span::styled(label, text_style),
                                ratatui::text::Span::raw("  "),
                            ]))
                        }
                        crate::tui::state::TvManagerRow::AddPlaylist => {
                            ratatui::widgets::ListItem::new(ratatui::text::Line::from(vec![
                                ratatui::text::Span::raw("  "),
                                ratatui::text::Span::styled("+ ", action_style),
                                ratatui::text::Span::styled("Add custom URL / file", action_style),
                                ratatui::text::Span::raw("  "),
                            ]))
                        }
                    };
                    items.push(item);
                }

                let list = ratatui::widgets::List::new(items)
                    .highlight_style(crate::tui::overlay::selection_style(
                        theme,
                        state.basic_terminal,
                    ))
                    .highlight_symbol("");

                let mut list_state = ratatui::widgets::ListState::default();
                list_state.select(Some(state.tv_manager_selected));
                frame.render_stateful_widget(list, inner_area, &mut list_state);
            }
        }
    }

    if state.addon_manager_popup {
        let popup_area = crate::tui::overlay::addon_manager_layout(
            area,
            state.installed_addons.len(),
            state.max_addon_name_width(),
            state.addon_input_active,
        );
        let title = if state.addon_input_active {
            "Add Addon Manifest"
        } else {
            "Addons"
        };
        let inner_area = crate::tui::widgets::ModalFrame::new(title, theme, state.basic_terminal)
            .render(frame, popup_area, area);

        if state.addon_input_active {
            crate::tui::widgets::render_single_line_input(
                frame,
                inner_area,
                "Enter Addon Manifest URL:",
                &state.addon_input_buffer,
                theme,
                state.basic_terminal,
            );
        } else {
            let mut items = Vec::with_capacity(state.installed_addons.len() + 1);

            for (idx, a) in state.installed_addons.iter().enumerate() {
                let is_selected = state.addon_manager_selected == idx;
                let (prefix, prefix_style) = if a.enabled {
                    if state.basic_terminal {
                        (
                            "* ",
                            theme.success.add_modifier(ratatui::style::Modifier::BOLD),
                        )
                    } else {
                        (
                            "✓ ",
                            theme.success.add_modifier(ratatui::style::Modifier::BOLD),
                        )
                    }
                } else {
                    ("  ", theme.text_dim)
                };
                let name_style = if is_selected {
                    theme.text.add_modifier(ratatui::style::Modifier::BOLD)
                } else if a.enabled {
                    theme.text
                } else {
                    theme.text_dim
                };
                let name_budget = (inner_area.width as usize).saturating_sub(6).max(8);
                let truncated_name = crate::tui::text::truncate_width(&a.name, name_budget);
                let item = ratatui::widgets::ListItem::new(ratatui::text::Line::from(vec![
                    ratatui::text::Span::raw("  "),
                    ratatui::text::Span::styled(prefix, prefix_style),
                    ratatui::text::Span::styled(truncated_name.into_owned(), name_style),
                    ratatui::text::Span::raw("  "),
                ]));
                items.push(item);
            }

            let is_add_selected = state.addon_manager_selected == state.installed_addons.len();
            let add_style = if is_add_selected {
                theme.text.add_modifier(ratatui::style::Modifier::BOLD)
            } else {
                theme.sapphire
            };
            let add_prefix_style = if is_add_selected {
                theme.text.add_modifier(ratatui::style::Modifier::BOLD)
            } else {
                theme.sapphire
            };
            let add_item = ratatui::widgets::ListItem::new(ratatui::text::Line::from(vec![
                ratatui::text::Span::raw("  "),
                ratatui::text::Span::styled("+ ", add_prefix_style),
                ratatui::text::Span::styled("Add manifest URL", add_style),
                ratatui::text::Span::raw("  "),
            ]));
            items.push(add_item);

            let list = ratatui::widgets::List::new(items)
                .highlight_style(crate::tui::overlay::selection_style(
                    theme,
                    state.basic_terminal,
                ))
                .highlight_symbol("");

            let mut list_state = ratatui::widgets::ListState::default();
            list_state.select(Some(state.addon_manager_selected));
            frame.render_stateful_widget(list, inner_area, &mut list_state);
        }
    }

    if state.show_browse_popup {
        let raw_labels: Vec<String> =
            if state.active_provider == crate::providers::models::ProviderKind::Addons {
                crate::providers::addons::models::curated_catalog_presets(&state.installed_addons)
                    .into_iter()
                    .map(|target| target.label)
                    .collect()
            } else {
                crate::tui::state::BrowsePreset::ALL
                    .iter()
                    .map(|preset| preset.label().to_string())
                    .collect()
            };

        let raw_items: Vec<String> = raw_labels
            .iter()
            .map(|label| {
                let (_, spacing) = crate::tui::overlay::browse_category_badge(label, theme);
                let badge_str = crate::tui::overlay::browse_category_badge_text(label);
                format!("  {badge_str}{spacing}{label}  ")
            })
            .collect();

        let lines: Vec<Line> = raw_labels
            .iter()
            .map(|label| {
                let (badge, spacing) = crate::tui::overlay::browse_category_badge(label, theme);
                Line::from(vec![
                    Span::raw("  "),
                    badge,
                    Span::raw(spacing),
                    Span::styled(label.to_string(), theme.text),
                    Span::raw("  "),
                ])
            })
            .collect();

        let popup = crate::tui::overlay::browse_picker_layout(area, &raw_items, 36);
        crate::tui::overlay::picker_with_lines_at(
            frame,
            area,
            popup,
            &lines,
            &raw_items,
            &mut state.browse_list_state,
            crate::tui::overlay::PickerSpec {
                title: "Browse",
                confirm_label: "Open",
                minimum_width: 36,
                show_counter: true,
            },
            theme,
            state.basic_terminal,
        );
    }
}
include!("popups.rs");

#[cfg(test)]
mod tests;
