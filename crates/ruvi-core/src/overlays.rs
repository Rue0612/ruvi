//! Snapshots of the two overlays the host fills and the renderer draws on
//! top of everything else: the work progress window in the bottom-right
//! corner (language server `$/progress`, like fidget.nvim) and the
//! standard choice dialog in the middle of the screen.

mod context_menu;
mod dialog;

pub use context_menu::{ContextMenu, MenuGroup, MenuInput, MenuItem, MenuLine, MenuOutcome};
pub use dialog::{
    BLANK_PATTERN, DialogChoice, DialogInput, DialogKind, DialogLook, DialogOutcome, DialogPart,
    DialogSnapshot, DialogWindow,
};

/// The progress window: one group per source (a language server), oldest
/// first. Empty groups are never sent; no window is `None`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProgressSnapshot {
    /// Groups, oldest first.
    pub groups: Vec<ProgressGroup>,
    /// Which spinner frame to draw; the renderer wraps it around.
    pub frame: usize,
}

/// The work one source reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgressGroup {
    /// Who does the work (`rust_analyzer`).
    pub name: String,
    /// Items, oldest first.
    pub items: Vec<ProgressItem>,
}

impl ProgressGroup {
    /// Whether every item finished (the group shows a done icon).
    #[must_use]
    pub fn done(&self) -> bool {
        self.items.iter().all(|item| item.done)
    }
}

/// One piece of work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgressItem {
    /// Short name of the work (`cargo clippy`).
    pub title: String,
    /// Detail and percentage, ready to show (`3/12: ruvi-core (25%)`).
    pub message: String,
    /// Finished; it stays a moment before it leaves the window.
    pub done: bool,
}
