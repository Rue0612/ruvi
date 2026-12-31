//! The options of a search, as the modal engine wants them.

use ruvi_modal::{IncCommandMode, SearchOptions};

use super::RuviConfig;

impl RuviConfig {
    /// Converts search-related config fields into [`SearchOptions`].
    #[must_use]
    pub const fn to_search_options(&self) -> SearchOptions {
        SearchOptions {
            ignorecase: self.ignorecase,
            smartcase: self.smartcase,
            wrapscan: self.wrapscan,
            hlsearch: self.hlsearch,
        }
    }

    /// Converts `inccommand` string into [`IncCommandMode`].
    #[must_use]
    pub fn inccommand_mode(&self) -> IncCommandMode {
        if self.inccommand.eq_ignore_ascii_case("nosplit") || self.inccommand.is_empty() {
            IncCommandMode::NoSplit
        } else {
            IncCommandMode::Split
        }
    }
}
