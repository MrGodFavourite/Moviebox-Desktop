//! Home screen state, poster rows, and keyboard/mouse cursor logic.

use std::collections::HashMap;

use moviebox_tui::providers::models::{MediaType, ProviderKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RowKind {
    ContinueWatching,
    Results,
    Favorites,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HomeCard {
    pub id: String,
    pub provider: ProviderKind,
    pub title: String,
    pub year: String,
    pub duration: Option<String>,
    pub rating: Option<String>,
    pub media_type: MediaType,
    pub poster_url: Option<String>,
    pub season: usize,
    pub episode: usize,
    /// Progress percentage 0.0..=100.0 for Continue Watching cards.
    pub progress: Option<f32>,
}

impl Eq for HomeCard {}

impl HomeCard {
    pub fn media_label(&self) -> String {
        if self.media_type == MediaType::Series {
            if self.season > 0 {
                format!("S{} E{}", self.season, self.episode.max(1))
            } else {
                "Series".to_string()
            }
        } else {
            "Movie".to_string()
        }
    }
}

#[derive(Debug, Clone)]
pub struct HomeRow {
    pub kind: RowKind,
    pub title: String,
    pub cards: Vec<HomeCard>,
}

/// Top bar focus targets: 0 = search pill, 1 = provider tab, 2 = Live TV, 3 = Favorites, 4 = Settings.
pub const TOP_SEARCH: usize = 0;
pub const TOP_PROVIDER: usize = 1;
pub const TOP_LIVE_TV: usize = 2;
pub const TOP_FAVORITES: usize = 3;
pub const TOP_SETTINGS: usize = 4;
pub const TOP_COUNT: usize = 5;

#[derive(Debug, Clone)]
pub struct HomeState {
    pub query: String,
    pub results_title: String,
    pub continue_watching: Vec<HomeCard>,
    pub results: Vec<HomeCard>,
    pub favorites: Vec<HomeCard>,
    pub loading: bool,
    pub error: Option<String>,
    /// `None` means focus is on the top bar (`top_focus`); `Some(idx)` is a row index.
    pub focused_row: Option<usize>,
    /// Tracks which semantic row is focused so inserting/removing rows preserves focus.
    pub focused_row_kind: Option<RowKind>,
    pub top_focus: usize,
    pub row_cols: HashMap<RowKind, usize>,
    pub row_scroll_offsets: HashMap<RowKind, f32>,
}

impl Default for HomeState {
    fn default() -> Self {
        Self {
            query: String::new(),
            results_title: "Trending Now".to_string(),
            continue_watching: Vec::new(),
            results: Vec::new(),
            favorites: Vec::new(),
            loading: true,
            error: None,
            focused_row: Some(0),
            focused_row_kind: None,
            top_focus: TOP_SEARCH,
            row_cols: HashMap::new(),
            row_scroll_offsets: HashMap::new(),
        }
    }
}

impl HomeState {
    pub fn visible_rows(&self) -> Vec<HomeRow> {
        let mut rows = Vec::with_capacity(3);
        let plain = self.query.trim().is_empty();
        if plain && !self.continue_watching.is_empty() {
            rows.push(HomeRow {
                kind: RowKind::ContinueWatching,
                title: "Continue Watching".to_string(),
                cards: self.continue_watching.clone(),
            });
        }
        if !self.results.is_empty() {
            rows.push(HomeRow {
                kind: RowKind::Results,
                title: self.results_title.clone(),
                cards: self.results.clone(),
            });
        }
        if plain && !self.favorites.is_empty() {
            rows.push(HomeRow {
                kind: RowKind::Favorites,
                title: "Favorites".to_string(),
                cards: self.favorites.clone(),
            });
        }
        rows
    }

    pub fn col_for(&self, kind: RowKind, len: usize) -> usize {
        if len == 0 {
            return 0;
        }
        self.row_cols.get(&kind).copied().unwrap_or(0).min(len - 1)
    }

    pub fn clamp_focus(&mut self) {
        let rows = self.visible_rows();
        if rows.is_empty() {
            self.focused_row = None;
            return;
        }
        if let Some(r) = self.focused_row {
            if let Some(kind) = self.focused_row_kind {
                if let Some(pos) = rows.iter().position(|row| row.kind == kind) {
                    self.focused_row = Some(pos);
                } else {
                    let clamped = r.min(rows.len() - 1);
                    self.focused_row = Some(clamped);
                    self.focused_row_kind = rows.get(clamped).map(|row| row.kind);
                }
            } else {
                let clamped = r.min(rows.len() - 1);
                self.focused_row = Some(clamped);
                self.focused_row_kind = rows.get(clamped).map(|row| row.kind);
            }
        }
        for row in &rows {
            if !row.cards.is_empty() {
                let col = self.col_for(row.kind, row.cards.len());
                self.row_cols.insert(row.kind, col);
            }
        }
    }

    /// Keeps focus valid after row data changes, without jumping to the top bar while empty.
    pub fn settle(&mut self) {
        if !self.visible_rows().is_empty() {
            self.clamp_focus();
        }
    }

    pub fn show_search(&mut self, query: String, cards: Vec<HomeCard>) {
        self.results_title = format!("Search: \"{query}\" ({})", cards.len());
        self.query = query;
        self.results = cards;
        self.loading = false;
        self.error = None;
        self.focused_row = Some(0);
        self.focused_row_kind = Some(RowKind::Results);
        self.row_cols.clear();
        self.row_scroll_offsets.clear();
    }

    pub fn clear_results(&mut self) {
        self.query.clear();
        self.results.clear();
        self.results_title = "Trending Now".to_string();
        self.error = None;
        self.row_cols.remove(&RowKind::Results);
    }

    /// Moves focus to the Favorites row; returns false when there is none.
    pub fn focus_favorites(&mut self) -> bool {
        let Some(pos) = self
            .visible_rows()
            .iter()
            .position(|r| r.kind == RowKind::Favorites)
        else {
            return false;
        };
        self.focused_row = Some(pos);
        self.focused_row_kind = Some(RowKind::Favorites);
        self.row_cols.insert(RowKind::Favorites, 0);
        true
    }

    pub fn focused_card(&self) -> Option<HomeCard> {
        let rows = self.visible_rows();
        let row_idx = self.focused_row.unwrap_or(0);
        let row = rows.get(row_idx)?;
        let col = self.col_for(row.kind, row.cards.len());
        row.cards.get(col).cloned()
    }

    pub fn move_up(&mut self) {
        let rows = self.visible_rows();
        match self.focused_row {
            None => {}
            Some(0) => {
                self.focused_row = None;
                self.focused_row_kind = None;
            }
            Some(r) => {
                let next = r - 1;
                self.focused_row = Some(next);
                self.focused_row_kind = rows.get(next).map(|row| row.kind);
            }
        }
    }

    pub fn move_down(&mut self) {
        let rows = self.visible_rows();
        if rows.is_empty() {
            return;
        }
        match self.focused_row {
            None => {
                self.focused_row = Some(0);
                self.focused_row_kind = rows.first().map(|row| row.kind);
            }
            Some(r) if r + 1 < rows.len() => {
                let next = r + 1;
                self.focused_row = Some(next);
                self.focused_row_kind = rows.get(next).map(|row| row.kind);
            }
            _ => {}
        }
    }

    pub fn move_left(&mut self) {
        match self.focused_row {
            None => {
                self.top_focus = self.top_focus.saturating_sub(1);
            }
            Some(r) => {
                let rows = self.visible_rows();
                if let Some(row) = rows.get(r) {
                    let cur = self.col_for(row.kind, row.cards.len());
                    self.row_cols.insert(row.kind, cur.saturating_sub(1));
                }
            }
        }
    }

    pub fn move_right(&mut self) {
        match self.focused_row {
            None => {
                if self.top_focus + 1 < TOP_COUNT {
                    self.top_focus += 1;
                }
            }
            Some(r) => {
                let rows = self.visible_rows();
                if let Some(row) = rows.get(r) {
                    if !row.cards.is_empty() {
                        let cur = self.col_for(row.kind, row.cards.len());
                        let next = (cur + 1).min(row.cards.len() - 1);
                        self.row_cols.insert(row.kind, next);
                    }
                }
            }
        }
    }

    pub fn select_card(&mut self, row_idx: usize, kind: RowKind, col: usize) {
        self.focused_row = Some(row_idx);
        self.focused_row_kind = Some(kind);
        self.row_cols.insert(kind, col);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_card(id: &str) -> HomeCard {
        HomeCard {
            id: id.to_string(),
            provider: ProviderKind::MovieBox,
            title: format!("Title {id}"),
            year: "2026".to_string(),
            duration: Some("2h 10m".to_string()),
            rating: Some("7.5".to_string()),
            media_type: MediaType::Movie,
            poster_url: None,
            season: 0,
            episode: 1,
            progress: None,
        }
    }

    #[test]
    fn row_navigation_clamps_safely() {
        let mut home = HomeState::default();
        home.results = vec![sample_card("1"), sample_card("2"), sample_card("3")];
        home.favorites = vec![sample_card("f1")];
        home.loading = false;

        assert_eq!(home.focused_row, Some(0));
        home.move_right();
        assert_eq!(home.col_for(RowKind::Results, 3), 1);
        home.move_down();
        assert_eq!(home.focused_row, Some(1));
        home.move_down();
        assert_eq!(home.focused_row, Some(1));
        home.move_up();
        assert_eq!(home.focused_row, Some(0));
        home.move_up();
        assert_eq!(home.focused_row, None);
        home.move_right();
        assert_eq!(home.top_focus, TOP_PROVIDER);
    }
}
