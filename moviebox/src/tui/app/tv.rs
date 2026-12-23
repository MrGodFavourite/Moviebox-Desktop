use super::App;
use crate::providers::tv::TvPlaylistSource;
use crate::tui::action::Action;
use crate::tui::state::TvPresetPickerMode;

impl App {
    pub(super) fn reset_transient_overlays(&mut self) {
        self.state.show_help = false;
        self.state.show_theme_popup = false;
        self.state.show_browse_popup = false;
        self.state.show_provider_popup = false;
        self.state.provider_list_state.select(None);
        self.state.show_settings_popup = false;
        self.state.settings_download_dir_input = None;
        self.state.player_picker_popup = false;
        self.state.settings_player_picker = false;

        self.state.subtitle_popup = false;
        self.state.is_download_subtitle_popup = false;
        self.state.pending_play_link = None;
        self.state.pending_playback_source = None;
        self.state.subtitle_list.clear();
        self.state.subtitle_list_state.select(None);
        self.state.is_resolving_playback = false;
        self.state.is_waiting_for_download_stream = false;
        self.state.tv_input_active = false;
        self.state.tv_input_buffer.clear();
        self.state.tv_input_is_file = false;
        self.state.tv_preset_picker_mode = TvPresetPickerMode::None;
        self.state.tv_preset_selected = 0;
        self.state.show_overview_modal = false;
        self.state.overview_modal_scroll = 0;
    }

    pub(super) fn reset_mode_state(&mut self) {
        self.state
            .fetch_cancel
            .store(true, std::sync::atomic::Ordering::SeqCst);
        self.state.fetch_cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.state.provider_generation = self.state.provider_generation.wrapping_add(1);
        self.state.active_preview_request = self.state.active_preview_request.wrapping_add(1);
        self.state.active_search_request = self.state.active_search_request.wrapping_add(1);
        self.state.active_details_request = self.state.active_details_request.wrapping_add(1);
        self.state.active_resource_request = self.state.active_resource_request.wrapping_add(1);
        self.state.tick_count = 0;
        self.reset_transient_overlays();
        self.state.input_mode = crate::tui::state::InputMode::Normal;
        self.state.active_screen = crate::tui::state::Screen::Home;
        self.state.is_loading = false;
        self.state.clear_search_state();
        self.state.clear_details_state();
    }

    pub(super) fn announce_mode(&mut self) {
        match self.state.mode() {
            crate::tui::state::AppMode::Streaming => {
                self.state.set_status_default(format!(
                    "Streaming mode active ({}).",
                    self.state.active_provider.label()
                ));
            }
            crate::tui::state::AppMode::Tv => {
                self.state.set_status_long("Loading TV playlists...");
            }
        }
    }

    pub(super) fn launch_tv_channel_by_url(&mut self, stream_url: &str, fallback_idx: usize) {
        let Some(pos) = self
            .state
            .tv_channels
            .iter()
            .position(|c| c.stream_url == stream_url)
        else {
            let source = crate::providers::models::PlaybackSource {
                provider: crate::providers::models::ProviderKind::MovieBox,
                url: stream_url.to_string(),
                headers: Vec::new(),
                subtitle: None,
                source_label: "Live TV".to_string(),
                max_height: None,
            };
            self.dispatch_playback_or_notify(source);
            return;
        };
        self.launch_tv_channel_at_index(pos, fallback_idx);
    }

    pub(super) fn launch_tv_channel_at_index(&mut self, channel_idx: usize, fallback_idx: usize) {
        let Some(channel) = self.state.tv_channels.get(channel_idx).cloned() else {
            return;
        };
        let urls = channel.all_stream_urls();
        let Some(chosen_url) = urls.get(fallback_idx).copied() else {
            return;
        };

        self.state.tv_active_channel_idx = Some(channel_idx);
        self.state.tv_active_fallback_idx = fallback_idx;
        self.state.tv_config.record_watched(&channel.stream_url);
        self.save_tv_playlists();

        let status = if fallback_idx == 0 {
            format!("Playing Live TV: {}", channel.name)
        } else {
            format!(
                "Playing backup stream ({}/{}) for {}",
                fallback_idx + 1,
                urls.len(),
                channel.name
            )
        };
        self.state.set_status_long(status);

        if cfg!(target_os = "android")
            || std::env::var("MOVIEBOX_GUI_HOST")
                .is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        {
            let toast_title = format!("mb:toast:{}", channel.name);
            let _ = crossterm::execute!(
                std::io::stdout(),
                crossterm::terminal::SetTitle(toast_title)
            );
        }

        let source = crate::providers::models::PlaybackSource {
            provider: crate::providers::models::ProviderKind::MovieBox,
            url: chosen_url.to_string(),
            headers: channel.headers.clone(),
            subtitle: None,
            source_label: format!("Live TV: {}", channel.name),
            max_height: None,
        };
        self.dispatch_playback_or_notify(source);
    }

