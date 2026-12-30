//! The two views of a review tab (decision 0031): side by side, with the
//! base text in a window of its own, and inline, with the deleted lines
//! drawn as virtual lines between the proposal's lines. The recommended
//! view is the one the plugin asked for.

use std::collections::BTreeMap;

use ruvi_core::coords::BufferRow;
use ruvi_core::diff::DiffRowKind;
use ruvi_core::editor::{EditorState, VirtualLine, VirtualLineKind, WindowVirtualLines};
use ruvi_core::layout::SplitAxis;
use ruvi_core::review::{ReviewFile, ReviewLayout, ReviewSession};

use super::super::review_list::list_lines;
use super::ReviewView;

impl ReviewView {
    /// The view on screen. A list of texts has one view. A file that goes has no lines of its own, so its
    /// old text always has its window.
    pub(crate) fn layout(&self, session: &ReviewSession) -> ReviewLayout {
        if session.list.is_some() {
            return ReviewLayout::Inline;
        }
        if self.shows_deletion(session) {
            return ReviewLayout::SideBySide;
        }
        self.chosen.unwrap_or(session.layout)
    }

    /// Whether the view follows the recommended one.
    pub(crate) const fn follows_recommendation(&self) -> bool {
        self.chosen.is_none()
    }

    /// Moves to the next view: side by side, inline, recommended, and
    /// around again.
    pub(crate) fn toggle_layout(&mut self, editor: &mut EditorState, session: &ReviewSession) {
        self.chosen = match self.chosen {
            Some(ReviewLayout::SideBySide) => Some(ReviewLayout::Inline),
            Some(ReviewLayout::Inline) => None,
            None => Some(ReviewLayout::SideBySide),
        };
        self.apply_layout(editor, session);
    }

    fn shows_deletion(&self, session: &ReviewSession) -> bool {
        let shown = session.files.get(self.shown);
        shown.is_some_and(ruvi_core::review::ReviewFile::deletes)
    }

    /// Puts the cursor in the proposal, or in the old text of a file that
    /// goes, when that has a window.
    pub(super) fn focus_text(&self, editor: &mut EditorState, session: &ReviewSession) {
        let base = self.base_win.filter(|_| self.shows_deletion(session));
        let _ = editor.focus_window(base.unwrap_or(self.draft_win));
    }

    /// The next (or previous) hunk of the file on screen from the cursor, in
    /// the inline view: Vim's own jump needs the two windows of a diff.
    pub(crate) fn inline_step(
        &self,
        editor: &EditorState,
        session: &ReviewSession,
        forward: bool,
    ) -> Option<usize> {
        if self.base_win.is_some() || editor.active_window().id != self.draft_win {
            return None;
        }
        let row = editor.cursor_row_byte_col().0.0;
        let hunks = &session.files.get(self.shown)?.hunks;
        if forward {
            hunks.iter().position(|h| h.diff.new_start > row)
        } else {
            hunks.iter().rposition(|h| h.diff.new_start < row)
        }
    }

    /// Opens or closes the base window so the tab shows the view it should,
    /// and leaves the cursor in the text to read.
    pub(super) fn apply_layout(&mut self, editor: &mut EditorState, session: &ReviewSession) {
        let Some(buffers) = self.files.get(self.shown).cloned() else {
            return;
        };
        let _ = editor.switch_tab(self.tab);
        match (self.layout(session), self.base_win) {
            (ReviewLayout::SideBySide, None) => {
                let _ = editor.set_window_virtual_lines(self.draft_win, None);
                if editor.focus_window(self.draft_win) {
                    let base_win = editor.split_active(SplitAxis::Vertical, false);
                    let _ = editor.set_window_virtual_lines(base_win, None);
                    let _ = editor.switch_buffer(buffers.base);
                    editor.enable_diff_pair(base_win, self.draft_win);
                    self.base_win = Some(base_win);
                }
            }
            (ReviewLayout::Inline, Some(base_win)) => {
                if editor.focus_window(base_win) {
                    let _ = editor.close_active_window();
                }
                self.base_win = None;
                if editor.focus_window(self.draft_win) {
                    editor.set_active_diff(false);
                }
                self.drawn = None;
            }
            _ => {}
        }
        self.focus_text(editor, session);
        self.draw_virtual_lines(editor, session);
    }

    /// In the inline view, draws the deleted lines of the file on screen
    /// above the lines that replace them, when the file or the proposal
    /// changed since they were last drawn.
    pub(super) fn draw_virtual_lines(&mut self, editor: &mut EditorState, session: &ReviewSession) {
        if self.base_win.is_some() {
            return;
        }
        let (Some(buffers), Some(file)) =
            (self.files.get(self.shown), session.files.get(self.shown))
        else {
            return;
        };
        let version = editor
            .buffer(buffers.draft)
            .map(ruvi_core::buffer::Buffer::version);
        let Some(version) = version else {
            return;
        };
        // Only a list shows the answers between the lines.
        let answers = match session.list {
            Some(_) => file.hunks.iter().map(|h| h.decision).collect(),
            None => Vec::new(),
        };
        let now = Some((self.shown, version, answers));
        if self.drawn == now {
            return;
        }
        let mut lines = if session.list.is_some() {
            list_lines(file)
        } else {
            inline_lines(file)
        };
        lines.buffer = buffers.draft;
        let _ = editor.set_window_virtual_lines(self.draft_win, Some(lines));
        self.drawn = now;
    }
}

/// The inline view of `file`: each hunk's deleted lines above the row its
/// new lines start at, and its new lines marked as added.
pub(crate) fn inline_lines(file: &ReviewFile) -> WindowVirtualLines {
    let mut before: BTreeMap<BufferRow, Vec<VirtualLine>> = BTreeMap::new();
    let mut row_kinds = BTreeMap::new();
    for hunk in &file.hunks {
        let d = hunk.diff;
        let deleted = file
            .before_lines
            .iter()
            .skip(d.old_start)
            .take(d.old_count)
            .map(|text| VirtualLine {
                text: text.clone(),
                kind: VirtualLineKind::Deleted,
            });
        before
            .entry(BufferRow(d.new_start))
            .or_default()
            .extend(deleted);
        for row in d.new_start..d.new_start + d.new_count {
            row_kinds.insert(BufferRow(row), DiffRowKind::Added);
        }
    }
    before.retain(|_, lines| !lines.is_empty());
    WindowVirtualLines {
        before,
        row_kinds,
        ..WindowVirtualLines::default()
    }
}
