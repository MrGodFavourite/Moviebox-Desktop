//! Details screen state: metadata, action buttons, season/episode/language pickers,
//! stream filter bar (Source, Quality, Language), and stream list.

use moviebox_tui::providers::models::{MediaDetails, ProviderKind, Release, SubtitleOption};
use moviebox_tui::tui::widgets::extract_nuvio_badges;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterKind {
    Source,
    Quality,
    Language,
}

impl FilterKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Source => "Source",
            Self::Quality => "Quality",
            Self::Language => "Language",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QuickChip {
    #[default]
    All,
    Uhd4k,
    FullHd,
    DolbyVision,
    Atmos,
}

impl QuickChip {
    pub const ALL: [Self; 5] = [
        Self::All,
        Self::Uhd4k,
        Self::FullHd,
        Self::DolbyVision,
        Self::Atmos,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Uhd4k => "4K (2160p)",
            Self::FullHd => "1080p",
            Self::DolbyVision => "Dolby Vision",
            Self::Atmos => "Atmos",
        }
    }

    pub fn matches(self, rel: &Release) -> bool {
        let lower_name = rel.filename.to_ascii_lowercase();
        let lower_src = rel.source_label().to_ascii_lowercase();
        match self {
            Self::All => true,
            Self::Uhd4k => rel.resolution_i64() >= 2160 || lower_name.contains("2160"),
            Self::FullHd => rel.resolution_i64() == 1080 || lower_name.contains("1080"),
            Self::DolbyVision => {
                let b = extract_nuvio_badges(rel);
                b.hdr.is_some_and(|h| {
                    h.to_ascii_lowercase().contains("dv")
                        || h.to_ascii_lowercase().contains("vision")
                }) || lower_name.contains("dolby vision")
                    || lower_name.contains(".dv.")
                    || lower_name.contains("dovi")
                    || lower_src.contains("dv")
            }
            Self::Atmos => {
                let b = extract_nuvio_badges(rel);
                b.audio
                    .is_some_and(|a| a.to_ascii_lowercase().contains("atmos"))
                    || lower_name.contains("atmos")
                    || lower_src.contains("atmos")
            }
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StreamFilter {
    pub quick: QuickChip,
    pub source: Option<String>,
    pub quality: Option<String>,
    pub language: Option<String>,
}

impl StreamFilter {
    pub fn is_active(&self) -> bool {
        self.source.is_some() || self.quality.is_some() || self.language.is_some()
    }

    pub fn clear(&mut self) {
        self.quick = QuickChip::All;
        self.source = None;
        self.quality = None;
        self.language = None;
    }
}

/// Which part of the details screen the keyboard is driving.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DetailsZone {
    /// Play / Favorite / Download / Player buttons.
    Buttons,
    /// Source / Quality / Language filter pills.
    Filters,
    /// The stream list (default).
    #[default]
    Streams,
}

#[derive(Debug, Clone)]
pub struct DetailsState {
    pub details: MediaDetails,
    pub is_favorite: bool,
    pub loading_details: bool,
    pub loading_streams: bool,
    pub resolving_playback: bool,
    pub error: Option<String>,
    pub season_index: usize,
    pub episode_index: usize,
    pub language_index: usize,
    pub streams: Vec<Release>,
    pub subtitles: Vec<SubtitleOption>,
    pub button_index: usize,
    pub zone: DetailsZone,
    pub filter_index: usize,
    pub stream_index: usize,
    pub filter: StreamFilter,
    pub open_filter: Option<FilterKind>,
    /// Season/episode requested by the card that opened this screen (0 = first).
    pub want_season: usize,
    pub want_episode: usize,
    pub scroll_to_focus: bool,
    pub scroll_chips_to_focus: bool,
}

impl DetailsState {
    pub fn new(details: MediaDetails, is_favorite: bool) -> Self {
        Self {
            details,
            is_favorite,
            loading_details: true,
            loading_streams: true,
            resolving_playback: false,
            error: None,
            season_index: 0,
            episode_index: 0,
            language_index: 0,
            streams: Vec::new(),
            subtitles: Vec::new(),
            button_index: 0,
            zone: DetailsZone::Streams,
            filter_index: 0,
            stream_index: 0,
            filter: StreamFilter::default(),
            open_filter: None,
            want_season: 0,
            want_episode: 0,
            scroll_to_focus: false,
            scroll_chips_to_focus: false,
        }
    }

    /// Highlights the dub that matches the opened title. Out of range when none
    /// matches, so `active_subject_id` falls back to the opened title.
    pub fn select_current_dub(&mut self) {
        self.language_index = self
            .details
            .dubs
            .iter()
            .position(|d| d.subject_id == self.details.id.value)
            .unwrap_or(self.details.dubs.len());
    }

    pub fn select_wanted_episode(&mut self) {
        if let Some(s) = self
            .details
            .seasons
            .iter()
            .position(|s| s.number == self.want_season)
        {
            self.season_index = s;
            self.episode_index = self.details.seasons[s]
                .episodes
                .iter()
                .position(|e| e.number == self.want_episode)
                .unwrap_or(0);
        }
    }

    pub fn current_season_number(&self) -> usize {
        if !self.details.is_series() {
            return 0;
        }
        self.details
            .seasons
            .get(self.season_index)
            .map(|s| s.number)
            .unwrap_or(1)
    }

    pub fn current_episode_number(&self) -> usize {
        if !self.details.is_series() {
            return 0;
        }
        self.details
            .seasons
            .get(self.season_index)
            .and_then(|s| s.episodes.get(self.episode_index))
            .map(|e| e.number)
            .unwrap_or(1)
    }

    pub fn active_subject_id(&self) -> &str {
        self.details
            .dubs
            .get(self.language_index)
            .map(|d| d.subject_id.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.details.id.value)
    }

    pub fn filtered_stream_indices(&self) -> Vec<usize> {
        self.streams
            .iter()
            .enumerate()
            .filter(|(_, rel)| self.stream_matches_filter(rel, None))
            .map(|(i, _)| i)
            .collect()
    }

    pub fn stream_matches_filter(&self, rel: &Release, ignore: Option<FilterKind>) -> bool {
        if !self.filter.quick.matches(rel) {
            return false;
        }
        if ignore != Some(FilterKind::Source) {
            if let Some(src) = &self.filter.source {
                if !source_keys(rel).iter().any(|k| k.eq_ignore_ascii_case(src)) {
                    return false;
                }
            }
        }
        if ignore != Some(FilterKind::Quality) {
            if let Some(q) = &self.filter.quality {
                if quality_bucket(rel) != *q {
                    return false;
                }
            }
        }
        if ignore != Some(FilterKind::Language) {
            if let Some(lang) = &self.filter.language {
                let rel_lang = rel.language.as_deref().unwrap_or("");
                if !rel_lang.to_lowercase().contains(&lang.to_lowercase()) {
                    return false;
                }
            }
        }
        true
    }

    pub fn filter_options(&self, kind: FilterKind) -> Vec<(Option<String>, String, usize)> {
        let base: Vec<&Release> = self
            .streams
            .iter()
            .filter(|r| self.stream_matches_filter(r, Some(kind)))
            .collect();
        let mut out = vec![(None, "All".to_string(), base.len())];
        let mut counts: std::collections::BTreeMap<String, usize> =
            std::collections::BTreeMap::new();
        for rel in base {
            match kind {
                FilterKind::Source => {
                    for key in source_keys(rel) {
                        *counts.entry(key.to_string()).or_insert(0) += 1;
                    }
                }
                FilterKind::Quality => {
                    *counts.entry(quality_bucket(rel)).or_insert(0) += 1;
                }
                FilterKind::Language => {
                    if let Some(l) = rel.language.as_deref() {
                        for part in l.split([',', '/', '|']) {
                            let clean = part.trim();
                            if !clean.is_empty() {
                                *counts.entry(clean.to_string()).or_insert(0) += 1;
                            }
                        }
                    }
                }
            }
        }
        // Keep the active choice listed while streams are still arriving, or
        // when another filter leaves it with no matches, so it can be seen.
        let current = match kind {
            FilterKind::Source => &self.filter.source,
            FilterKind::Quality => &self.filter.quality,
            FilterKind::Language => &self.filter.language,
        };
        if let Some(cur) = current {
            if !counts.keys().any(|k| k.eq_ignore_ascii_case(cur)) {
                counts.insert(cur.clone(), 0);
            }
        }
        for (val, count) in counts {
            out.push((Some(val.clone()), val, count));
        }
        out
    }

    pub fn selected_release(&self) -> Option<&Release> {
        let visible = self.filtered_stream_indices();
        let idx = visible.get(self.stream_index).copied()?;
        self.streams.get(idx)
    }

    pub fn clamp_indices(&mut self) {
        if !self.details.seasons.is_empty() {
            self.season_index = self.season_index.min(self.details.seasons.len() - 1);
            let ep_len = self.details.seasons[self.season_index].episodes.len();
            if ep_len > 0 {
                self.episode_index = self.episode_index.min(ep_len - 1);
            } else {
                self.episode_index = 0;
            }
        }
        if !self.details.dubs.is_empty() {
            self.language_index = self.language_index.min(self.details.dubs.len());
        }
        let vis_len = self.filtered_stream_indices().len();
        if vis_len > 0 {
            self.stream_index = self.stream_index.min(vis_len - 1);
        } else {
            self.stream_index = 0;
        }
    }
}

/// The source names a release can be filtered by. Addon mirror labels look like
/// "Addon · host" or "Addon · Torrent · 12 seeds", so only the addon name counts.
/// A release merged from several addons belongs to each of them.
fn source_keys(rel: &Release) -> Vec<&str> {
    let is_addon = matches!(rel.provider, ProviderKind::Addons);
    let mut keys: Vec<&str> = if is_addon && !rel.mirrors.is_empty() {
        rel.mirrors
            .iter()
            .map(|m| m.label.split(" · ").next().unwrap_or_default().trim())
            .collect()
    } else {
        vec![rel.source_label().trim()]
    };
    keys.retain(|k| !k.is_empty());
    keys.sort_unstable();
    keys.dedup();
    keys
}

pub fn quality_bucket(rel: &Release) -> String {
    let r = rel.resolution_i64();
    if r >= 2160 {
        "4K UHD".to_string()
    } else if r > 0 {
        format!("{r}p")
    } else {
        "Auto".to_string()
    }
}
