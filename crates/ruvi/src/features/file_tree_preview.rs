//! The text of the selected file beside the tree (`file_tree_layout =
//! "preview"`). Whoever hosts the tree gives the pane that reads and draws it,
//! the same one the searches use.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ruvi_core::editor::EditorState;
use ruvi_core::layout::Rect;
use ruvi_tui::ui::{CellGrid, MouseEvent, UiTheme};

use super::FileTree;

/// What shows a file's text in a part of the screen.
pub trait Pane {
    /// Takes the selected file of the folder `root` and any text that
    /// arrived. Returns whether the screen changed.
    fn show(
        &mut self,
        root: &Path,
        file: Option<PathBuf>,
        editor: &EditorState,
        now: Instant,
    ) -> bool;
    /// The time until [`Self::show`] has more to say about a file being read.
    fn wait(&self, now: Instant) -> Option<Duration>;
    fn draw(&self, grid: &mut CellGrid, area: Rect, theme: &UiTheme);
    /// The text is not drawn, so the wheel is never for it.
    fn not_drawn(&self);
    /// Scrolls the text when `mouse` is over it; `false` otherwise.
    fn wheel(&self, mouse: MouseEvent, lines: isize) -> bool;
    fn clear(&mut self);
}

/// What the tree keeps about the preview.
#[derive(Default)]
pub(super) struct Preview {
    /// Whether `file_tree_layout` asks for it.
    pub(super) wanted: bool,
    pub(super) pane: Option<Box<dyn Pane>>,
}

impl Preview {
    /// Whether the box has the text beside its list.
    pub(super) const fn is_shown(&self) -> bool {
        self.wanted && self.pane.is_some()
    }

    /// Forgets the text.
    pub(super) fn clear(&mut self) {
        if let Some(pane) = self.pane.as_mut() {
            pane.clear();
        }
    }

    /// Draws the text in `area`, when the box has room for it.
    pub(super) fn draw(&self, grid: &mut CellGrid, area: Option<Rect>, theme: &UiTheme) {
        match (self.pane.as_ref(), area) {
            (Some(pane), Some(area)) => pane.draw(grid, area, theme),
            (Some(pane), None) => pane.not_drawn(),
            (None, _) => {}
        }
    }

    /// Scrolls the text when `mouse` is over it; `false` otherwise.
    pub(super) fn wheel(&self, mouse: MouseEvent, lines: isize) -> bool {
        let pane = self.pane.as_ref().filter(|_| self.wanted);
        pane.is_some_and(|pane| pane.wheel(mouse, lines))
    }
}

impl FileTree {
    /// Gives the tree what shows a file's text.
    pub fn set_pane(&mut self, pane: Box<dyn Pane>) {
        self.preview.pane = Some(pane);
    }

    /// Whether `file_tree_layout` asks for the text beside the list.
    pub fn set_preview(&mut self, wanted: bool) {
        self.preview.wanted = wanted;
        if !wanted {
            self.preview.clear();
        }
    }

    /// Takes what the background work found and follows the selection with
    /// the preview. Returns whether the screen changed.
    pub fn tick(&mut self, editor: &EditorState, now: Instant) -> bool {
        let changed = self.poll();
        // No file is read unless it is to be shown.
        if !self.is_open() || !self.preview.wanted {
            return changed;
        }
        let file = self.entries.get(self.selected);
        let file = file.filter(|entry| !entry.is_dir);
        let file = file.map(|entry| entry.path.clone());
        let pane = self.preview.pane.as_mut();
        changed | pane.is_some_and(|pane| pane.show(&self.root, file, editor, now))
    }

    /// The time until the next [`Self::tick`] that a file being read needs.
    pub fn preview_wait(&self, now: Instant) -> Option<Duration> {
        self.preview.pane.as_ref().and_then(|pane| pane.wait(now))
    }
}
