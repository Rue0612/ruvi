//! The editor windows of a plugin review (decision 0031): a tab with the
//! text before the change on the left, read-only, and the proposed text on
//! the right, in diff mode. The proposed text sits in a draft buffer: the
//! user edits it like any buffer, nothing writes it to a file, and the
//! user's own file changes only when the review finishes with accepted
//! hunks.

use std::collections::BTreeSet;

use compact_str::CompactString;
use ruvi_core::editor::{BufferId, EditorState, TabId, WindowId};
use ruvi_core::layout::SplitAxis;
use ruvi_core::review::{DiffSide, ReviewSession, ReviewSnapshot};
use ruvi_core::statusline::guess_filetype;
use ruvi_core::tx::BufferVersion;

use super::review::PluginReviews;

/// Rows the review bar takes under the windows of a review tab.
pub(crate) const REVIEW_BAR_ROWS: u16 = 1;

/// The two buffers of one file of a review.
#[derive(Clone, Debug)]
struct FileBuffers {
    base: BufferId,
    draft: BufferId,
    /// Version of `draft` last copied into the review.
    synced: BufferVersion,
}

/// The windows and buffers of one open review.
#[derive(Clone, Debug)]
pub(crate) struct ReviewView {
    tab: TabId,
    /// The tab that was active when the review opened, to return to.
    came_from: TabId,
    base_win: WindowId,
    draft_win: WindowId,
    files: Vec<FileBuffers>,
    shown: usize,
    /// Hunks the cursor has been on, as `(file, first base line, base line
    /// count)`: the base text never changes, so edits to the proposal that
    /// renumber the hunks cannot mark an unseen hunk as seen.
    opened: BTreeSet<(usize, usize, usize)>,
}

/// What [`ReviewView::sync`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ViewSync {
    /// The view is on screen as it should be; `true` when the review changed.
    Open(bool),
    /// The user closed a window or deleted a buffer of the view.
    Broken,
}

impl ReviewView {
    /// Opens `session` in a new tab and shows its active file.
    pub(crate) fn open(editor: &mut EditorState, session: &ReviewSession) -> Self {
        let came_from = editor.active_tab_id();
        let tab = editor.new_tab();
        let _ = editor.set_tab_label(tab, Some(session.title.clone()));
        let placeholder = editor.active_buffer_id();
        let files: Vec<FileBuffers> = session
            .files
            .iter()
            .map(|file| {
                let filetype = guess_filetype(&file.path).map(CompactString::from);
                let base = editor.open_text(&file.before_text(), None);
                let _ = editor.set_scratch(base);
                let draft = editor.open_text(&file.after_text(), None);
                let _ = editor.set_draft(draft);
                for id in [base, draft] {
                    if let Some(buf) = editor.buffer_mut(id) {
                        buf.set_filetype(filetype.clone());
                    }
                }
                let synced = editor
                    .buffer(draft)
                    .map(ruvi_core::buffer::Buffer::version)
                    .unwrap_or_default();
                FileBuffers {
                    base,
                    draft,
                    synced,
                }
            })
            .collect();
        let base_win = editor.active_window().id;
        let draft_win = editor.split_active(SplitAxis::Vertical, true);
        let _ = editor.delete_buffer(placeholder, true);
        let _ = editor.set_tab_dock_rows(tab, REVIEW_BAR_ROWS);
        let mut view = Self {
            tab,
            came_from,
            base_win,
            draft_win,
            files,
            shown: usize::MAX,
            opened: BTreeSet::new(),
        };
        view.show(
            editor,
            session.active_file,
            Some(session.active_hunk),
            session,
        );
        view
    }

    /// The tab the review is in.
    pub(crate) const fn tab(&self) -> TabId {
        self.tab
    }

    /// Shows file `file` in the two windows, with the cursor on hunk
    /// `hunk` of the proposal when given, and focuses the review tab.
    pub(crate) fn show(
        &mut self,
        editor: &mut EditorState,
        file: usize,
        hunk: Option<usize>,
        session: &ReviewSession,
    ) {
        let Some(buffers) = self.files.get(file).cloned() else {
            return;
        };
        let _ = editor.switch_tab(self.tab);
        if self.shown != file {
            for (win, buffer) in [
                (self.base_win, buffers.base),
                (self.draft_win, buffers.draft),
            ] {
                if editor.focus_window(win) {
                    let _ = editor.switch_buffer(buffer);
                }
            }
            editor.enable_diff_pair(self.base_win, self.draft_win);
            self.shown = file;
        }
        let _ = editor.focus_window(self.draft_win);
        let row = hunk.and_then(|h| session.files.get(file)?.hunk_row(DiffSide::Proposed, h));
        if let Some(row) = row
            && let Some(buf) = editor.buffer(buffers.draft)
        {
            let rope = buf.rope();
            let line = row.min(rope.len_lines().saturating_sub(1));
            editor.set_cursor(ruvi_core::coords::CharIdx(rope.line_to_char(line)));
        }
    }

