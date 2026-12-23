    use super::*;
    use ratatui::{Terminal, backend::TestBackend};

    #[test]
    fn test_suggestion_source_badge_types() {
        let theme = Theme::mocha();
        let state = AppState::default();

        let badge_cmd = suggestion_source_badge("/help", &state, &theme, false);
        assert!(badge_cmd.is_some());
        assert!(badge_cmd.unwrap().content.contains("[CMD]"));

        let badge_hist = suggestion_source_badge("/history", &state, &theme, false);
        assert!(badge_hist.is_some());
        assert!(badge_hist.unwrap().content.contains("[HISTORY]"));

        let badge_fav = suggestion_source_badge("/favorites", &state, &theme, false);
        assert!(badge_fav.is_some());
        assert!(badge_fav.unwrap().content.contains("[FAVORITES]"));

        let badge_sug = suggestion_source_badge("Breaking Bad", &state, &theme, false);
        assert!(badge_sug.is_none());

        let tv_state = AppState {
            is_tv_mode: true,
            ..Default::default()
        };
        let badge_tv = suggestion_source_badge("CNN", &tv_state, &theme, false);
        assert!(badge_tv.is_some());
        assert!(badge_tv.unwrap().content.contains("[TV]"));
    }

    #[test]
    fn test_render_search_suggestions_dropdown() {
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let state = AppState {
            input_mode: InputMode::Editing,
            search_suggestions: vec![
                "/help".to_string(),
                "/history".to_string(),
                "Inception".to_string(),
            ],
            suggest_index: Some(0),
            basic_terminal: false,
            ..Default::default()
        };
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                let area = Rect::new(0, 0, 80, 24);
                let search_bar = Rect::new(10, 2, 60, 3);
                render_search_suggestions(
                    frame,
                    area,
                    search_bar,
                    &state,
                    &theme,
                    SearchViewState::Empty,
                );
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let mut rendered = String::new();
        for y in 0..24 {
            for x in 0..80 {
                rendered.push_str(buffer[(x, y)].symbol());
            }
            rendered.push('\n');
        }
        assert!(rendered.contains("help"));
        assert!(rendered.contains("history"));
        assert!(rendered.contains("Inception"));
        assert!(rendered.contains("[CMD]"));
        assert!(rendered.contains("[HISTORY]"));
        assert!(!rendered.contains("[SUGGEST]"));
        assert!(!rendered.contains('▌'));
        assert!(!rendered.contains('├'));
        assert!(!rendered.contains('└'));
    }
    #[test]
    fn test_render_search_suggestions_overflow_cue() {
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let state = AppState {
            input_mode: InputMode::Editing,
            search_suggestions: (1..=10).map(|i| format!("Movie Title {i}")).collect(),
            suggest_index: Some(0),
            basic_terminal: false,
            ..Default::default()
        };
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                let area = Rect::new(0, 0, 80, 24);
                let search_bar = Rect::new(10, 2, 60, 3);
                render_search_suggestions(
                    frame,
                    area,
                    search_bar,
                    &state,
                    &theme,
                    SearchViewState::Empty,
                );
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let mut rendered = String::new();
        for y in 0..24 {
            for x in 0..80 {
                rendered.push_str(buffer[(x, y)].symbol());
            }
            rendered.push('\n');
        }
        assert!(rendered.contains("▼ (+4 more)"));
    }

    #[test]
    fn test_landing_draw_hides_favorites_when_suggestions_open() {
        let backend = TestBackend::new(90, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut state = AppState {
            input_mode: InputMode::Editing,
            streaming_enabled: true,
            search_suggestions: vec!["/help".to_string(), "Inception".to_string()],
            suggest_index: Some(0),
            ..Default::default()
        };
        state.favorites.items.push(crate::favorites::FavoriteItem {
            provider: "moviebox".to_string(),
            subject_id: "fav-1".to_string(),
            title: "Secret Favorite Movie".to_string(),
            cover_url: None,
            stype: 1,
            release_year: "2024".to_string(),
            added_at: 0,
        });
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                let area = Rect::new(0, 0, 90, 24);
                draw(frame, area, &mut state, &theme);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let mut rendered = String::new();
        for y in 0..24 {
            for x in 0..90 {
                rendered.push_str(buffer[(x, y)].symbol());
            }
            rendered.push('\n');
        }

        assert!(rendered.contains("help"));
        assert!(rendered.contains("Inception"));
        assert!(!rendered.contains("Favorites"));
        assert!(!rendered.contains("Secret Favorite Movie"));
    }

    #[test]
    fn test_landing_draw_hides_discover_when_suggestions_open() {
        let backend = TestBackend::new(90, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut state = AppState {
            input_mode: InputMode::Editing,
            streaming_enabled: true,
            search_suggestions: vec!["/help".to_string(), "Inception".to_string()],
            suggest_index: Some(0),
            ..Default::default()
        };
        state.favorites.items.clear();
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                let area = Rect::new(0, 0, 90, 30);
                draw(frame, area, &mut state, &theme);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let mut rendered = String::new();
        for y in 0..30 {
            for x in 0..90 {
                rendered.push_str(buffer[(x, y)].symbol());
            }
            rendered.push('\n');
        }

        assert!(rendered.contains("help"));
        assert!(rendered.contains("Inception"));
        assert!(!rendered.contains("Discover Categories"));
        assert!(!rendered.contains("Trending Now"));
    }

    #[test]
    fn test_discover_landing_rendering_streaming_mode() {
        let backend = TestBackend::new(90, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut state = AppState {
            input_mode: InputMode::Normal,
            streaming_enabled: true,
            active_provider: crate::providers::models::ProviderKind::MovieBox,
            ..Default::default()
        };
        state.history.recent.clear();
        state.favorites.items.clear();
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                let area = Rect::new(0, 0, 90, 30);
                draw(frame, area, &mut state, &theme);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let mut rendered = String::new();
        for y in 0..30 {
            for x in 0..90 {
                rendered.push_str(buffer[(x, y)].symbol());
            }
            rendered.push('\n');
        }

        assert!(rendered.contains("Discover Categories"));
        assert!(rendered.contains("[ /browse ]"));
        assert!(rendered.contains("Trending Now"));
        assert!(rendered.contains("Popular & In-Theaters"));
        assert!(!rendered.contains("/browse ·"));
        assert!(!rendered.contains("Top Movies"));
    }

    #[test]
    fn test_discover_landing_rendering_addon_mode() {
        let backend = TestBackend::new(90, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut state = AppState {
            input_mode: InputMode::Normal,
            addons_enabled: true,
            active_provider: crate::providers::models::ProviderKind::Addons,
            ..Default::default()
        };
        state.history.recent.clear();
        state.favorites.items.clear();
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                let area = Rect::new(0, 0, 90, 30);
                draw(frame, area, &mut state, &theme);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let mut rendered = String::new();
        for y in 0..30 {
            for x in 0..90 {
                rendered.push_str(buffer[(x, y)].symbol());
            }
            rendered.push('\n');
        }

        assert!(rendered.contains("Discover Categories"));
        assert!(rendered.contains("[ /browse ]"));
        assert!(rendered.contains("Top Movies"));
        assert!(rendered.contains("Cinemeta Curated Catalog"));
        assert!(!rendered.contains("/browse ·"));
        assert!(!rendered.contains("Trending Now"));
    }

    #[test]
    fn test_search_suggestions_bounds() {
        let area = Rect::new(0, 0, 80, 24);
        let search_bar = Rect::new(10, 2, 60, 3);
        let (container, inner) = search_suggestions_bounds(area, search_bar, 3);
        assert_eq!(container.x, 10);
        assert_eq!(container.y, 5);
        assert_eq!(container.width, 60);
        assert_eq!(container.height, 5);
        assert_eq!(inner.x, 11);
        assert_eq!(inner.y, 6);
        assert_eq!(inner.width, 58);
        assert_eq!(inner.height, 3);
    }
    #[test]
    fn test_search_bar_provider_pill_rect() {
        let state = AppState::default();
        let normal_card = Rect::new(10, 2, 64, 3);
        let pill_rect = search_bar_provider_pill_rect(normal_card, &state);
        assert_eq!(pill_rect.y, 3);
        assert_eq!(pill_rect.height, 1);
        assert!(pill_rect.right() <= normal_card.right().saturating_sub(2));
        assert!(pill_rect.width >= 12);

        let compact_card = Rect::new(5, 2, 40, 3);
        let compact_pill = search_bar_provider_pill_rect(compact_card, &state);
        assert_eq!(compact_pill.y, 3);
        assert_eq!(compact_pill.height, 1);
        assert!(compact_pill.right() <= compact_card.right().saturating_sub(2));
        assert!(compact_pill.width < pill_rect.width);
    }

    #[test]
    fn test_provider_popup_bounds() {
        let area = Rect::new(0, 0, 80, 24);
        let search_bar = Rect::new(10, 2, 60, 3);
        let (container, inner) = provider_popup_bounds(area, search_bar, 4);
        assert_eq!(container.y, 5);
        assert_eq!(container.height, 6);
        assert_eq!(container.width, 24);
        assert_eq!(container.right(), 70);
        assert_eq!(inner.x, container.x + 1);
        assert_eq!(inner.y, 6);
        assert_eq!(inner.width, 22);
        assert_eq!(inner.height, 4);
        let bottom_bar = Rect::new(10, 20, 60, 3);
        let (flipped, _) = provider_popup_bounds(area, bottom_bar, 4);
        assert_eq!(flipped.y, 14);
        assert_eq!(flipped.height, 6);
        let narrow_area = Rect::new(0, 0, 16, 24);
        let narrow_bar = Rect::new(1, 2, 14, 3);
        let (narrow_container, _) = provider_popup_bounds(narrow_area, narrow_bar, 4);
        assert!(narrow_container.width <= 14);
        assert!(narrow_container.right() <= 16);
    }

    #[test]
    fn test_render_provider_popup() {
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut state = AppState {
            show_provider_popup: true,
            basic_terminal: false,
            ..Default::default()
        };
        state.provider_list_state.select(Some(0));
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                let area = Rect::new(0, 0, 80, 24);
                let search_bar = Rect::new(10, 2, 60, 3);
                render_provider_popup(frame, area, search_bar, &mut state, &theme);
            })
            .unwrap();

        let mut rendered = String::new();
        for y in 0..24 {
            for x in 0..80 {
                let cell = terminal.backend().buffer().cell((x, y)).unwrap();
                rendered.push_str(cell.symbol());
            }
            rendered.push('\n');
        }
        assert!(rendered.contains("Providers"));
        assert!(rendered.contains("  ✓ MovieBox"));
        assert!(rendered.contains("    4KHDHub"));
        assert!(rendered.contains("    Dramachi"));
        assert!(!rendered.contains('●'));
        assert!(!rendered.contains('○'));
    }
    #[test]
    fn test_render_home_addon_manager_popup_replaces_search_bar() {
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut state = AppState {
            addon_manager_popup: true,
            active_provider: crate::providers::models::ProviderKind::Addons,
            installed_addons: vec![
                crate::providers::addons::models::InstalledAddon {
                    manifest_url: "https://x1".into(),
                    name: "Cinemeta".into(),
                    version: Some("1.0".into()),
                    description: None,
                    enabled: true,
                    provides_catalog: true,
                    provides_meta: true,
                    provides_stream: false,
                    id_prefixes: vec![],
                    types: vec![],
                    catalogs: vec![],
                },
                crate::providers::addons::models::InstalledAddon {
                    manifest_url: "https://x2".into(),
                    name: "CircleFTP Bridge".into(),
                    version: Some("1.0".into()),
                    description: None,
                    enabled: false,
                    provides_catalog: false,
                    provides_meta: true,
                    provides_stream: false,
                    id_prefixes: vec![],
                    types: vec![],
                    catalogs: vec![],
                },
                crate::providers::addons::models::InstalledAddon {
                    manifest_url: "https://x3".into(),
                    name: "HdHub".into(),
                    version: Some("1.0".into()),
                    description: None,
                    enabled: true,
                    provides_catalog: false,
                    provides_meta: true,
                    provides_stream: false,
                    id_prefixes: vec![],
                    types: vec![],
                    catalogs: vec![],
                },
            ],
            addon_manager_selected: 2,
            basic_terminal: false,
            ..Default::default()
        };
        let theme = Theme::mocha();
        terminal
            .draw(|frame| {
                let area = Rect::new(0, 0, 80, 24);
                draw(frame, area, &mut state, &theme);
            })
            .unwrap();

        let mut rendered = String::new();
        for y in 0..24 {
            for x in 0..80 {
                let cell = terminal.backend().buffer().cell((x, y)).unwrap();
                rendered.push_str(cell.symbol());
            }
            rendered.push('\n');
        }
        assert!(rendered.contains("Addons"));
        assert!(rendered.contains("+ Add manifest URL"));
        assert!(!rendered.contains("[Core]"));
        assert!(!rendered.contains("[Meta]"));
        assert!(!rendered.contains('●'));
        assert!(!rendered.contains('○'));
        assert!(!rendered.contains('▌'));
        assert!(!rendered.contains("Search via addons"));

        let line_11: String = (0..80)
            .map(|x| terminal.backend().buffer().cell((x, 11)).unwrap().symbol())
            .collect();
        assert!(line_11.contains("Addons"));
    }

    #[test]
    fn test_search_deck_width_stability() {
        let mut state = AppState::default();
        let compact_area = Rect::new(0, 0, 70, 24);
        let normal_area = Rect::new(0, 0, 90, 24);
        let wide_area = Rect::new(0, 0, 120, 24);

        let w_compact_empty = search_deck_width(compact_area, &state, true);
        let w_normal_empty = search_deck_width(normal_area, &state, true);
        let w_wide_empty = search_deck_width(wide_area, &state, true);
        assert_eq!(w_compact_empty, 54);
        assert_eq!(w_normal_empty, 64);
        assert_eq!(w_wide_empty, 64);

        state.search_query = "Inception 2010 1080p".into();
        assert_eq!(search_deck_width(compact_area, &state, true), 54);
        assert_eq!(search_deck_width(normal_area, &state, true), 64);
        assert_eq!(search_deck_width(wide_area, &state, true), 64);

        let mut tv_state = AppState {
            is_tv_mode: true,
            ..Default::default()
        };
        assert_eq!(search_deck_width(compact_area, &tv_state, true), 44);
        assert_eq!(search_deck_width(normal_area, &tv_state, true), 48);
        assert_eq!(search_deck_width(wide_area, &tv_state, true), 48);
        tv_state.search_query = "Deepto TV".into();
        assert_eq!(search_deck_width(compact_area, &tv_state, true), 44);
        assert_eq!(search_deck_width(normal_area, &tv_state, true), 48);
        assert_eq!(search_deck_width(wide_area, &tv_state, true), 48);
    }
    #[test]
    fn test_search_content_ghost_placeholder() {
        let state_rich = AppState {
            input_mode: InputMode::Editing,
            basic_terminal: false,
            ..Default::default()
        };
        let content_rich = search_content(&state_rich, SearchViewState::Editing, 80);
        assert!(content_rich.contains("❯ Search movies, series & anime…"));
        assert!(!content_rich.contains("▎"));

        let state_basic = AppState {
            input_mode: InputMode::Editing,
            basic_terminal: true,
            ..Default::default()
        };
        let content_basic = search_content(&state_basic, SearchViewState::Editing, 80);
        assert!(content_basic.contains("> Search movies, series & anime…"));
        assert!(!content_basic.contains("█"));
    }

    #[test]
    fn test_dynamic_search_placeholder() {
        let mut state = AppState::default();
        assert_eq!(
            dynamic_search_placeholder(&state),
            "Search movies, series & anime…"
        );
        state.tick_count = 100;
        assert_eq!(
            dynamic_search_placeholder(&state),
            "Search movies, series & anime…"
        );

        let tv_state = AppState {
            is_tv_mode: true,
            ..Default::default()
        };
        assert_eq!(
            dynamic_search_placeholder(&tv_state),
            "Search live TV channels…"
        );

        let addon_state = AppState {
            active_provider: crate::providers::models::ProviderKind::Addons,
            ..Default::default()
        };
        assert_eq!(
            dynamic_search_placeholder(&addon_state),
            "Search via addons…"
        );
    }

    #[test]
    fn test_favorites_landing_rendering() {
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut state = AppState {
            favorites_focus: true,
            basic_terminal: false,
            ..Default::default()
        };
        state.history.recent.clear();
        state.favorites.items.clear();
        state.favorites_landing_state.select(Some(0));
        for i in 0..10 {
            state.favorites.items.push(crate::favorites::FavoriteItem {
                provider: "moviebox".to_string(),
                subject_id: format!("fav-{i}"),
                title: format!("Favorite Movie {i}"),
                cover_url: None,
                stype: 1,
                release_year: "2024".to_string(),
                added_at: 10 - i as u64,
            });
        }
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                let area = Rect::new(0, 0, 80, 24);
                render_landing_deck(frame, area, &state, &theme);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let mut rendered = String::new();
        for y in 0..24 {
            for x in 0..80 {
                rendered.push_str(buffer[(x, y)].symbol());
            }
            rendered.push('\n');
        }
        assert!(rendered.contains("Favorites"));
        assert!(!rendered.contains("★"));
        assert!(rendered.contains("Favorite Movie 0"));
        assert!(rendered.contains("Favorite Movie 1"));
        assert!(!rendered.contains("▌"));
        assert!(rendered.contains("2024 Movie"));
        assert!(rendered.contains("+5 more · /favorites"));
    }
    #[test]
    fn test_favorites_landing_rendering_basic_terminal() {
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut state = AppState {
            favorites_focus: true,
            basic_terminal: true,
            ..Default::default()
        };
        state.history.recent.clear();
        state.favorites.items.clear();
        state.favorites_landing_state.select(Some(0));
        for i in 0..10 {
            state.favorites.items.push(crate::favorites::FavoriteItem {
                provider: "moviebox".to_string(),
                subject_id: format!("fav-{i}"),
                title: format!("Favorite Movie {i}"),
                cover_url: None,
                stype: 1,
                release_year: "2024".to_string(),
                added_at: 10 - i as u64,
            });
        }
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                let area = Rect::new(0, 0, 80, 24);
                render_landing_deck(frame, area, &state, &theme);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let mut rendered = String::new();
        for y in 0..24 {
            for x in 0..80 {
                rendered.push_str(buffer[(x, y)].symbol());
            }
            rendered.push('\n');
        }

        assert!(rendered.contains("Favorites"));
        assert!(!rendered.contains("*  Favorites"));
        assert!(rendered.contains("Favorite Movie 0"));
        assert!(rendered.contains("Favorite Movie 1"));
        assert!(rendered.contains("2024 Movie"));
        assert!(rendered.contains("+5 more - /favorites"));
    }
    #[test]
    fn test_landing_deck_continue_watching_rendering() {
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut state = AppState {
            favorites_focus: true,
            streaming_enabled: true,
            ..Default::default()
        };
        state.history.recent.push(crate::history::WatchHistoryItem {
            provider: "moviebox".to_string(),
            subject_id: "show-1".to_string(),
            title: "Severance".to_string(),
            cover_url: None,
            stype: 2,
            release_year: "2022".to_string(),
            season: 1,
            episode: 3,
            progress_seconds: 1200,
            duration_seconds: Some(3000),
            completed: false,
            timestamp: 100,
            stream_filename: None,
        });
        state.favorites.items.push(crate::favorites::FavoriteItem {
            provider: "moviebox".to_string(),
            subject_id: "fav-1".to_string(),
            title: "Inception".to_string(),
            cover_url: None,
            stype: 1,
            release_year: "2010".to_string(),
            added_at: 100,
        });
        state.favorites_landing_state.select(Some(0));
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                let area = Rect::new(0, 0, 80, 24);
                render_landing_deck(frame, area, &state, &theme);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let mut rendered = String::new();
        for y in 0..24 {
            for x in 0..80 {
                rendered.push_str(buffer[(x, y)].symbol());
            }
            rendered.push('\n');
        }

        assert!(rendered.contains("Resume"));
        assert!(rendered.contains("Favorites"));
        assert!(rendered.contains("[Tab]"));
        assert!(rendered.contains("Severance"));
        assert!(rendered.contains("S01E03"));
        assert!(rendered.contains("30m left"));
    }

    #[test]
    fn test_search_results_card_and_scrollbar_draw() {
        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut state = AppState {
            input_mode: InputMode::Normal,
            search_query: "Matrix".into(),
            search_results: vec![
                crate::models::SearchResult {
                    id: "1".into(),
                    title: "The Matrix 1080p".into(),
                    stype: 1,
                    release_year: "1999".into(),
                    cover_url: None,
                    season: 0,
                    episode: 0,
                    provider: crate::providers::models::ProviderKind::MovieBox,
                },
                crate::models::SearchResult {
                    id: "2".into(),
                    title: "The Matrix Reloaded 4K".into(),
                    stype: 1,
                    release_year: "2003".into(),
                    cover_url: None,
                    season: 0,
                    episode: 0,
                    provider: crate::providers::models::ProviderKind::FourKHdHub,
                },
            ],
            ..Default::default()
        };
        state.search_list_state.select(Some(0));
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                let area = Rect::new(0, 0, 100, 30);
                draw(frame, area, &mut state, &theme);
            })
            .unwrap();

        state.input_mode = InputMode::Editing;
        terminal
            .draw(|frame| {
                let area = Rect::new(0, 0, 100, 30);
                draw(frame, area, &mut state, &theme);
            })
            .unwrap();
    }

    #[test]
    fn test_landing_rendering_empty() {
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut state = AppState {
            input_mode: InputMode::Normal,
            streaming_enabled: true,
            tv_enabled: true,
            addons_enabled: true,
            basic_terminal: false,
            ..Default::default()
        };
        state.favorites.items.clear();
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                let area = Rect::new(0, 0, 80, 24);
                draw(frame, area, &mut state, &theme);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let mut rendered = String::new();
        for y in 0..24 {
            for x in 0..80 {
                rendered.push_str(buffer[(x, y)].symbol());
            }
            rendered.push('\n');
        }
        assert!(rendered.contains('❯'));
        assert!(rendered.contains("Search movies, series & anime…"));
        assert!(rendered.contains("[MovieBox"));
        assert!(rendered.contains(crate::tui::text::CTRL_P_STR));

        assert!(!rendered.contains("Stream"));
        assert!(rendered.contains("TV"));
        assert!(!rendered.contains("Addon"));
        assert!(rendered.contains("Quit"));
    }

    #[test]
    fn test_landing_rendering_with_favorites() {
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut state = AppState {
            input_mode: InputMode::Normal,
            streaming_enabled: true,
            basic_terminal: false,
            ..Default::default()
        };
        state.history.recent.clear();
        for i in 1..=6 {
            state.favorites.items.push(crate::favorites::FavoriteItem {
                provider: "moviebox".to_string(),
                subject_id: format!("fav-{i}"),
                title: format!("Interstellar {i}"),
                cover_url: None,
                stype: if i % 2 == 0 { 2 } else { 1 },
                release_year: "2014".to_string(),
                added_at: i as u64,
            });
        }
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                let area = Rect::new(0, 0, 80, 24);
                draw(frame, area, &mut state, &theme);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let mut rendered = String::new();
        for y in 0..24 {
            for x in 0..80 {
                rendered.push_str(buffer[(x, y)].symbol());
            }
            rendered.push('\n');
        }

        assert!(rendered.contains("Favorites"));
        assert!(rendered.contains("Interstellar"));
        assert!(rendered.contains("2014 Movie") || rendered.contains("2014 Series"));
        assert!(rendered.contains("more · /favorites"));
    }

    #[test]
    fn test_search_card_typing_transitions_pill() {
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut state = AppState {
            input_mode: InputMode::Editing,
            search_query: "Inception".into(),
            basic_terminal: false,
            ..Default::default()
        };
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                let area = Rect::new(0, 0, 80, 24);
                draw(frame, area, &mut state, &theme);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let mut rendered = String::new();
        for y in 0..24 {
            for x in 0..80 {
                rendered.push_str(buffer[(x, y)].symbol());
            }
            rendered.push('\n');
        }

        assert!(rendered.contains("[Enter] Search"));
    }

    #[test]
    fn test_search_card_modes_pill_labels() {
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let theme = Theme::mocha();

        let mut tv_state = AppState {
            is_tv_mode: true,
            basic_terminal: false,
            ..Default::default()
        };
        terminal
            .draw(|frame| {
                let area = Rect::new(0, 0, 80, 24);
                draw(frame, area, &mut tv_state, &theme);
            })
            .unwrap();
        let mut tv_rendered = String::new();
        for y in 0..24 {
            for x in 0..80 {
                tv_rendered.push_str(terminal.backend().buffer()[(x, y)].symbol());
            }
            tv_rendered.push('\n');
        }
        assert!(!tv_rendered.contains("[Live TV"));
        assert!(tv_rendered.contains("Search live TV channels…"));
        let mut addon_state = AppState {
            active_provider: crate::providers::models::ProviderKind::Addons,
            basic_terminal: false,
            ..Default::default()
        };
        terminal
            .draw(|frame| {
                let area = Rect::new(0, 0, 80, 24);
                draw(frame, area, &mut addon_state, &theme);
            })
            .unwrap();
        let mut addon_rendered = String::new();
        for y in 0..24 {
            for x in 0..80 {
                addon_rendered.push_str(terminal.backend().buffer()[(x, y)].symbol());
            }
            addon_rendered.push('\n');
        }
        assert!(addon_rendered.contains("[Addons]"));
        assert!(addon_rendered.contains("Search via addons…"));
    }

    #[test]
    fn test_search_view_state_loading_before_settle() {
        let mut state = AppState {
            input_mode: InputMode::Normal,
            is_loading: false,
            has_search_settled: false,
            search_results: vec![],
            ..Default::default()
        };
        state.search_query.set_content("Inception");

        assert_eq!(search_view_state(&state), SearchViewState::Loading);

        state.has_search_settled = true;
        assert_eq!(search_view_state(&state), SearchViewState::NoResults);

        state.search_results.push(crate::models::SearchResult {
            id: "1".to_string(),
            title: "Inception".to_string(),
            stype: 1,
            release_year: "2010".to_string(),
            provider: crate::models::ProviderKind::MovieBox,
            cover_url: None,
            season: 0,
            episode: 0,
        });
        assert_eq!(search_view_state(&state), SearchViewState::Results);
    }

    #[test]
    fn test_no_results_screen_layout_and_elements() {
        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut state = AppState {
            input_mode: InputMode::Normal,
            is_loading: false,
            has_search_settled: true,
            search_results: vec![],
            ..Default::default()
        };
        state.search_query.set_content("deewaniyat");
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                let area = Rect::new(0, 0, 100, 30);
                draw(frame, area, &mut state, &theme);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let content = buffer
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();

        assert!(content.contains("deewaniyat"));
        assert!(content.contains("0 results"));
        assert!(content.contains("No results for “deewaniyat” on MovieBox"));
        assert!(content.contains("Try on 4KHDHub"));
        assert!(content.contains("Clear Search"));
    }

    #[test]
    fn test_item_slot_rects_responsive_zero_width() {
        let area = Rect::new(10, 5, 80, 4);
        let (poster_zero, text_zero) = item_slot_rects(area, 0);
        assert_eq!(poster_zero.width, 0);
        assert_eq!(text_zero.x, 10);
        assert_eq!(text_zero.width, 80);

        let (poster, text) = item_slot_rects(area, 12);
        assert_eq!(poster.width, 12);
        assert_eq!(text.x, 23);
        assert_eq!(text.width, 67);
    }

    #[test]
    fn test_search_result_selection_indicator_without_opaque_background() {
        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut state = AppState {
            input_mode: InputMode::Normal,
            search_query: "Matrix".into(),
            search_results: vec![crate::models::SearchResult {
                id: "test_1".into(),
                title: "The Matrix".into(),
                stype: 1,
                release_year: "1999".into(),
                cover_url: None,
                season: 0,
                episode: 0,
                provider: crate::providers::models::ProviderKind::MovieBox,
            }],
            has_search_settled: true,
            basic_terminal: false,
            ..Default::default()
        };
        state.search_list_state.select(Some(0));
        let theme = Theme::mocha();
        let selected_bg = theme.surface0.fg.unwrap_or(theme.base);
        terminal
            .draw(|frame| {
                let area = Rect::new(0, 0, 100, 30);
                draw(frame, area, &mut state, &theme);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        for x in 0..100 {
            assert_ne!(
                buffer[(x, 2)].style().bg,
                Some(selected_bg),
                "opaque background leaked at x={x}"
            );
        }
        let mut rendered = String::new();
        for y in 0..30 {
            for x in 0..100 {
                rendered.push_str(buffer[(x, y)].symbol());
            }
            rendered.push('\n');
        }
        assert!(
            rendered.contains("The Matrix"),
            "rendered content:\n{rendered}"
        );
        let mut title_has_highlight = false;
        let expected_hl = crate::tui::overlay::selection_style(&theme, false);
        for y in 0..30 {
            for x in 0..100 {
                let cell = &buffer[(x, y)];
                if cell.symbol() == "T"
                    && buffer[(x + 1, y)].symbol() == "h"
                    && buffer[(x + 2, y)].symbol() == "e"
                {
                    if cell.style().bg == expected_hl.bg && cell.style().fg == expected_hl.fg {
                        title_has_highlight = true;
                    }
                }
            }
        }
        assert!(
            title_has_highlight,
            "expected selected card title to have selection_style highlight"
        );
        let mut meta_has_reversed = false;
        for y in 0..30 {
            for x in 0..100 {
                let cell = &buffer[(x, y)];
                if cell.symbol() == "1"
                    && buffer[(x + 1, y)].symbol() == "9"
                    && buffer[(x + 2, y)].symbol() == "9"
                    && buffer[(x + 3, y)].symbol() == "9"
                {
                    if cell.style().add_modifier.contains(Modifier::REVERSED) {
                        meta_has_reversed = true;
                    }
                }
            }
        }
        assert!(
            !meta_has_reversed,
            "expected metadata row to remain transparent and un-reversed"
        );
        let mut far_right_has_reversed = false;
        for y in 0..30 {
            for x in 70..100 {
                let cell = &buffer[(x, y)];
                if cell.style().add_modifier.contains(Modifier::REVERSED) {
                    far_right_has_reversed = true;
                }
            }
        }
        assert!(
            !far_right_has_reversed,
            "expected title highlight to be a tight pill, not stretching across full slot width"
        );
    }
    #[test]
    fn test_search_results_aligned_with_search_bar() {
        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut state = AppState {
            input_mode: InputMode::Normal,
            search_query: "Matrix".into(),
            search_results: vec![crate::models::SearchResult {
                id: "test_1".into(),
                title: "The Matrix".into(),
                stype: 1,
                release_year: "1999".into(),
                cover_url: None,
                season: 0,
                episode: 0,
                provider: crate::providers::models::ProviderKind::MovieBox,
            }],
            has_search_settled: true,
            basic_terminal: false,
            ..Default::default()
        };
        state.search_list_state.select(Some(0));
        let theme = Theme::mocha();
        terminal
            .draw(|frame| {
                let area = Rect::new(0, 0, 100, 30);
                draw(frame, area, &mut state, &theme);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        assert_eq!(buffer[(0, 1)].symbol(), " ");
        assert_eq!(buffer[(1, 1)].symbol(), " ");
        assert_eq!(buffer[(2, 1)].symbol(), "❯");
        assert_eq!(buffer[(0, 3)].symbol(), " ");
        assert_eq!(buffer[(1, 3)].symbol(), " ");
    }
    #[test]
    fn test_search_result_selection_indicator_basic_terminal() {
        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut state = AppState {
            input_mode: InputMode::Normal,
            search_query: "Matrix".into(),
            search_results: vec![crate::models::SearchResult {
                id: "test_1".into(),
                title: "The Matrix".into(),
                stype: 1,
                release_year: "1999".into(),
                cover_url: None,
                season: 0,
                episode: 0,
                provider: crate::providers::models::ProviderKind::MovieBox,
            }],
            has_search_settled: true,
            basic_terminal: true,
            ..Default::default()
        };
        state.search_list_state.select(Some(0));
        let theme = Theme::mocha();
        terminal
            .draw(|frame| {
                let area = Rect::new(0, 0, 100, 30);
                draw(frame, area, &mut state, &theme);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let mut rendered = String::new();
        for y in 0..30 {
            for x in 0..100 {
                rendered.push_str(buffer[(x, y)].symbol());
            }
            rendered.push('\n');
        }
        assert!(
            rendered.contains("The Matrix"),
            "rendered content:\n{rendered}"
        );
        let mut title_has_underlined = false;
        for y in 0..30 {
            for x in 0..100 {
                let cell = &buffer[(x, y)];
                if cell.symbol() == "T"
                    && buffer[(x + 1, y)].symbol() == "h"
                    && buffer[(x + 2, y)].symbol() == "e"
                {
                    if cell.style().add_modifier.contains(Modifier::UNDERLINED) {
                        title_has_underlined = true;
                    }
                }
            }
        }
        assert!(
            title_has_underlined,
            "expected basic terminal selected title to have UNDERLINED style"
        );
    }

    #[test]
    fn test_home_deck_unfocused_when_modal_active() {
        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut state = AppState {
            favorites_focus: true,
            show_settings_popup: true,
            ..Default::default()
        };
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                let area = Rect::new(0, 0, 100, 30);
                draw(frame, area, &mut state, &theme);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let content = buffer
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        assert!(!content.contains("●"));
    }

    #[test]
    fn test_home_search_bar_suppressed_when_update_modal_active() {
        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut state = AppState {
            update_available: Some(("0.1.18".to_string(), "Release Notes".to_string())),
            ..Default::default()
        };
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                let area = Rect::new(0, 0, 100, 30);
                draw(frame, area, &mut state, &theme);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let content = buffer
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();

        assert!(!content.contains("Search movies"));
    }

    #[test]
    fn test_home_banner_rendered_when_no_update_modal() {
        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut state = AppState::default();
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                let area = Rect::new(0, 0, 100, 30);
                draw(frame, area, &mut state, &theme);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let content = buffer
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();

        assert!(content.contains(&format!("v{}", env!("CARGO_PKG_VERSION"))));
    }

    #[test]
    fn test_search_card_cached_imdb_rating_rendered_on_unselected_card() {
        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut state = AppState {
            input_mode: InputMode::Normal,
            search_query: "Inception".into(),
            search_results: vec![
                crate::models::SearchResult {
                    id: "item_0".into(),
                    title: "First Movie".into(),
                    stype: 1,
                    release_year: "2010".into(),
                    cover_url: None,
                    season: 0,
                    episode: 0,
                    provider: crate::providers::models::ProviderKind::MovieBox,
                },
                crate::models::SearchResult {
                    id: "item_1".into(),
                    title: "Second Movie".into(),
                    stype: 1,
                    release_year: "2012".into(),
                    cover_url: None,
                    season: 0,
                    episode: 0,
                    provider: crate::providers::models::ProviderKind::MovieBox,
                },
            ],
            has_search_settled: true,
            basic_terminal: false,
            image_supported: false,
            ..Default::default()
        };
        state.search_list_state.select(Some(0));
        state.preview_cache.put(
            "item_1".to_string(),
            crate::providers::models::MediaDetails {
                id: crate::providers::models::ProviderMediaId {
                    provider: crate::providers::models::ProviderKind::MovieBox,
                    value: "item_1".to_string(),
                },
                title: "Second Movie".to_string(),
                media_type: crate::providers::models::MediaType::Movie,
                year: Some("2012".to_string()),
                description: None,
                tagline: None,
                imdb_rating: Some("8.8".to_string()),
                director: None,
                stars: None,
                prints: None,
                audios: None,
                poster_url: None,
                duration: None,
                genres: vec![],
                seasons: vec![],
                dubs: vec![],
            },
        );
        let theme = Theme::mocha();
        terminal
            .draw(|frame| {
                let area = Rect::new(0, 0, 100, 30);
                draw(frame, area, &mut state, &theme);
            })
            .unwrap();
        let buffer = terminal.backend().buffer();
        let mut rendered = String::new();
        for y in 0..30 {
            for x in 0..100 {
                rendered.push_str(buffer[(x, y)].symbol());
            }
            rendered.push('\n');
        }
        assert!(rendered.contains("8.8"));
        assert!(rendered.contains("★"));
    }
