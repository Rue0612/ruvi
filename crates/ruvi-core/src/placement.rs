//! Where new windows open (`[windows]` in `config.toml`).
//!
//! By default Ruvi keeps one window on screen: every new window opens in a new
//! tabpage instead of splitting the current one. Each [`WindowKind`] can be
//! sent elsewhere with a [`WindowOpen`] mode. The terminal frontend only
//! accepts `"split"` for `diff` (decision 0051).

use serde::{Deserialize, Serialize};

/// How a new window is placed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WindowOpen {
    /// In a new tabpage after the current one, so one window stays visible.
    #[default]
    Tab,
    /// As a split of the current window, like Vim.
    Split,
    /// As a fixed panel under the windows, sized to what it holds. Only lists
    /// open this way.
    Panel,
}

/// The kinds of windows the editor opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WindowKind {
    /// `:help` pages.
    Help,
    /// Quickfix and location lists (`:copen`, `:lopen`, LSP lists, diagnostics).
    List,
    /// Explicit splits: `:split`, `:vsplit`, `<C-w>s`, `<C-w>v`.
    Split,
    /// `:diffsplit`, which needs both windows side by side.
    Diff,
}

/// Placement of each [`WindowKind`]. A kind left unset uses `open`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowPlacement {
    /// Placement of every kind that has no override (`"tab"`).
    pub open: WindowOpen,
    /// Override for `:help` pages.
    pub help: Option<WindowOpen>,
    /// Override for quickfix, location and LSP lists.
    pub lists: Option<WindowOpen>,
    /// Override for `:split`, `:vsplit`, `<C-w>s`, `<C-w>v`.
    pub split: Option<WindowOpen>,
    /// Override for `:diffsplit` (`"split"`: a diff needs both sides visible).
    pub diff: Option<WindowOpen>,
}

/// Default for `diff`: a diff is only useful with both windows side by side.
pub const DEFAULT_DIFF_OPEN: WindowOpen = WindowOpen::Split;

/// Default for `lists`: a list is a panel under the code it leads to.
pub const DEFAULT_LISTS_OPEN: WindowOpen = WindowOpen::Panel;

impl Default for WindowPlacement {
    fn default() -> Self {
        Self {
            open: WindowOpen::Tab,
            help: None,
            lists: Some(DEFAULT_LISTS_OPEN),
            split: None,
            diff: Some(DEFAULT_DIFF_OPEN),
        }
    }
}

impl WindowPlacement {
    /// Every kind placed as `mode`, with no overrides.
    #[must_use]
    pub const fn uniform(mode: WindowOpen) -> Self {
        Self {
            open: mode,
            help: None,
            lists: None,
            split: None,
            diff: None,
        }
    }

    /// Where a window of `kind` opens.
    #[must_use]
    pub fn mode_for(&self, kind: WindowKind) -> WindowOpen {
        let override_mode = match kind {
            WindowKind::Help => self.help,
            WindowKind::List => self.lists,
            WindowKind::Split => self.split,
            WindowKind::Diff => self.diff,
        };
        override_mode.unwrap_or(self.open)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The default keeps one window visible: everything but diff opens a tab.
    #[test]
    fn default_opens_tabs_except_diff() {
        let p = WindowPlacement::default();
        assert_eq!(p.mode_for(WindowKind::Help), WindowOpen::Tab);
        assert_eq!(p.mode_for(WindowKind::List), WindowOpen::Panel);
        assert_eq!(p.mode_for(WindowKind::Split), WindowOpen::Tab);
        assert_eq!(p.mode_for(WindowKind::Diff), WindowOpen::Split);
    }

    /// A per-kind override wins over `open`; unset kinds follow `open`.
    #[test]
    fn override_wins_over_open() {
        let p = WindowPlacement {
            open: WindowOpen::Split,
            help: Some(WindowOpen::Tab),
            ..WindowPlacement::uniform(WindowOpen::Split)
        };
        assert_eq!(p.mode_for(WindowKind::Help), WindowOpen::Tab);
        assert_eq!(p.mode_for(WindowKind::List), WindowOpen::Split);
    }
}
