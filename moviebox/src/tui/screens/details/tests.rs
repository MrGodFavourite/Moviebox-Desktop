    use super::*;
    use crate::models::{
        AudioTrackOption, Episode, MediaDetails, MediaType, ProviderKind, ProviderMediaId, Release,
        Season, SourceMirror,
    };

    #[test]
    #[ignore = "source label is hidden for short stream lists; layout to be decided"]
    fn test_stream_list_tabular_alignment_and_headers() {
        let backend = ratatui::backend::TestBackend::new(120, 30);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        let mut state = AppState {
            selected_details: Some(MediaDetails {
                id: ProviderMediaId {
                    provider: ProviderKind::MovieBox,
                    value: "dune2".to_string(),
                },
                title: "Dune: Part Two".to_string(),
                media_type: MediaType::Movie,
                year: Some("2024".to_string()),
                description: Some("Epic continuation".to_string()),
                tagline: None,
                imdb_rating: Some("8.6".to_string()),
                director: None,
                stars: None,
                prints: None,
                audios: None,
                poster_url: None,
                duration: Some("166m".to_string()),
                genres: vec!["Sci-Fi".to_string()],
                seasons: vec![],
                dubs: vec![],
            }),
            selected_resources: vec![
                Release {
                    provider: ProviderKind::MovieBox,
                    filename: "Dune.Part.Two.2024.1080p.WEBRip.x265".to_string(),
                    quality: Some("1080p".to_string()),
                    codec: Some("hevc".to_string()),
                    language: Some("English".to_string()),
                    size_bytes: Some(1073741824),
                    season: None,
                    episode: None,
                    mirrors: vec![SourceMirror {
                        label: "Pahe.in".to_string(),
                        resolver_url: "https://example.com/1".to_string(),
                        headers: vec![],
                        direct_file: false,
                    }],
                    resource_id: None,
                },
                Release {
                    provider: ProviderKind::MovieBox,
                    filename: "Dune.Part.Two.2024.1080p.WEBRip.x264".to_string(),
                    quality: Some("1080p".to_string()),
                    codec: Some("h264".to_string()),
                    language: Some("English".to_string()),
                    size_bytes: Some(250000000),
                    season: None,
                    episode: None,
                    mirrors: vec![SourceMirror {
                        label: "GalaxyRG".to_string(),
                        resolver_url: "https://example.com/2".to_string(),
                        headers: vec![],
                        direct_file: false,
                    }],
                    resource_id: None,
                },
                Release {
                    provider: ProviderKind::MovieBox,
                    filename: "Dune.Part.Two.2024.720p.WEBRip.x265".to_string(),
                    quality: Some("720p".to_string()),
                    codec: Some("hevc".to_string()),
                    language: Some("English".to_string()),
                    size_bytes: Some(500000000),
                    season: None,
                    episode: None,
                    mirrors: vec![SourceMirror {
                        label: "PSA".to_string(),
                        resolver_url: "https://example.com/3".to_string(),
                        headers: vec![],
                        direct_file: false,
                    }],
                    resource_id: None,
                },
            ],
            details_pane: crate::tui::state::DetailsPane::Streams,
            ..Default::default()
        };
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                draw(frame, frame.area(), &mut state, &theme);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let content = buffer
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();

        assert!(content.contains("RES"));
        assert!(content.contains("SIZE"));
        assert!(content.contains("CODEC"));
        assert!(content.contains("FORMAT"));
        assert!(content.contains("LANG"));
        assert!(!content.contains("DURATION"));
        assert!(!content.contains("--:--"));
        assert!(content.contains("1080p"));
        assert!(content.contains("720p"));
        assert!(content.contains("1.0GB"));
        assert!(content.contains("HEVC"));
        assert!(content.contains("Pahe.in"));

        let header_line = buffer
            .content()
            .chunks(120)
            .find(|line| {
                let text: String = line.iter().map(|c| c.symbol()).collect();
                text.contains("RES")
                    && text.contains("CODEC")
                    && text.contains("FORMAT")
                    && text.contains("LANG")
                    && text.contains("SIZE")
            })
            .map(|line| line.iter().map(|c| c.symbol()).collect::<String>())
            .expect("header line must exist");

        let res_idx = header_line.find("RES").unwrap();
        let codec_idx = header_line.find("CODEC").unwrap();
        let format_idx = header_line.find("FORMAT").unwrap();
        let lang_idx = header_line.find("LANG").unwrap();
        let size_idx = header_line.find("SIZE").unwrap();
        assert!(res_idx < codec_idx);
        assert!(codec_idx < format_idx);
        assert!(format_idx < lang_idx);
        assert!(lang_idx < size_idx);

        let data_line = buffer
            .content()
            .chunks(120)
            .find(|line| {
                let text: String = line.iter().map(|c| c.symbol()).collect();
                text.contains("1080p") && text.contains("1.0GB")
            })
            .map(|line| line.iter().map(|c| c.symbol()).collect::<String>())
            .expect("data line must exist");
        let data_size_idx = data_line.find("1.0GB").unwrap();
        assert_eq!(data_size_idx, size_idx);
    }

    #[test]
    #[ignore = "source label is hidden for short stream lists; layout to be decided"]
    fn test_redundant_source_labels_fallback_to_provider_origin() {
        let backend = ratatui::backend::TestBackend::new(120, 30);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        let mut state = AppState {
            selected_details: Some(MediaDetails {
                id: ProviderMediaId {
                    provider: ProviderKind::MovieBox,
                    value: "test_show".to_string(),
                },
                title: "Test Show".to_string(),
                media_type: MediaType::Series,
                year: Some("2024".to_string()),
                description: None,
                tagline: None,
                imdb_rating: None,
                director: None,
                stars: None,
                prints: None,
                audios: None,
                poster_url: None,
                duration: None,
                genres: vec![],
                seasons: vec![],
                dubs: vec![],
            }),
            selected_resources: vec![Release {
                provider: ProviderKind::MovieBox,
                filename: "Summer Dress S01E02 Multi-Res hevc".to_string(),
                quality: Some("multi".to_string()),
                codec: Some("hevc".to_string()),
                language: None,
                size_bytes: Some(400 * 1024 * 1024),
                season: Some(1),
                episode: Some(2),
                mirrors: vec![SourceMirror {
                    label: "Multi-Res hevc".to_string(),
                    resolver_url: "https://example.com/stream.mpd".to_string(),
                    headers: vec![],
                    direct_file: true,
                }],
                resource_id: None,
            }],
            details_pane: crate::tui::state::DetailsPane::Streams,
            ..Default::default()
        };
        let theme = Theme::dracula();

        terminal
            .draw(|frame| {
                draw(frame, frame.area(), &mut state, &theme);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let content = buffer
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();

        assert!(content.contains("MovieBox CDN"));
        assert!(!content.contains("Multi-Res hevc"));
        assert!(content.contains("Summer Dress S01E02"));
    }

    #[test]
    #[ignore = "source label is hidden for short stream lists; layout to be decided"]
    fn test_duplicate_movie_title_in_release_column_replaced_with_source() {
        let backend = ratatui::backend::TestBackend::new(100, 30);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        let mut state = AppState {
            selected_details: Some(MediaDetails {
                id: ProviderMediaId {
                    provider: ProviderKind::MovieBox,
                    value: "ek_deewane".to_string(),
                },
                title: "Ek Deewane Ki Deewaniyat".to_string(),
                media_type: MediaType::Movie,
                year: Some("2025".to_string()),
                description: None,
                tagline: None,
                imdb_rating: None,
                director: None,
                stars: None,
                prints: None,
                audios: None,
                poster_url: None,
                duration: None,
                genres: vec![],
                seasons: vec![],
                dubs: vec![],
            }),
            selected_resources: vec![Release {
                provider: ProviderKind::MovieBox,
                filename: "Ek Deewane Ki Deewaniyat.1080p.hevc".to_string(),
                quality: Some("1080p".to_string()),
                codec: Some("hevc".to_string()),
                language: None,
                size_bytes: Some(1600 * 1024 * 1024),
                season: None,
                episode: None,
                mirrors: vec![SourceMirror {
                    label: "1080p hevc".to_string(),
                    resolver_url: "https://example.com/stream.mpd".to_string(),
                    headers: vec![],
                    direct_file: true,
                }],
                resource_id: None,
            }],
            details_pane: crate::tui::state::DetailsPane::Streams,
            ..Default::default()
        };
        let theme = Theme::dracula();

        terminal
            .draw(|frame| {
                draw(frame, frame.area(), &mut state, &theme);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let content = buffer
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();

        assert!(content.contains("MovieBox CDN"));
        let occurrences = content.matches("Ek Deewane Ki Deewaniyat").count();
        assert_eq!(occurrences, 1);
    }

    #[test]
    fn test_stream_selection_highlighting_isolated_to_row() {
        let backend = ratatui::backend::TestBackend::new(120, 30);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        let mut state = AppState {
            selected_details: Some(MediaDetails {
                id: ProviderMediaId {
                    provider: ProviderKind::MovieBox,
                    value: "dune2".to_string(),
                },
                title: "Dune: Part Two".to_string(),
                media_type: MediaType::Movie,
                year: Some("2024".to_string()),
                description: Some("Epic continuation".to_string()),
                tagline: None,
                imdb_rating: Some("8.6".to_string()),
                director: None,
                stars: None,
                prints: None,
                audios: None,
                poster_url: None,
                duration: Some("166m".to_string()),
                genres: vec!["Sci-Fi".to_string()],
                seasons: vec![],
                dubs: vec![],
            }),
            selected_resources: vec![
                Release {
                    provider: ProviderKind::MovieBox,
                    filename: "Dune.Part.Two.2024.1080p.WEBRip.x265".to_string(),
                    quality: Some("1080p".to_string()),
                    codec: Some("hevc".to_string()),
                    language: Some("English".to_string()),
                    size_bytes: Some(1073741824),
                    season: None,
                    episode: None,
                    mirrors: vec![],
                    resource_id: None,
                },
                Release {
                    provider: ProviderKind::MovieBox,
                    filename: "Dune.Part.Two.2024.720p.WEBRip.x264".to_string(),
                    quality: Some("720p".to_string()),
                    codec: Some("h264".to_string()),
                    language: Some("English".to_string()),
                    size_bytes: Some(500000000),
                    season: None,
                    episode: None,
                    mirrors: vec![],
                    resource_id: None,
                },
            ],
            details_pane: crate::tui::state::DetailsPane::Streams,
            ..Default::default()
        };
        state.resource_list_state.select(Some(0));
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                draw(frame, frame.area(), &mut state, &theme);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let mut found_header = false;
        let mut header_has_selection_bg = false;

        let sel_style = selection_style(true, false, &theme);

        for y in 0..buffer.area.height {
            let row_symbols: String = (0..buffer.area.width)
                .map(|x| buffer[(x, y)].symbol())
                .collect();
            if row_symbols.contains("RES") && row_symbols.contains("SIZE") {
                found_header = true;
                for x in 0..buffer.area.width {
                    let cell = &buffer[(x, y)];
                    if cell.style().bg == sel_style.bg && sel_style.bg.is_some() {
                        header_has_selection_bg = true;
                    }
                }
            }
        }

        assert!(found_header, "Streams table header row should be rendered");
        assert!(
            !header_has_selection_bg,
            "Streams table header should not have selection background"
        );
    }
    #[test]
    fn test_streams_table_alignment_invariant_under_modal() {
        let backend = ratatui::backend::TestBackend::new(120, 30);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        let mut state = AppState {
            selected_details: Some(crate::providers::models::MediaDetails {
                id: crate::providers::models::ProviderMediaId {
                    provider: crate::providers::models::ProviderKind::MovieBox,
                    value: "m1".to_string(),
                },
                title: "Movie".to_string(),
                media_type: crate::providers::models::MediaType::Movie,
                year: Some("2024".to_string()),
                description: None,
                tagline: None,
                imdb_rating: None,
                director: None,
                stars: None,
                prints: None,
                audios: None,
                poster_url: None,
                duration: None,
                genres: vec![],
                seasons: vec![],
                dubs: vec![],
            }),
            selected_resources: vec![crate::providers::models::Release {
                provider: crate::providers::models::ProviderKind::MovieBox,
                filename: "Movie.1080p.mkv".to_string(),
                quality: Some("1080p".to_string()),
                codec: Some("HEVC".to_string()),
                language: None,
                size_bytes: Some(1_000_000_000),
                season: None,
                episode: None,
                mirrors: vec![],
                resource_id: None,
            }],
            details_pane: crate::tui::state::DetailsPane::Streams,
            ..Default::default()
        };
        state.resource_list_state.select(Some(0));
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                draw(frame, frame.area(), &mut state, &theme);
            })
            .unwrap();

        let buffer_normal = terminal.backend().buffer().clone();
        let normal_header_x = (0..buffer_normal.area.height)
            .find_map(|y| {
                let row: String = (0..buffer_normal.area.width)
                    .map(|x| buffer_normal[(x, y)].symbol())
                    .collect();
                row.find("RES")
            })
            .expect("header found in normal state");

        state.subtitle_popup = true;
        terminal
            .draw(|frame| {
                draw(frame, frame.area(), &mut state, &theme);
            })
            .unwrap();

        let buffer_modal = terminal.backend().buffer().clone();
        let modal_header_x = (0..buffer_modal.area.height)
            .find_map(|y| {
                let row: String = (0..buffer_modal.area.width)
                    .map(|x| buffer_modal[(x, y)].symbol())
                    .collect();
                row.find("RES")
            })
            .expect("header found in modal state");

        assert_eq!(
            normal_header_x, modal_header_x,
            "Streams table column alignment must not shift when a modal opens"
        );
    }

    #[test]
    fn test_details_error_state_rendering() {
        let backend = ratatui::backend::TestBackend::new(80, 24);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        let mut state = AppState {
            details_error: Some("Failed to fetch details: network timeout".to_string()),
            ..Default::default()
        };
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                draw(frame, frame.area(), &mut state, &theme);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let content = buffer
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        assert!(content.contains("Error Loading Details"));
        assert!(content.contains("Retry"));
        assert!(content.contains("Back"));
    }

    #[test]
    fn test_synopsis_wrap_clamping() {
        let backend = ratatui::backend::TestBackend::new(80, 24);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        let mut state = AppState {
            selected_details: Some(MediaDetails {
                id: ProviderMediaId {
                    provider: ProviderKind::MovieBox,
                    value: "test".to_string(),
                },
                title: "Test Movie".to_string(),
                media_type: MediaType::Movie,
                year: Some("2024".to_string()),
                description: Some("A very long synopsis that will definitely exceed the single line boundary and should be clamped cleanly with an ellipsis without overflowing the paragraph bounds.".to_string()),
                tagline: None,
                imdb_rating: None,
                director: None,
                stars: None,
                prints: None,
                audios: None,
                poster_url: None,
                duration: None,
                genres: vec![],
                seasons: vec![],
                dubs: vec![],
            }),
            ..Default::default()
        };
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                draw(frame, frame.area(), &mut state, &theme);
            })
            .unwrap();
    }

    #[test]
    fn test_details_footer_contextual_hints() {
        let theme = Theme::mocha();
        let mut state = AppState::default();

        state.details_pane = crate::tui::state::DetailsPane::Streams;
        state.subtitle_list = vec![("English".to_string(), "http://sub".to_string())];
        let (primary, secondary) = details_footer(&state, &theme, 120, false);
        let mut all_spans = primary;
        all_spans.extend(secondary);
        let footer_text: String = all_spans.iter().map(|s| s.content.as_ref()).collect();
        assert!(footer_text.contains("[Enter] Play"));
        assert!(!footer_text.contains("[o] Open With"));
        assert!(footer_text.contains("[d] Download"));
        assert!(footer_text.contains("[f] Favorite"));
        assert!(footer_text.contains("[i] Info"));
        assert!(!footer_text.contains("Provider"));
        assert!(!footer_text.contains("[Esc] Back"));

        let (compact_primary, compact_secondary) = details_footer(&state, &theme, 70, false);
        let mut compact_spans = compact_primary;
        compact_spans.extend(compact_secondary);
        let compact_text: String = compact_spans.iter().map(|s| s.content.as_ref()).collect();
        assert!(compact_text.contains("[d] Save"));
        assert!(!compact_text.contains("Provider"));
        assert!(!compact_text.contains("[Esc] Back"));

        state.details_pane = crate::tui::state::DetailsPane::Seasons;
        let (primary, secondary) = details_footer(&state, &theme, 120, false);
        let mut all_spans = primary;
        all_spans.extend(secondary);
        let footer_text: String = all_spans.iter().map(|s| s.content.as_ref()).collect();
        assert!(footer_text.contains("[Enter] Select"));
        assert!(footer_text.contains("[d] Download Season"));
        assert!(footer_text.contains("[Tab] Streams"));
        assert!(footer_text.contains("[f] Favorite"));
        assert!(footer_text.contains("[i] Info"));
        assert!(!footer_text.contains("[Esc] Back"));

        state.details_pane = crate::tui::state::DetailsPane::Episodes;
        let (primary, secondary) = details_footer(&state, &theme, 120, false);
        let mut all_spans = primary;
        all_spans.extend(secondary);
        let footer_text: String = all_spans.iter().map(|s| s.content.as_ref()).collect();
        assert!(footer_text.contains("[Enter] Select"));
        assert!(footer_text.contains("[d] Download Episode"));
        assert!(footer_text.contains("[Tab] Streams"));
        assert!(footer_text.contains("[f] Favorite"));
        assert!(footer_text.contains("[i] Info"));
        assert!(!footer_text.contains("[Esc] Back"));
    }

    #[test]
    fn test_episode_list_zero_padding_and_alignment() {
        let backend = ratatui::backend::TestBackend::new(100, 30);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        let mut state = AppState {
            active_subject_id: Some("test_series".to_string()),
            selected_details: Some(MediaDetails {
                id: ProviderMediaId {
                    provider: ProviderKind::MovieBox,
                    value: "test_series".to_string(),
                },
                title: "Test Series".to_string(),
                media_type: MediaType::Series,
                year: Some("2024".to_string()),
                description: None,
                tagline: None,
                imdb_rating: None,
                director: None,
                stars: None,
                prints: None,
                audios: None,
                poster_url: None,
                duration: None,
                genres: vec![],
                seasons: vec![Season {
                    number: 1,
                    episodes: vec![
                        Episode {
                            season: 1,
                            number: 1,
                            title: None,
                            overview: None,
                        },
                        Episode {
                            season: 1,
                            number: 2,
                            title: None,
                            overview: None,
                        },
                        Episode {
                            season: 1,
                            number: 10,
                            title: None,
                            overview: None,
                        },
                    ],
                }],
                dubs: vec![],
            }),
            available_seasons: vec![Season {
                number: 1,
                episodes: vec![
                    Episode {
                        season: 1,
                        number: 1,
                        title: None,
                        overview: None,
                    },
                    Episode {
                        season: 1,
                        number: 2,
                        title: None,
                        overview: None,
                    },
                    Episode {
                        season: 1,
                        number: 10,
                        title: None,
                        overview: None,
                    },
                ],
            }],
            available_episode_numbers: vec![vec![1, 2, 10]],
            details_pane: crate::tui::state::DetailsPane::Episodes,
            ..Default::default()
        };
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                draw(frame, frame.area(), &mut state, &theme);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let content = buffer
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        assert!(content.contains("Episode 01"));
        assert!(content.contains("Episode 02"));
        assert!(content.contains("Episode 10"));
        assert!(!content.contains("· ·"));
        assert!(!content.contains("·  EP"));
    }
    #[test]
    fn test_episode_list_progress_and_long_title_bounded() {
        let backend = ratatui::backend::TestBackend::new(80, 24);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        let mut state = AppState {
            active_subject_id: Some("series_test".to_string()),
            selected_details: Some(MediaDetails {
                id: ProviderMediaId {
                    provider: ProviderKind::MovieBox,
                    value: "series_test".to_string(),
                },
                title: "Series Test".to_string(),
                media_type: MediaType::Series,
                year: Some("2024".to_string()),
                description: None,
                tagline: None,
                imdb_rating: None,
                director: None,
                stars: None,
                prints: None,
                audios: None,
                poster_url: None,
                duration: None,
                genres: vec![],
                seasons: vec![Season {
                    number: 1,
                    episodes: vec![Episode {
                        season: 1,
                        number: 1,
                        title: Some(
                            "Very Long Episode Title That Exceeds Normal Pane Width Substantially"
                                .to_string(),
                        ),
                        overview: None,
                    }],
                }],
                dubs: vec![],
            }),
            available_seasons: vec![Season {
                number: 1,
                episodes: vec![Episode {
                    season: 1,
                    number: 1,
                    title: Some(
                        "Very Long Episode Title That Exceeds Normal Pane Width Substantially"
                            .to_string(),
                    ),
                    overview: None,
                }],
            }],
            available_episode_numbers: vec![vec![1]],
            details_pane: crate::tui::state::DetailsPane::Episodes,
            ..Default::default()
        };
        state.history.update_progress(
            crate::history::WatchHistoryItem {
                provider: "moviebox".to_string(),
                subject_id: "series_test".to_string(),
                title: "Series Test".to_string(),
                cover_url: None,
                stype: 2,
                release_year: "2024".to_string(),
                season: 1,
                episode: 1,
                timestamp: 1000,
                duration_seconds: Some(1200),
                progress_seconds: 600,
                completed: false,
                stream_filename: None,
            },
            600,
            Some(1200),
            false,
        );
        let theme = Theme::mocha();
        terminal
            .draw(|frame| {
                draw(frame, frame.area(), &mut state, &theme);
            })
            .unwrap();
        let buffer = terminal.backend().buffer();
        let content = buffer
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        assert!(content.contains("Episode 01"));
        assert!(content.contains("50%"));
    }

    #[test]
    fn test_details_header_metadata_suppresses_empty_duration_and_double_middot() {
        let backend = ratatui::backend::TestBackend::new(100, 30);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        let mut state = AppState {
            active_subject_id: Some("test_series_metadata".to_string()),
            selected_details: Some(MediaDetails {
                id: ProviderMediaId {
                    provider: ProviderKind::MovieBox,
                    value: "test_series_metadata".to_string(),
                },
                title: "Breaking Bad".to_string(),
                media_type: MediaType::Series,
                year: Some("2008".to_string()),
                description: None,
                tagline: None,
                imdb_rating: Some("9.5".to_string()),
                director: None,
                stars: None,
                prints: None,
                audios: None,
                poster_url: None,
                duration: Some("".to_string()),
                genres: vec![],
                seasons: vec![Season {
                    number: 1,
                    episodes: vec![],
                }],
                dubs: vec![],
            }),
            available_seasons: vec![Season {
                number: 1,
                episodes: vec![],
            }],
            ..Default::default()
        };
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                draw(frame, frame.area(), &mut state, &theme);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let content = buffer
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        assert!(content.contains("2008"));
        assert!(content.contains("Series"));
        assert!(content.contains("9.5"));
        assert!(!content.contains("·  ·"));
        assert!(!content.contains("· ·"));
    }

    #[test]
    fn test_responsive_selector_panes_single_pane_on_narrow_screen() {
        use crate::tui::state::DetailsPane;
        let all_panes = vec![
            DetailsPane::Languages,
            DetailsPane::Seasons,
            DetailsPane::Episodes,
        ];

        let narrow = visible_selector_panes(&all_panes, DetailsPane::Languages, 50);
        assert_eq!(narrow, vec![DetailsPane::Languages]);

        let narrow_season = visible_selector_panes(&all_panes, DetailsPane::Seasons, 60);
        assert_eq!(narrow_season, vec![DetailsPane::Seasons]);
        let wide = visible_selector_panes(&all_panes, DetailsPane::Languages, 100);
        assert_eq!(wide.len(), 3);
    }

    #[test]
    fn test_pane_title_compact_width_does_not_overflow() {
        use crate::tui::state::DetailsPane;
        let state = AppState {
            selected_details: Some(MediaDetails {
                id: ProviderMediaId {
                    provider: ProviderKind::MovieBox,
                    value: "dubs_test".to_string(),
                },
                title: "Dubs Test".to_string(),
                media_type: MediaType::Movie,
                year: None,
                description: None,
                tagline: None,
                imdb_rating: None,
                director: None,
                stars: None,
                prints: None,
                audios: None,
                poster_url: None,
                duration: None,
                genres: vec![],
                seasons: vec![],
                dubs: vec![
                    AudioTrackOption {
                        subject_id: "1".to_string(),
                        language: "Original".to_string(),
                        label: "Original".to_string(),
                    },
                    AudioTrackOption {
                        subject_id: "2".to_string(),
                        language: "Hindi".to_string(),
                        label: "Hindi".to_string(),
                    },
                ],
            }),
            basic_terminal: false,
            ..Default::default()
        };

        let title_wide = pane_title("Audio", 2, DetailsPane::Languages, true, &state, 40, false);
        assert_eq!(title_wide.to_string(), " › Audio (2) ");

        let title_unfocused =
            pane_title("Audio", 2, DetailsPane::Languages, false, &state, 40, false);
        assert_eq!(title_unfocused.to_string(), " Audio (2) ");

        let title_narrow = pane_title("Audio", 2, DetailsPane::Languages, true, &state, 10, false);
        assert_eq!(title_narrow.to_string(), " › Audio ");
    }
    #[test]
    fn test_details_screen_renders_in_narrow_terminal_without_clipping() {
        let backend = ratatui::backend::TestBackend::new(50, 35);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        let mut state = AppState {
            active_subject_id: Some("breaking_bad".to_string()),
            selected_details: Some(MediaDetails {
                id: ProviderMediaId {
                    provider: ProviderKind::MovieBox,
                    value: "breaking_bad".to_string(),
                },
                title: "Breaking Bad".to_string(),
                media_type: MediaType::Series,
                year: Some("2008".to_string()),
                genres: vec!["Crime".to_string(), "Drama".to_string(), "Thriller".to_string()],
                description: Some("A chemistry teacher diagnosed with inoperable lung cancer turns to manufacturing and selling methamphetamine.".to_string()),
                tagline: None,
                imdb_rating: Some("9.5".to_string()),
                director: None,
                stars: None,
                prints: None,
                audios: None,
                poster_url: None,
                duration: Some("45m".to_string()),
                seasons: vec![Season {
                    number: 1,
                    episodes: (1..=7).map(|n| Episode { season: 1, number: n, title: None, overview: None }).collect(),
                }],
                dubs: vec![
                    AudioTrackOption { subject_id: "1".to_string(), language: "Original".to_string(), label: "Original".to_string() },
                    AudioTrackOption { subject_id: "2".to_string(), language: "Hindi".to_string(), label: "Hindi".to_string() },
                    AudioTrackOption { subject_id: "3".to_string(), language: "Spanish (LA)".to_string(), label: "Spanish (LA)".to_string() },
                    AudioTrackOption { subject_id: "4".to_string(), language: "Portuguese (Brazil)".to_string(), label: "Portuguese (Brazil)".to_string() },
                ],
            }),
            available_seasons: vec![Season {
                number: 1,
                episodes: (1..=7).map(|n| Episode { season: 1, number: n, title: None, overview: None }).collect(),
            }],
            available_episode_numbers: vec![vec![1, 2, 3]],
            details_pane: crate::tui::state::DetailsPane::Languages,
            ..Default::default()
        };
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                draw(frame, frame.area(), &mut state, &theme);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let content = buffer
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();

        assert!(content.contains("Breaking Bad"));
        assert!(content.contains("Portuguese (Brazil)"));
    }
    #[test]
    fn test_details_header_compact_content_height() {
        let details = MediaDetails {
            id: ProviderMediaId {
                provider: ProviderKind::MovieBox,
                value: "ek_deewane".to_string(),
            },
            title: "Ek Deewane Ki Deewaniyat".to_string(),
            media_type: MediaType::Movie,
            year: Some("2025".to_string()),
            description: Some("When a powerful politician falls for a strong-willed superstar, their passionate romance quickly spirals into a dangerous game of obsession, pride, and heartbreak.".to_string()),
            tagline: None,
            imdb_rating: Some("4.6".to_string()),
            director: None,
            stars: None,
            prints: None,
            audios: None,
            poster_url: Some("https://example.com/poster.jpg".to_string()),
            duration: Some("2h 20m".to_string()),
            genres: vec![],
            seasons: vec![],
            dubs: vec![
                AudioTrackOption {
                    subject_id: "1".to_string(),
                    language: "Original Audio".to_string(),
                    label: "Original Audio".to_string(),
                },
                AudioTrackOption {
                    subject_id: "2".to_string(),
                    language: "Hindi dub".to_string(),
                    label: "Hindi dub".to_string(),
                },
            ],
        };

        let area = Rect::new(0, 0, 70, 24);
        let tier = DetailsLayoutTier::for_area(area);
        let height_with_synopsis = tier.header_height(area, Some(&details));
        assert_eq!(height_with_synopsis, 8);

        let mut details_empty = details.clone();
        details_empty.description = None;
        let height_empty = tier.header_height(area, Some(&details_empty));
        assert_eq!(height_empty, 5);
    }

    #[test]
    fn test_details_header_height_stable_with_poster_across_audio_dub_synopsis_lengths() {
        let details_original = MediaDetails {
            id: ProviderMediaId {
                provider: ProviderKind::MovieBox,
                value: "100".to_string(),
            },
            title: "Obsession".to_string(),
            media_type: MediaType::Movie,
            year: Some("2026".to_string()),
            description: Some("After breaking the mysterious \"One Wish Willow\" to win his crush's heart, a hopeless romantic finds himself getting exactly what he asked for but soon discovers that some desires come at a dark, si...".to_string()),
            tagline: None,
            imdb_rating: Some("7.8".to_string()),
            director: None,
            stars: None,
            prints: None,
            audios: None,
            poster_url: Some("https://example.com/obsession.jpg".to_string()),
            duration: Some("1h 49m".to_string()),
            genres: vec![],
            seasons: vec![],
            dubs: vec![],
        };
        let mut details_hindi = details_original.clone();
        details_hindi.description = Some(
            "A hopeless romantic's wish for his crush's love triggers a dark enchantment."
                .to_string(),
        );
        details_hindi.duration = Some("1h 40m".to_string());

        let mut details_empty_synopsis = details_original.clone();
        details_empty_synopsis.description = None;

        let area = Rect::new(0, 0, 120, 30);
        let tier = DetailsLayoutTier::for_area(area);

        let height_original = tier.header_height(area, Some(&details_original));
        let height_hindi = tier.header_height(area, Some(&details_hindi));
        let height_empty = tier.header_height(area, Some(&details_empty_synopsis));

        assert_eq!(height_original, 8);
        assert_eq!(height_hindi, 8);
        assert_eq!(height_empty, 8);
    }

    #[test]
    fn test_details_audio_fallback_from_dubs() {
        let backend = ratatui::backend::TestBackend::new(120, 30);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        let mut state = AppState {
            selected_details: Some(MediaDetails {
                id: ProviderMediaId {
                    provider: ProviderKind::MovieBox,
                    value: "ek_deewane".to_string(),
                },
                title: "Ek Deewane Ki Deewaniyat".to_string(),
                media_type: MediaType::Movie,
                year: Some("2025".to_string()),
                description: Some(
                    "When a powerful politician falls for a strong-willed superstar.".to_string(),
                ),
                tagline: None,
                imdb_rating: Some("4.6".to_string()),
                director: None,
                stars: None,
                prints: None,
                audios: None,
                poster_url: Some("https://example.com/poster.jpg".to_string()),
                duration: Some("2h 20m".to_string()),
                genres: vec![],
                seasons: vec![],
                dubs: vec![
                    AudioTrackOption {
                        subject_id: "1".to_string(),
                        language: "Original Audio".to_string(),
                        label: "Original Audio".to_string(),
                    },
                    AudioTrackOption {
                        subject_id: "2".to_string(),
                        language: "Hindi dub".to_string(),
                        label: "Hindi dub".to_string(),
                    },
                ],
            }),
            ..Default::default()
        };
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                draw(frame, frame.area(), &mut state, &theme);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let content = buffer
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();

        assert!(content.contains("Ek Deewane Ki Deewaniyat"));
        assert!(content.contains("2025"));
        assert!(content.contains("Movie"));
        assert!(content.contains("Audio (2)"));
        assert!(content.contains("Original"));
        assert!(content.contains("MovieBox"));
        assert!(content.contains("No Art"));
    }

    #[test]
    fn test_details_no_flash_on_unsettled_streams() {
        let backend = ratatui::backend::TestBackend::new(120, 30);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        let mut state = AppState {
            selected_details: Some(MediaDetails {
                id: ProviderMediaId {
                    provider: ProviderKind::MovieBox,
                    value: "ek_deewane".to_string(),
                },
                title: "Ek Deewane Ki Deewaniyat".to_string(),
                media_type: MediaType::Movie,
                year: Some("2025".to_string()),
                description: Some("Description".to_string()),
                tagline: None,
                imdb_rating: Some("4.6".to_string()),
                director: None,
                stars: None,
                prints: None,
                audios: None,
                poster_url: None,
                duration: Some("2h 20m".to_string()),
                genres: vec![],
                seasons: vec![],
                dubs: vec![
                    AudioTrackOption {
                        subject_id: "1".to_string(),
                        language: "Original".to_string(),
                        label: "Original".to_string(),
                    },
                    AudioTrackOption {
                        subject_id: "2".to_string(),
                        language: "Hindi".to_string(),
                        label: "Hindi".to_string(),
                    },
                ],
            }),
            language_chosen: true,
            has_streams_settled: false,
            is_fetching_streams: false,
            is_loading: false,
            selected_resources: vec![],
            ..Default::default()
        };
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                draw(frame, frame.area(), &mut state, &theme);
            })
            .unwrap();

        let content_unsettled = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect::<String>();

        assert!(content_unsettled.contains("Loading streams"));
        assert!(!content_unsettled.contains("No stream sources found"));

        state.has_streams_settled = true;
        terminal
            .draw(|frame| {
                draw(frame, frame.area(), &mut state, &theme);
            })
            .unwrap();

        let content_settled = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect::<String>();

        assert!(content_settled.contains("No stream sources found"));
    }

    #[test]
    fn test_details_poster_no_art_basic_terminal() {
        let backend = ratatui::backend::TestBackend::new(120, 30);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        let mut state = AppState {
            basic_terminal: true,
            selected_details: Some(MediaDetails {
                id: ProviderMediaId {
                    provider: ProviderKind::MovieBox,
                    value: "sample".to_string(),
                },
                title: "Sample Movie".to_string(),
                media_type: MediaType::Movie,
                year: Some("2024".to_string()),
                description: Some("A movie synopsis for testing.".to_string()),
                tagline: None,
                imdb_rating: None,
                director: None,
                stars: None,
                prints: None,
                audios: None,
                poster_url: None,
                duration: None,
                genres: vec![],
                seasons: vec![],
                dubs: vec![],
            }),
            ..Default::default()
        };
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                draw(frame, frame.area(), &mut state, &theme);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let content = buffer
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();

        assert!(content.contains("[No Art]"));
    }

    #[test]
    fn test_details_metadata_audio_summary() {
        let backend = ratatui::backend::TestBackend::new(120, 30);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        let mut state = AppState {
            selected_details: Some(MediaDetails {
                id: ProviderMediaId {
                    provider: ProviderKind::MovieBox,
                    value: "bb_test".to_string(),
                },
                title: "Breaking Bad".to_string(),
                media_type: MediaType::Series,
                year: Some("2008".to_string()),
                description: Some("Chemistry teacher".to_string()),
                tagline: None,
                imdb_rating: Some("9.5".to_string()),
                director: None,
                stars: None,
                prints: None,
                audios: None,
                poster_url: None,
                duration: None,
                genres: vec!["Crime".to_string(), "Drama".to_string()],
                seasons: vec![],
                dubs: vec![
                    AudioTrackOption {
                        subject_id: "1".to_string(),
                        language: "Original".to_string(),
                        label: "Original".to_string(),
                    },
                    AudioTrackOption {
                        subject_id: "2".to_string(),
                        language: "Hindi".to_string(),
                        label: "Hindi".to_string(),
                    },
                    AudioTrackOption {
                        subject_id: "3".to_string(),
                        language: "Spanish (LA)".to_string(),
                        label: "Spanish (LA)".to_string(),
                    },
                    AudioTrackOption {
                        subject_id: "4".to_string(),
                        language: "Portuguese (BR)".to_string(),
                        label: "Portuguese (BR)".to_string(),
                    },
                ],
            }),
            ..Default::default()
        };
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                draw(frame, frame.area(), &mut state, &theme);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let content = buffer
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();

        assert!(content.contains("Audio (4)"));
        assert!(!content.contains("Audio: 4 Tracks"));
        assert!(!content.contains("Audio: Original, Hindi, Spanish (LA), Portuguese (BR)"));
    }

    #[test]
    fn test_details_screen_layout_wide_and_compact() {
        let wide_area = Rect::new(0, 0, 120, 35);
        let wide_layout = details_screen_layout(wide_area, None);
        assert_eq!(wide_layout.workflow_area.height, 0);

        let compact_area = Rect::new(0, 0, 75, 35);
        let compact_layout = details_screen_layout(compact_area, None);
        assert_eq!(compact_layout.workflow_area.height, 1);
    }

    #[test]
    fn test_stream_table_deduplication() {
        assert_eq!(
            clean_stream_release_title("Pilot S01E01 Multi-Res hevc"),
            "Pilot S01E01"
        );
        assert_eq!(
            clean_stream_release_title("Breaking Bad S01E01 1080p HEVC"),
            "Breaking Bad S01E01"
        );
        assert_eq!(
            clean_stream_release_title("Inception 2010 1080p x264"),
            "Inception 2010"
        );
        assert_eq!(clean_stream_release_title("Short Film"), "Short Film");
    }

    #[test]
    fn test_episode_item_spacing() {
        let check_sym = "✓ ";
        let play_sym = "▶ ";
        let unwatched_sym = "  ";

        assert_eq!(crate::tui::text::width(check_sym), 2);
        assert_eq!(crate::tui::text::width(play_sym), 2);
        assert_eq!(crate::tui::text::width(unwatched_sym), 2);
    }

    #[test]
    fn test_details_background_unfocused_when_modal_active() {
        let backend = ratatui::backend::TestBackend::new(120, 30);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        let mut state = AppState {
            selected_details: Some(MediaDetails {
                id: ProviderMediaId {
                    provider: ProviderKind::MovieBox,
                    value: "sample".to_string(),
                },
                title: "Sample Movie".to_string(),
                media_type: MediaType::Movie,
                year: Some("2024".to_string()),
                description: Some("Synopsis".to_string()),
                tagline: None,
                imdb_rating: None,
                director: None,
                stars: None,
                prints: None,
                audios: None,
                poster_url: None,
                duration: None,
                genres: vec![],
                seasons: vec![],
                dubs: vec![
                    AudioTrackOption {
                        subject_id: "sample".to_string(),
                        language: "Original".to_string(),
                        label: "Original".to_string(),
                    },
                    AudioTrackOption {
                        subject_id: "sample-hi".to_string(),
                        language: "Hindi".to_string(),
                        label: "Hindi".to_string(),
                    },
                ],
            }),
            selected_resources: vec![Release {
                provider: ProviderKind::MovieBox,
                filename: "Sample Stream Multi-Res hevc".to_string(),
                quality: Some("Multi".to_string()),
                codec: Some("HEVC".to_string()),
                language: None,
                size_bytes: Some(1_600_000_000),
                season: None,
                episode: None,
                mirrors: vec![],
                resource_id: Some("res-1".to_string()),
            }],
            details_pane: crate::tui::state::DetailsPane::Streams,
            show_overview_modal: true,
            overview_modal_title: "Overview Modal".to_string(),
            overview_modal_content: "Overview content".to_string(),
            basic_terminal: false,
            ..Default::default()
        };
        state.language_list_state.select(Some(0));
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                draw(frame, frame.area(), &mut state, &theme);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let content = buffer
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();

        assert!(content.contains("Overview Modal"));
        assert!(!content.contains("› Streams"));
        assert!(content.contains("Multi"));
        assert!(content.contains("Hindi"));

        for y in 0..30 {
            for x in 0..120 {
                let cell = &buffer[(x, y)];
                if x < 20
                    && cell.symbol() == "M"
                    && x + 4 < 120
                    && buffer[(x + 1, y)].symbol() == "u"
                {
                    assert_eq!(
                        cell.style().fg,
                        theme.muted.fg,
                        "Multi badge foreground should be muted"
                    );
                }
                if cell.symbol() == "H" && x + 4 < 120 && buffer[(x + 1, y)].symbol() == "i" {
                    assert_eq!(
                        cell.style().fg,
                        theme.muted.fg,
                        "Hindi text foreground should be muted"
                    );
                }
            }
        }
    }

    #[test]
    fn test_details_empty_streams_message_dimmed_when_modal_active() {
        let backend = ratatui::backend::TestBackend::new(120, 30);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        let mut state = AppState {
            selected_details: Some(MediaDetails {
                id: ProviderMediaId {
                    provider: ProviderKind::MovieBox,
                    value: "sample".to_string(),
                },
                title: "Sample Movie".to_string(),
                media_type: MediaType::Movie,
                year: Some("2024".to_string()),
                description: Some("Synopsis".to_string()),
                tagline: None,
                imdb_rating: None,
                director: None,
                stars: None,
                prints: None,
                audios: None,
                poster_url: None,
                duration: None,
                genres: vec![],
                seasons: vec![],
                dubs: vec![
                    AudioTrackOption {
                        subject_id: "sample".to_string(),
                        language: "Original".to_string(),
                        label: "Original".to_string(),
                    },
                    AudioTrackOption {
                        subject_id: "sample-hi".to_string(),
                        language: "Hindi".to_string(),
                        label: "Hindi".to_string(),
                    },
                ],
            }),
            selected_resources: vec![],
            language_chosen: false,
            show_overview_modal: true,
            overview_modal_title: "Sample Movie · Synopsis".to_string(),
            overview_modal_content: "Overview content".to_string(),
            basic_terminal: false,
            ..Default::default()
        };
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                draw(frame, frame.area(), &mut state, &theme);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let mut found_choose = false;
        for y in 0..30 {
            for x in 0..120 {
                let cell = &buffer[(x, y)];
                if cell.symbol() == "C"
                    && x + 6 < 120
                    && buffer[(x + 1, y)].symbol() == "h"
                    && buffer[(x + 2, y)].symbol() == "o"
                    && buffer[(x + 3, y)].symbol() == "o"
                {
                    found_choose = true;
                    assert_eq!(
                        cell.style().fg,
                        theme.muted.fg,
                        "Choose an audio track text should be muted when modal is active"
                    );
                }
            }
        }
        assert!(
            found_choose,
            "Expected to find 'Choose an audio track' on screen"
        );
    }
    #[test]
    fn test_details_scrollbars_hidden_when_overview_modal_active() {
        let backend = ratatui::backend::TestBackend::new(120, 30);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        let dubs = (0..10)
            .map(|i| AudioTrackOption {
                subject_id: format!("dub-{i}"),
                language: format!("Lang {i}"),
                label: format!("Lang {i}"),
            })
            .collect();
        let mut state = AppState {
            selected_details: Some(MediaDetails {
                id: ProviderMediaId {
                    provider: ProviderKind::MovieBox,
                    value: "sample".to_string(),
                },
                title: "Sample Movie".to_string(),
                media_type: MediaType::Movie,
                year: Some("2024".to_string()),
                description: Some("Synopsis".to_string()),
                tagline: None,
                imdb_rating: None,
                director: None,
                stars: None,
                prints: None,
                audios: None,
                poster_url: None,
                duration: None,
                genres: vec![],
                seasons: vec![],
                dubs,
            }),
            show_overview_modal: false,
            basic_terminal: false,
            ..Default::default()
        };
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                draw(frame, frame.area(), &mut state, &theme);
            })
            .unwrap();

        let buffer_without_modal = terminal.backend().buffer().clone();
        let symbols_without_modal = buffer_without_modal
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        assert!(symbols_without_modal.contains('▲'));
        assert!(symbols_without_modal.contains('█'));

        state.show_overview_modal = true;
        terminal
            .draw(|frame| {
                draw(frame, frame.area(), &mut state, &theme);
            })
            .unwrap();

        let buffer_with_modal = terminal.backend().buffer().clone();
        let symbols_with_modal = buffer_with_modal
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        assert!(!symbols_with_modal.contains('▲'));
        assert!(!symbols_with_modal.contains('█'));
    }

    #[test]
    fn test_active_overview_resolution_series_and_episodes() {
        let mut state = AppState {
            selected_details: Some(MediaDetails {
                id: ProviderMediaId {
                    provider: ProviderKind::MovieBox,
                    value: "series_1".to_string(),
                },
                title: "Test Series".to_string(),
                media_type: MediaType::Series,
                year: Some("2024".to_string()),
                description: Some("Full series description here.".to_string()),
                tagline: None,
                imdb_rating: None,
                director: None,
                stars: None,
                prints: None,
                audios: None,
                poster_url: None,
                duration: None,
                genres: vec![],
                seasons: vec![Season {
                    number: 1,
                    episodes: vec![
                        Episode {
                            season: 1,
                            number: 1,
                            title: Some("Pilot Episode".to_string()),
                            overview: Some("Episode 1 overview text.".to_string()),
                        },
                        Episode {
                            season: 1,
                            number: 2,
                            title: None,
                            overview: None,
                        },
                    ],
                }],
                dubs: vec![],
            }),
            available_seasons: vec![Season {
                number: 1,
                episodes: vec![
                    Episode {
                        season: 1,
                        number: 1,
                        title: Some("Pilot Episode".to_string()),
                        overview: Some("Episode 1 overview text.".to_string()),
                    },
                    Episode {
                        season: 1,
                        number: 2,
                        title: None,
                        overview: None,
                    },
                ],
            }],
            available_episode_numbers: vec![vec![1, 2]],
            details_pane: crate::tui::state::DetailsPane::Languages,
            ..Default::default()
        };

        let (series_title, series_desc) = state.active_overview().unwrap();
        assert_eq!(series_title, "Test Series · Synopsis");
        assert_eq!(series_desc, "Full series description here.");

        state.details_pane = crate::tui::state::DetailsPane::Episodes;
        state.episode_list_state.select(Some(0));

        let (ep_title, ep_desc) = state.active_overview().unwrap();
        assert_eq!(ep_title, "Test Series · S01E01 · Pilot Episode");
        assert_eq!(ep_desc, "Episode 1 overview text.");

        state.episode_list_state.select(Some(1));
        let (ep2_title, ep2_desc) = state.active_overview().unwrap();
        assert_eq!(ep2_title, "Test Series · Synopsis");
        assert_eq!(ep2_desc, "Full series description here.");
    }

    #[test]
    fn test_overview_modal_renders_in_details_screen() {
        let backend = ratatui::backend::TestBackend::new(100, 30);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        let mut state = AppState {
            selected_details: Some(MediaDetails {
                id: ProviderMediaId {
                    provider: ProviderKind::MovieBox,
                    value: "sample".to_string(),
                },
                title: "Sample Movie".to_string(),
                media_type: MediaType::Movie,
                year: Some("2024".to_string()),
                description: Some("Short synopsis".to_string()),
                tagline: None,
                imdb_rating: None,
                director: None,
                stars: None,
                prints: None,
                audios: None,
                poster_url: None,
                duration: None,
                genres: vec![],
                seasons: vec![],
                dubs: vec![],
            }),
            show_overview_modal: true,
            overview_modal_title: "Test Movie · Synopsis".to_string(),
            overview_modal_content: "This is the complete movie summary rendered inside modal."
                .to_string(),
            ..Default::default()
        };
        let theme = Theme::mocha();

        terminal
            .draw(|frame| {
                draw(frame, frame.area(), &mut state, &theme);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let content = buffer
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        assert!(content.contains("Test Movie · Synopsis"));
        assert!(content.contains("complete movie summary rendered"));
        assert!(!content.contains("[Esc] Close"));
    }

    #[test]
    fn test_addon_filter_bar_renders_statuses_and_filters_streams() {
        use crate::providers::addons::{AddonStreamState, AddonStreamStatus};
        use ratatui::{Terminal, backend::TestBackend};

        let mut state = AppState {
            selected_details: Some(MediaDetails {
                id: ProviderMediaId {
                    provider: ProviderKind::Addons,
                    value: "movie:tt1234567".to_string(),
                },
                title: "Test Movie".to_string(),
                media_type: MediaType::Movie,
                year: Some("2025".to_string()),
                description: None,
                tagline: None,
                imdb_rating: None,
                director: None,
                stars: None,
                prints: None,
                audios: None,
                poster_url: None,
                duration: None,
                genres: vec![],
                seasons: vec![],
                dubs: vec![],
            }),
            active_subject_id: Some("movie:tt1234567".to_string()),
            selected_resources: vec![
                Release {
                    provider: ProviderKind::Addons,
                    filename: "Test.Movie.1080p.Torrentio.mkv".to_string(),
                    quality: Some("1080p".to_string()),
                    codec: Some("H264".to_string()),
                    language: None,
                    size_bytes: Some(1_000_000_000),
                    season: None,
                    episode: None,
                    mirrors: vec![SourceMirror {
                        label: "Torrentio · Torrent · 45 seeds".to_string(),
                        resolver_url: "http://127.0.0.1:8080/t1".to_string(),
                        headers: vec![],
                        direct_file: true,
                    }],
                    resource_id: None,
                },
                Release {
                    provider: ProviderKind::Addons,
                    filename: "Test.Movie.720p.PenguPlay.mp4".to_string(),
                    quality: Some("720p".to_string()),
                    codec: Some("H264".to_string()),
                    language: None,
                    size_bytes: Some(500_000_000),
                    season: None,
                    episode: None,
                    mirrors: vec![SourceMirror {
                        label: "PenguPlay · Direct".to_string(),
                        resolver_url: "https://example.com/p1.mp4".to_string(),
                        headers: vec![],
                        direct_file: true,
                    }],
                    resource_id: None,
                },
            ],
            addon_stream_statuses: vec![
                AddonStreamStatus {
                    name: "Torrentio".to_string(),
                    state: AddonStreamState::Found(1),
                },
                AddonStreamStatus {
                    name: "PenguPlay".to_string(),
                    state: AddonStreamState::Found(1),
                },
                AddonStreamStatus {
                    name: "EmptyAddon".to_string(),
                    state: AddonStreamState::Empty,
                },
                AddonStreamStatus {
                    name: "BrokenAddon".to_string(),
                    state: AddonStreamState::Failed("timed out".to_string()),
                },
            ],
            has_streams_settled: true,
            details_pane: crate::tui::state::DetailsPane::Streams,
            ..Default::default()
        };

        assert!(addon_filter_bar_visible(&state));
        assert_eq!(state.visible_resources().len(), 2);

        state.set_addon_filter(Some("PenguPlay".to_string()));
        assert_eq!(state.visible_resources().len(), 1);
        assert_eq!(
            state.visible_resources()[0].filename,
            "Test.Movie.720p.PenguPlay.mp4"
        );

        let backend = TestBackend::new(100, 26);
        let mut terminal = Terminal::new(backend).unwrap();
        let theme = Theme::default();
        terminal
            .draw(|frame| {
                draw(frame, frame.area(), &mut state, &theme);
            })
            .unwrap();

        let rendered: String = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(rendered.contains("All (2)"));
        assert!(rendered.contains("Torrentio (1)"));
        assert!(rendered.contains("PenguPlay (1)"));
        assert!(rendered.contains("EmptyAddon (0)"));
        assert!(rendered.contains("BrokenAddon (!)"));
    }
