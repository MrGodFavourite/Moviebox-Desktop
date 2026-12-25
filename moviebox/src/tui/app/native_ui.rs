//! State mirror for the native Android screens.
//!
//! The terminal UI stays the single source of truth for search, details, streams
//! and playback. After a draw, a small JSON snapshot is written to `ui.json`
//! (only when it changed). Native actions come back through `ui-cmd.txt`,
//! announced by the F12 key so nothing has to poll.

use super::App;
use crate::providers::models::ProviderKind;
use crate::tui::action::Action;
use crate::tui::state::{
    DetailsPane, HomeDeckTab, HomeTopFocus, InputMode, Screen, SettingsCategory,
    settings_player_label,
};
use crate::tui::widgets::extract_nuvio_badges;
use serde_json::{Value, json};

const TRENDING_TAB: &str = "2";
const MAX_ITEMS: usize = 120;

fn row(label: &str, value: &str) -> Value {
    json!({ "label": label, "value": value })
}

fn list(title: &str, rows: Vec<Value>, selected: Option<usize>) -> Value {
    json!({ "kind": "list", "title": title, "rows": rows, "selected": selected.unwrap_or(0) })
}

fn on_off(on: bool) -> &'static str {
    if on { "On" } else { "Off" }
}

fn image_ref(id: &str, url: Option<&str>) -> Value {
    match crate::cache::find_cached_image_path(id) {
        Some(path) => Value::String(path.to_string_lossy().into_owned()),
        None => url.map_or(Value::Null, |u| Value::String(u.to_string())),
    }
}

impl App {
    pub(super) fn native_ui_visible(&self) -> bool {
        let s = &self.state;
        // Text entry and Live TV stay in the terminal.
        !(s.is_tv_mode
            || s.input_mode == InputMode::Editing
            || s.settings_download_dir_input.is_some()
            || (s.has_active_modal() && self.native_popup().is_none()))
    }

    /// Popups the native screens can draw themselves, so opening one does not
    /// drop the user into the terminal. Keys still go to the terminal, so the
    /// order here must match the priority in `handle_key`.
    fn native_popup(&self) -> Option<Value> {
        let s = &self.state;
        if s.show_help {
            return Some(self.native_help());
        }
        if s.show_provider_popup {
            let rows = s
                .available_providers()
                .iter()
                .map(|p| row(p.label(), ""))
                .collect();
            return Some(list("Provider", rows, s.provider_list_state.selected()));
        }
        if s.show_browse_popup {
            let rows = if s.active_provider == ProviderKind::Addons {
                crate::providers::addons::models::curated_catalog_presets(&s.installed_addons)
                    .iter()
                    .map(|target| row(&target.label, ""))
                    .collect()
            } else {
                crate::tui::state::BrowsePreset::ALL
                    .iter()
                    .map(|preset| row(preset.label(), ""))
                    .collect()
            };
            return Some(list("Browse", rows, s.browse_list_state.selected()));
        }
        if s.player_picker_popup {
            let rows = s
                .available_players
                .iter()
                .map(|k| row(k.label(), ""))
                .collect();
            return Some(list("Player", rows, s.player_picker_state.selected()));
        }
        if s.show_sources_popup {
            let rows = ProviderKind::ENABLED
                .iter()
                .map(|p| row(p.label(), on_off(s.provider_enabled(*p))))
                .collect();
            return Some(list("Streaming Sources", rows, s.sources_list_state.selected()));
        }
        if s.show_theme_popup {
            let rows = crate::tui::theme::AVAILABLE_THEMES
                .iter()
                .map(|name| row(name, ""))
                .collect();
            return Some(list("Theme", rows, s.theme_list_state.selected()));
        }
        if s.show_settings_popup {
            // Typing a folder path needs the terminal and its keyboard.
            if s.settings_download_dir_input.is_some() {
                return None;
            }
            return Some(self.native_settings());
        }
        if s.addon_manager_popup {
            // The core only reads these keys on Home, outside text entry.
            if s.addon_input_active || s.active_screen != Screen::Home {
                return None;
            }
            let mut rows: Vec<Value> = s
                .installed_addons
                .iter()
                .map(|a| row(&a.name, on_off(a.enabled)))
                .collect();
            rows.push(row("Add addon URL", ""));
            return Some(list("Addons", rows, Some(s.addon_manager_selected)));
        }
        if s.tv_config_popup {
            return None;
        }
        if s.show_overview_modal {
            if s.active_screen != Screen::Details {
                return None;
            }
            return Some(json!({
                "kind": "text",
                "title": s.overview_modal_title,
                "lines": s.overview_modal_content.lines().collect::<Vec<_>>(),
            }));
        }
        if s.subtitle_popup || s.is_download_subtitle_popup {
            let rows = s
                .subtitle_list
                .iter()
                .map(|(name, _)| row(&crate::tui::text::format_subtitle_label(name), ""))
                .collect();
            return Some(list("Subtitles", rows, s.subtitle_list_state.selected()));
        }
        None
    }