    pub(super) async fn handle_tv(&mut self, action: Action) -> Option<()> {
        match action {
            Action::SwitchToTvMode => {
                if !self.state.is_tv_mode {
                    self.reset_mode_state();
                    self.state.set_mode(crate::tui::state::AppMode::Tv);
                    self.state.tv_config_popup = false;
                    self.state.tv_channels.clear();
                    self.announce_mode();
                    self.load_tv_playlists_from_config();
                    self.reload_tv_playlists();
                    if self.state.tv_playlists.is_empty() {
                        self.action_sender.send(Action::ShowTvConfig).ok();
                    }
                    self.persist_config();
                }
            }

            Action::ShowTvConfig => {
                if self.state.is_tv_mode {
                    self.reset_transient_overlays();
                    self.state.tv_config_popup = true;
                    self.state.input_mode = crate::tui::state::InputMode::Normal;
                    self.state.tv_manager_selected = 0;
                    self.state.tv_input_active = false;
                    self.state.tv_input_buffer.clear();
                    self.spawn_tv_countries_fetch();
                }
            }

            Action::TvPlaylistAdd(source) => {
                let source = source.trim().to_string();
                if !source.is_empty()
                    && !self
                        .state
                        .tv_playlists
                        .iter()
                        .any(|existing| existing.url == source)
                {
                    self.state
                        .tv_playlists
                        .push(TvPlaylistSource::from_url(source));
                    self.save_tv_playlists();
                    self.reload_tv_playlists();
                }
            }

            Action::TvPlaylistAddNamed(name, url) => {
                let url = url.trim().to_string();
                let name = name.trim().to_string();
                if !url.is_empty()
                    && !self
                        .state
                        .tv_playlists
                        .iter()
                        .any(|existing| existing.url == url)
                {
                    let label = if name.is_empty() {
                        crate::providers::tv::models::derive_playlist_label(&url)
                    } else {
                        name
                    };
                    self.state.tv_playlists.push(TvPlaylistSource {
                        name: label.clone(),
                        url,
                        builtin: false,
                    });
                    self.save_tv_playlists();
                    self.state
                        .set_status_default(format!("Added Live TV source: {label}"));
                    self.reload_tv_playlists();
                }
            }

            Action::TvPlaylistRemove(index) => {
                if index < self.state.tv_playlists.len() {
                    let removed = self.state.tv_playlists.remove(index);
                    let total_rows = self.state.tv_manager_rows().len();
                    if self.state.tv_manager_selected >= total_rows {
                        self.state.tv_manager_selected = total_rows.saturating_sub(1);
                    }
                    self.save_tv_playlists();
                    self.state
                        .set_status_default(format!("Removed: {}", removed.display_label()));
                    self.reload_tv_playlists();
                }
            }

            Action::TvReloadPlaylists => {
                self.state.set_status_default("Reloading TV playlists...");
                self.reload_tv_playlists();
            }

            Action::TvForceRefreshPlaylists => {
                self.state
                    .set_status_default("Refreshing TV playlists (bypassing cache)...");
                self.reload_tv_playlists_force(true);
            }

            Action::TvCountriesLoaded(countries) => {
                if !countries.is_empty() {
                    self.state.tv_countries = countries;
                    self.state.tv_countries_loaded = true;
                }
            }

            Action::TvHealthCheckComplete(results) => {
                let mut dead_count = 0usize;
                for (url, alive) in results {
                    if alive {
                        self.state.tv_dead_streams.remove(&url);
                    } else {
                        dead_count += 1;
                        self.state.tv_dead_streams.insert(url);
                    }
                }
                if self.state.is_tv_mode && self.state.tv_config.hide_dead_streams && dead_count > 0 {
                    let q = if self.state.search_query.trim().is_empty() {
                        "/list".to_string()
                    } else {
                        self.state.search_query.trim().to_string()
                    };
                    let lq = q.to_lowercase();
                    self.apply_tv_search_results(&q, &lq);
                    self.state.set_status_default(format!(
                        "Stream check finished: hid {dead_count} unreachable channels."
                    ));
                }
            }

            Action::TvChannelStep(delta) => {
                if !self.state.is_tv_mode || self.state.search_results.is_empty() {
                    return None;
                }
                let len = self.state.search_results.len();
                let current = self.state.search_list_state.selected().unwrap_or(0);
                let next = if delta >= 0 {
                    (current + 1) % len
                } else {
                    (current + len - 1) % len
                };
                self.state.search_list_state.select(Some(next));
                if let Some(item) = self.state.search_results.get(next).cloned() {
                    self.launch_tv_channel_by_url(&item.id, 0);
                }
            }

            Action::TvInputToggle(is_file) => {
                self.state.tv_input_active = true;
                self.state.tv_input_is_file = is_file;
                self.state.tv_input_buffer.clear();
            }

            Action::TvChannelsLoaded(generation, channels, failed) => {
                if generation != self.state.tv_generation || !self.state.is_tv_mode {
                    return Some(());
                }
                self.state.tv_channels = channels;
                self.state.is_loading = false;
                let query = self.state.search_query.trim().to_string();
                let lower_query = query.to_lowercase();
                if !query.is_empty() {
                    self.apply_tv_search_results(&query, &lower_query);
                } else if !self.state.tv_channels.is_empty() {
                    self.apply_tv_search_results("/list", "/list");
                }

                // Restore highlight to last watched channel on launch if present.
                if let Some(last_url) = self.state.tv_config.last_channel_url.as_deref() {
                    if let Some(pos) = self
                        .state
                        .search_results
                        .iter()
                        .position(|r| r.id == last_url)
                    {
                        self.state.search_list_state.select(Some(pos));
                    }
                }

                if self.state.tv_channels.is_empty() {
                    let status = if failed > 0 {
                        format!("No channels. {failed} failed. Add playlist (/config).")
                    } else {
                        "No channels. Add playlist (/config).".to_string()
                    };
                    self.state.set_status_long(status);
                } else {
                    let count = self.state.tv_channels.len();
                    let mut status = format!("{count} channels loaded.");
                    if failed > 0 {
                        status.push_str(&format!(" {failed} failed."));
                    }
                    self.state.set_status_long(status);
                }
            }
            _ => return None,
        }
        None
    }
}
