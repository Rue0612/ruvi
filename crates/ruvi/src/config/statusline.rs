//! The statusline's layout names (`[statusline]`).

use serde::{Deserialize, Serialize};

/// Statusline layout name (`style` in `[statusline]`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StatuslineStyleName {
    /// Like `mini.statusline`: mode, git, file name, file info, search count, `LINE:COL`.
    #[default]
    Modern,
    /// One bar with the mode, file name and `row:col`.
    Classic,
}

impl From<StatuslineStyleName> for ruvi_core::statusline::StatuslineStyle {
    fn from(name: StatuslineStyleName) -> Self {
        match name {
            StatuslineStyleName::Modern => Self::Modern,
            StatuslineStyleName::Classic => Self::Classic,
        }
    }
}