    fn native_help(&self) -> Value {
        let (left, right) =
            crate::tui::screens::help::build_help_columns(&self.state, &self.theme);
        let mut lines = vec![
            "TV remote: OK selects, hold OK opens the menu, Back closes.".to_string(),
            String::new(),
        ];
        for line in left.iter().chain(right.iter()) {
            lines.push(line.spans.iter().map(|x| x.content.as_ref()).collect());
        }
        json!({ "kind": "text", "title": "Help", "lines": lines })
    }

    /// Same rows, in the same order, as `widgets/settings.rs`.
    fn native_settings(&self) -> Value {
        let s = &self.state;
        let rows = match s.settings_category {
            SettingsCategory::General => {
                let player = s
                    .default_player
                    .as_deref()
                    .filter(|k| !k.is_empty() && *k != "auto")
                    .or_else(|| s.available_players.first().map(|p| p.config_key()));
                let folder = s
                    .download_dir
                    .as_ref()
                    .map(crate::logging::sanitize_path)
                    .unwrap_or_else(|| {
                        crate::logging::sanitize_path(crate::service::resolve_download_dir(None))
                    });
                let compat = if s.moviebox_extended_compat {
                    "Extended"
                } else {
                    "Classic"
                };
                vec![
                    row("Automatic Updates", on_off(s.auto_update)),
                    row("Default Media Player", settings_player_label(player)),
                    row("Download Folder", &folder),
                    row("MovieBox Compatibility", compat),
                ]
            }
            SettingsCategory::ContentModes => {
                let enabled = ProviderKind::ENABLED
                    .iter()
                    .filter(|p| s.provider_enabled(**p))
                    .count();
                vec![
                    row("Streaming Mode", on_off(s.streaming_enabled)),
                    row("Streaming Sources", &format!("{enabled} Active")),
                    row("Live TV Mode", on_off(s.tv_enabled)),
                ]
            }
            SettingsCategory::Appearance => {
                let theme = if s.active_theme_kind.is_empty() {
                    "Mocha"
                } else {
                    s.active_theme_kind.as_str()
                };
                vec![row("Theme", theme)]
            }
            SettingsCategory::StorageInfo => vec![
                row("Check for Updates", "Check"),
                row("Re-check BDIX Network", "Run"),
                row("Clear Disk Cache", "Purge"),
                row("Clear Watch History", "Clear"),
                row("GitHub Repository", "Open"),
            ],
        };
        let tabs: Vec<&str> = SettingsCategory::ALL.iter().map(|c| c.title()).collect();
        let tab = SettingsCategory::ALL
            .iter()
            .position(|c| *c == s.settings_category)
            .unwrap_or(0);
        let mut popup = list("Settings", rows, Some(s.settings_selected_row));
        popup["tabs"] = json!(tabs);
        popup["tab"] = json!(tab);
        popup
    }

