//! Live TV screen state: country selector, search bar, category chips (including Kids),
//! favorites, and 5-column channel grid navigation.

use crate::livetv::models::{CountryItem, LiveChannel};

#[derive(Debug, Clone)]
pub struct LiveTvState {
    pub country_code: String,
    pub country_name: String,
    pub country_flag: String,
    pub countries: Vec<CountryItem>,
    pub show_country_modal: bool,
    pub country_filter: String,
    pub channels: Vec<LiveChannel>,
    pub favorite_keys: std::collections::HashSet<String>,
    pub selected_category: String,
    pub search_query: String,
    pub focused_index: usize,
    pub loading: bool,
    pub status: Option<String>,
    pub error: Option<String>,
    pub scroll_to_focus: bool,
}

impl Default for LiveTvState {
    fn default() -> Self {
        Self {
            country_code: "IN_GEO".to_string(),
            country_name: "India Geo-Locked".to_string(),
            country_flag: "IN".to_string(),
            countries: Vec::new(),
            show_country_modal: false,
            country_filter: String::new(),
            channels: Vec::new(),
            favorite_keys: std::collections::HashSet::new(),
            selected_category: "All".to_string(),
            search_query: String::new(),
            focused_index: 0,
            loading: false,
            status: None,
            error: None,
            scroll_to_focus: false,
        }
    }
}

impl LiveTvState {
    pub fn categories(&self) -> Vec<String> {
        let mut out = vec!["All".to_string()];
        if !self.favorite_keys.is_empty() {
            out.push("Favorites".to_string());
        }
        let mut set = std::collections::BTreeSet::new();
        let mut has_kids = false;
        for ch in &self.channels {
            if ch.is_kids {
                has_kids = true;
            }
            let cat = ch.category.trim();
            if !cat.is_empty() && !cat.eq_ignore_ascii_case("general") {
                set.insert(cat.to_string());
            }
        }
        if has_kids {
            set.insert("Kids".to_string());
        }
        out.extend(set);
        out
    }

    pub fn filtered_indices(&self) -> Vec<usize> {
        let q = self.search_query.trim().to_lowercase();
        let cat = self.selected_category.as_str();
        self.channels
            .iter()
            .enumerate()
            .filter(|(_, ch)| {
                let cat_ok = match cat {
                    "All" => true,
                    "Favorites" => self.favorite_keys.contains(&ch.identity_key()),
                    "Kids" => ch.is_kids || ch.category.eq_ignore_ascii_case("Kids"),
                    other => ch.category.eq_ignore_ascii_case(other),
                };
                if !cat_ok {
                    return false;
                }
                if q.is_empty() {
                    return true;
                }
                ch.name.to_lowercase().contains(&q) || ch.category.to_lowercase().contains(&q)
            })
            .map(|(i, _)| i)
            .collect()
    }

    pub fn clamp_focus(&mut self) {
        let len = self.filtered_indices().len();
        if len == 0 {
            self.focused_index = 0;
        } else {
            self.focused_index = self.focused_index.min(len - 1);
        }
    }

    pub fn move_grid(&mut self, delta: isize) {
        let len = self.filtered_indices().len();
        if len == 0 {
            self.focused_index = 0;
            return;
        }
        let next = (self.focused_index as isize + delta).clamp(0, (len - 1) as isize);
        self.focused_index = next as usize;
        self.scroll_to_focus = true;
    }
}