    /// Copies the user's edits of the proposals into `session`, and makes
    /// the hunk under the cursor the active one when the review tab is on
    /// screen.
    pub(crate) fn sync(&mut self, editor: &EditorState, session: &mut ReviewSession) -> ViewSync {
        let mut changed = false;
        for (index, buffers) in self.files.iter_mut().enumerate() {
            let (Some(_), Some(draft)) =
                (editor.buffer(buffers.base), editor.buffer(buffers.draft))
            else {
                return ViewSync::Broken;
            };
            if draft.version() != buffers.synced {
                if let Some(file) = session.files.get_mut(index) {
                    file.set_after_text(&draft.rope().to_string());
                }
                buffers.synced = draft.version();
                changed = true;
            }
        }
        let windows = editor.tabs().get(&self.tab);
        let has = |w: WindowId| windows.is_some_and(|ws| ws.contains(&w));
        if !has(self.base_win) || !has(self.draft_win) {
            return ViewSync::Broken;
        }
        if let Some((file, hunk)) = self.hunk_under_cursor(editor, session)
            && (file, hunk) != (session.active_file, session.active_hunk)
        {
            changed |= session.select(file, hunk);
        }
        if let Some((file, hunk)) = self.hunk_under_cursor(editor, session)
            && let Some(h) = session.files.get(file).and_then(|f| f.hunks.get(hunk))
        {
            self.opened
                .insert((file, h.diff.old_start, h.diff.old_count));
        }
        ViewSync::Open(changed)
    }

    /// The hunk `(file, hunk)` under the cursor, when the cursor is in one
    /// of the review's windows on a changed line.
    pub(crate) fn hunk_under_cursor(
        &self,
        editor: &EditorState,
        session: &ReviewSession,
    ) -> Option<(usize, usize)> {
        if editor.active_tab_id() != self.tab {
            return None;
        }
        let window = editor.active_window();
        let buffers = self.files.get(self.shown)?;
        let side = if window.id == self.base_win && window.buffer_id == buffers.base {
            DiffSide::Base
        } else if window.id == self.draft_win && window.buffer_id == buffers.draft {
            DiffSide::Proposed
        } else {
            return None;
        };
        let row = editor.cursor_row_byte_col().0.0;
        let hunk = session.files.get(self.shown)?.hunk_at_row(side, row)?;
        Some((self.shown, hunk))
    }

    /// The file on screen.
    pub(crate) const fn shown(&self) -> usize {
        self.shown
    }

    /// Hunks of file `file` the cursor has not been on.
    pub(crate) fn unopened_hunks(&self, file: usize, session: &ReviewSession) -> usize {
        session.files.get(file).map_or(0, |f| {
            f.hunks
                .iter()
                .filter(|h| {
                    !self
                        .opened
                        .contains(&(file, h.diff.old_start, h.diff.old_count))
                })
                .count()
        })
    }

    /// Closes the review tab and deletes its buffers, then goes back to the
    /// tab the review came from.
    pub(crate) fn close(self, editor: &mut EditorState) {
        let _ = editor.set_tab_dock_rows(self.tab, 0);
        if editor.switch_tab(self.tab) && editor.close_tab().is_err() {
            editor.diffoff_tab();
        }
        for buffers in &self.files {
            for id in [buffers.base, buffers.draft] {
                let _ = editor.delete_buffer(id, true);
            }
        }
        let _ = editor.switch_tab(self.came_from);
    }
}

impl PluginReviews {
    /// Opens the tab of review `id`.
    pub(super) fn open_view(&mut self, editor: &mut EditorState, id: u64) {
        let Some(session) = self.store.get_mut(id) else {
            return;
        };
        let view = ReviewView::open(editor, session);
        self.views.insert(id, view);
    }

    /// Shows file `file` of review `id` (on hunk `hunk` when given) in its tab.
    pub(super) fn show(
        &mut self,
        editor: &mut EditorState,
        id: u64,
        file: usize,
        hunk: Option<usize>,
    ) {
        if let (Some(view), Some(session)) = (self.views.get_mut(&id), self.store.get_mut(id)) {
            view.show(editor, file, hunk, session);
        }
    }

    /// Closes the tab of review `id`, if it has one.
    pub(super) fn close_view(&mut self, editor: &mut EditorState, id: u64) {
        if let Some(view) = self.views.remove(&id) {
            view.close(editor);
        }
    }

    /// Copies the user's edits and cursor into every open review. Returns
    /// whether a review changed and the reviews whose tab the user broke
    /// (closed a window of it or deleted one of its buffers).
    pub(crate) fn sync(&mut self, editor: &EditorState) -> (bool, Vec<u64>) {
        let (mut changed, mut broken) = (false, Vec::new());
        for (id, view) in &mut self.views {
            let Some(session) = self.store.get_mut(*id) else {
                continue;
            };
            match view.sync(editor, session) {
                ViewSync::Open(c) => changed |= c,
                ViewSync::Broken => broken.push(*id),
            }
        }
        if let Some(id) = self.in_tab(editor.active_tab_id()) {
            self.store.set_active(id);
        }
        (changed, broken)
    }

    /// The review shown in tab `tab`.
    pub(crate) fn in_tab(&self, tab: TabId) -> Option<u64> {
        self.views
            .iter()
            .find(|(_, view)| view.tab() == tab)
            .map(|(id, _)| *id)
    }

    /// The review in the active tab, with its view.
    pub(crate) fn here(&self, editor: &EditorState) -> Option<(&ReviewSession, &ReviewView)> {
        let id = self.in_tab(editor.active_tab_id())?;
        let session = self.store.sessions().iter().find(|s| s.id == id)?;
        Some((session, self.views.get(&id)?))
    }

    /// The bar of the review in tab `tab`.
    pub(crate) fn snapshot_in_tab(&self, tab: TabId) -> Option<ReviewSnapshot> {
        let id = self.in_tab(tab)?;
        self.store
            .sessions()
            .iter()
            .find(|s| s.id == id)
            .map(ReviewSession::snapshot)
    }
}

#[cfg(test)]
#[path = "review_view_tests.rs"]
mod tests;