    /// Loads the trending row once whenever the home screen is empty.
    fn ensure_native_home_row(&mut self) {
        if !self.state.search_results.is_empty() {
            self.state.native_home_requested = false;
            return;
        }
        if self.state.native_home_requested
            || self.state.is_loading
            || self.state.active_screen != Screen::Home
            || self.state.active_provider != ProviderKind::MovieBox
            || !self.state.search_query.trim().is_empty()
            || !self.native_ui_visible()
        {
            return;
        }
        self.state.native_home_requested = true;
        self.action_sender
            .send(Action::FetchHomepage {
                tab_id: TRENDING_TAB.to_string(),
                page: 1,
            })
            .ok();
    }

    fn native_snapshot(&self) -> Value {
        let s = &self.state;
        let visible = self.native_ui_visible();
        if !visible {
            return json!({ "visible": false });
        }
        let providers: Vec<&str> = s.available_providers().iter().map(|p| p.label()).collect();
        let note = s
            .notifications
            .back()
            .map(|n| json!({ "title": n.title, "message": n.message }));
        let mut root = json!({
            "visible": true,
            "screen": if s.active_screen == Screen::Details { "details" } else { "home" },
            "provider": s.active_provider.label(),
            "providers": providers,
            "loading": s.is_loading,
            "resolving": s.is_resolving_playback,
            "status": if s.status_timer > 0 { s.status_message.as_str() } else { "" },
            "note": note,
            "popup": self.native_popup(),
            // Whole percent only: speed and ETA changes would rewrite the file constantly.
            "download": s.download_progress.map(|p| json!({
                "progress": p.floor(),
                "title": s.download_title,
            })),
        });
        if s.active_screen == Screen::Details {
            root["details"] = self.native_details();
        } else {
            root["home"] = self.native_home();
        }
        root
    }

    fn native_home(&self) -> Value {
        let s = &self.state;
        let continue_watching: Vec<Value> = s
            .continue_watching_items()
            .iter()
            .map(|i| {
                json!({
                    "title": i.title,
                    "year": i.release_year,
                    "series": i.stype == 2,
                    "season": i.season,
                    "episode": i.episode,
                    "progress": i.progress_percentage(),
                    "image": image_ref(&i.subject_id, i.cover_url.as_deref()),
                })
            })
            .collect();
        let favorites: Vec<Value> = s
            .favorites_landing_items()
            .iter()
            .map(|i| {
                json!({
                    "title": i.title,
                    "year": i.release_year,
                    "series": i.stype == 2,
                    "image": image_ref(&i.subject_id, i.cover_url.as_deref()),
                })
            })
            .collect();
        let results: Vec<Value> = s
            .search_results
            .iter()
            .take(MAX_ITEMS)
            .map(|r| {
                let preview = s.preview_cache.peek(&r.id);
                json!({
                    "title": r.title,
                    "year": r.release_year,
                    "series": r.stype == 2,
                    "image": image_ref(&r.id, r.cover_url.as_deref()),
                    "rating": preview.and_then(|p| p.imdb_rating.as_deref()),
                    "duration": preview.and_then(|p| p.duration.as_deref()),
                    "genres": preview.map(|p| p.genres.join(", ")),
                })
            })
            .collect();
        let query = s.search_query.trim();
        let title = if query.eq_ignore_ascii_case("/favorites") {
            "Favorites".to_string()
        } else if query.eq_ignore_ascii_case("/history") {
            "Watch History".to_string()
        } else if !query.is_empty() {
            format!("Results for \u{201c}{query}\u{201d}")
        } else if s.is_homepage_mode {
            "Trending Now".to_string()
        } else {
            "Results".to_string()
        };
        json!({
            "query": query,
            "title": title,
            "trending": s.is_homepage_mode && query.is_empty(),
            "continueWatching": continue_watching,
            "favorites": favorites,
            "results": results,
            "error": s.search_error,
        })
    }

