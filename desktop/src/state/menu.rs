//! Quick Menu & Search state (desktop-native physical keyboard input, NO on-screen keyboard).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuItem {
    Search,
    Browse,
    Favorite,
    Download,
    History,
    LiveTv,
    Addons,
    Settings,
}

impl MenuItem {
    pub const ALL: [Self; 8] = [
        Self::Search,
        Self::Browse,
        Self::Favorite,
        Self::Download,
        Self::History,
        Self::LiveTv,
        Self::Addons,
        Self::Settings,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Search => "Search",
            Self::Browse => "Browse",
            Self::Favorite => "Favorite / Unfavorite",
            Self::Download => "Download",
            Self::History => "Watch History",
            Self::LiveTv => "Live TV",
            Self::Addons => "Addons & Sources",
            Self::Settings => "Settings",
        }
    }
}

#[derive(Debug, Clone)]
pub struct QuickMenuState {
    pub open: bool,
    pub selected_side: usize,
    pub query: String,
    pub suggestions: Vec<String>,
    pub request_focus_input: bool,
}

impl Default for QuickMenuState {
    fn default() -> Self {
        Self {
            open: false,
            selected_side: 0,
            query: String::new(),
            suggestions: Vec::new(),
            request_focus_input: false,
        }
    }
}

impl QuickMenuState {
    pub fn open_for_search(&mut self, initial_query: &str) {
        self.open = true;
        self.selected_side = 0;
        self.query = initial_query.to_string();
        self.suggestions.clear();
        self.request_focus_input = true;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.request_focus_input = false;
    }
}