    fn native_details(&self) -> Value {
        let s = &self.state;
        let Some(d) = s.selected_details.as_ref() else {
            return Value::Null;
        };
        let id = s
            .active_subject_id
            .as_deref()
            .unwrap_or(d.id.value.as_str());
        let seasons: Vec<usize> = s.available_seasons.iter().map(|x| x.number).collect();
        let season_index = s.season_list_state.selected().unwrap_or(0);
        let episodes: Vec<usize> = s
            .available_episode_numbers
            .get(season_index)
            .cloned()
            .unwrap_or_default();
        let languages: Vec<&str> = d.dubs.iter().map(|x| x.label.as_str()).collect();
        let streams: Vec<Value> = s
            .visible_resources()
            .iter()
            .enumerate()
            .map(|(idx, r)| {
                let badges = extract_nuvio_badges(r);
                let server = r.source_label();
                let addon = crate::providers::addons::extract_addon_name_from_label(server);
                let addon = if addon.is_empty() { server } else { addon };
                json!({
                    "index": idx,
                    "resolution": badges.resolution,
                    "codec": badges.codec,
                    "source": badges.source,
                    "hdr": badges.hdr,
                    "imax": crate::providers::moviebox::title::has_imax_tag(&r.filename)
                        || crate::providers::moviebox::title::has_imax_tag(server),
                    "language": badges.language,
                    "size": r.size_bytes,
                    "server": server,
                    "addon": addon,
                    "https": r.direct_url().is_some_and(|u| u.starts_with("https://")),
                })
            })
            .collect();
        json!({
            "title": d.title,
            "year": d.year,
            "duration": d.duration,
            "rating": d.imdb_rating,
            "genres": d.genres,
            "description": d.description,
            "image": image_ref(id, d.poster_url.as_deref()),
            "series": d.is_series(),
            "favorite": s.is_selected_details_favorited(),
            "seasons": seasons,
            "seasonIndex": season_index,
            "episodes": episodes,
            "episodeIndex": s.episode_list_state.selected().unwrap_or(0),
            "languages": languages,
            "languageIndex": s.language_list_state.selected().unwrap_or(0),
            "streams": streams,
            "streamIndex": s.resource_list_state.selected().unwrap_or(0),
            "fetching": s.is_fetching_streams,
            "error": s.details_error.as_ref().or(s.stream_error.as_ref()),
        })
    }

    /// Writes `ui.json` and signals the wrapper through the window title.
    pub(super) fn sync_native_ui(&mut self) {
        self.ensure_native_home_row();
        let payload = self.native_snapshot().to_string();
        if payload == self.state.native_ui_last {
            return;
        }
        let Ok(files_dir) = std::env::var("MOVIEBOX_FILES") else {
            return;
        };
        let target = std::path::PathBuf::from(files_dir).join("ui.json");
        let tmp = target.with_extension("json.tmp");
        if std::fs::write(&tmp, &payload).is_ok() && std::fs::rename(&tmp, &target).is_ok() {
            self.state.native_ui_last = payload;
            self.state.native_ui_seq = self.state.native_ui_seq.wrapping_add(1);
            let title = format!("mb:ui:{}", self.state.native_ui_seq);
            let _ = crossterm::execute!(std::io::stdout(), crossterm::terminal::SetTitle(title));
        }
    }

    pub(super) fn run_native_commands(&mut self) {
        let Ok(files_dir) = std::env::var("MOVIEBOX_FILES") else {
            return;
        };
        let cmds_dir = std::path::PathBuf::from(&files_dir).join("ui-cmds");
        let mut entries: Vec<std::path::PathBuf> = std::fs::read_dir(&cmds_dir)
            .ok()
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok().map(|entry| entry.path()))
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("cmd"))
            .collect();
        entries.sort();

        let mut ran_any = false;
        for path in entries {
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            let _ = std::fs::remove_file(&path);
            for line in text.lines() {
                if !line.trim().is_empty() {
                    self.run_native_command(line);
                    ran_any = true;
                }
            }
        }
        if ran_any {
            self.state.dirty = true;
            self.state.native_dirty = true;
        }
    }

    fn clear_native_focus(&mut self) {
        self.state.input_mode = InputMode::Normal;
        self.state.home_top_focus = HomeTopFocus::None;
        self.state.discover_focus = None;
        self.state.favorites_focus = false;
    }

    /// Selects a home card in the same way D-pad navigation would.
    fn select_native_card(&mut self, row: &str, index: usize) -> bool {
        self.clear_native_focus();
        match row {
            "cw" | "fav" => {
                self.state.home_deck_tab = if row == "cw" {
                    HomeDeckTab::ContinueWatching
                } else {
                    HomeDeckTab::Favorites
                };
                self.state.favorites_focus = true;
                self.state.favorites_landing_state.select(Some(index));
                true
            }
            "results" if index < self.state.search_results.len() => {
                self.state.search_list_state.select(Some(index));
                true
            }
            _ => false,
        }
    }

    fn run_native_command(&mut self, line: &str) {
        let (name, arg) = line.split_once(' ').unwrap_or((line, ""));
        let index = arg.trim().parse::<usize>().unwrap_or(0);
        match name {
            "open" | "preview" | "favorite-card" => {
                let Some((row, idx)) = arg.split_once(' ') else {
                    return;
                };
                let Ok(idx) = idx.trim().parse::<usize>() else {
                    return;
                };
                if self.state.active_screen != Screen::Home || !self.select_native_card(row, idx) {
                    return;
                }
                if name == "favorite-card" {
                    self.action_sender.send(Action::ToggleFavorite).ok();
                } else if name == "preview" {
                    if let Some(res) = self.state.search_results.get(idx)
                        && row == "results"
                    {
                        self.action_sender
                            .send(Action::FetchPreview(res.id.clone()))
                            .ok();
                        self.trigger_next_page_if_needed();
                    }
                } else if row == "cw" {
                    self.open_continue_watching(idx);
                } else if row == "fav" {
                    self.open_favorite(idx);
                } else {
                    self.action_sender.send(Action::Submit).ok();
                }
            }
            "search" => {
                let query = arg.trim();
                if query.is_empty() {
                    return;
                }
                self.clear_native_focus();
                self.state.active_screen = Screen::Home;
                if query.starts_with('/') {
                    self.state.search_query.clear();
                } else {
                    self.state.search_query.set_content(query);
                    self.state.is_loading = true;
                    self.state.has_search_settled = false;
                    self.state.search_error = None;
                }
                self.state.search_list_state.select(None);
                self.action_sender
                    .send(Action::Search {
                        query: query.to_string(),
                        force_refresh: false,
                    })
                    .ok();
            }
            "home" => {
                self.clear_native_focus();
                self.state.active_screen = Screen::Home;
                self.state.clear_details_state();
                self.state.clear_search_state();
                self.state.is_loading = false;
                self.state.native_home_requested = false;
            }
            "provider" => {
                if let Some(provider) = ProviderKind::parse(arg) {
                    self.state.native_home_requested = false;
                    self.switch_provider(provider);
                }
            }
            "browse" => {
                self.action_sender.send(Action::ShowBrowseMenu).ok();
            }
            "settings" => {
                self.action_sender.send(Action::ToggleSettingsPopup).ok();
            }
            "addons" => {
                // The addon list only takes remote keys on Home.
                self.state.active_screen = Screen::Home;
                self.action_sender.send(Action::ShowAddonManager).ok();
            }
            "favorites" => {
                self.action_sender.send(Action::ShowFavorites).ok();
            }
            "favorite" => {
                self.action_sender.send(Action::ToggleFavorite).ok();
            }
            "play" | "download" if self.state.active_screen == Screen::Details => {
                if index >= self.state.visible_resources().len() {
                    return;
                }
                self.state.details_pane = DetailsPane::Streams;
                self.state.resource_list_state.select(Some(index));
                let action = if name == "play" {
                    Action::PlayStream
                } else {
                    Action::DownloadEpisode
                };
                self.action_sender.send(action).ok();
            }
            "season" if index < self.state.available_seasons.len() => {
                self.state.season_list_state.select(Some(index));
                self.state.episode_list_state.select(Some(0));
                self.trigger_episode_fetch();
                self.state.details_pane = DetailsPane::Streams;
            }
            "episode" => {
                self.state.episode_list_state.select(Some(index));
                self.trigger_episode_fetch();
                self.state.details_pane = DetailsPane::Streams;
            }
            "language" => {
                self.action_sender.send(Action::SelectLanguage(index)).ok();
            }
            _ => {}
        }
    }
}
