//! The editor windows of a plugin review (decision 0031): a tab with the
//! text before the change on the left, read-only, and the proposed text on
//! the right, in diff mode; or, in the inline view, the proposed text alone
//! with the deleted lines drawn between its lines. The proposed text sits
//! in a draft buffer: the
//! user edits it like any buffer, nothing writes it to a file, and the
//! user's own file changes only when the review finishes with accepted
//! hunks.

use std::collections::BTreeSet;
use std::path::Path;

use ruvi_core::buffer::Buffer;
use ruvi_core::editor::{BufferId, EditorState, TabId, WindowId};
use ruvi_core::file_lines::line_count;
use ruvi_core::flow::FlowLines;
use ruvi_core::layout::SplitAxis;
use ruvi_core::review::{
    BaseLines, DiffSide, HunkDecision, ReviewFile, ReviewLayout, ReviewSession, ReviewSnapshot,
};
use ruvi_core::statusline::guess_filetype;
use ruvi_core::tx::BufferVersion;
use ruvi_protocols::jsonrpc::ResponseError;

use super::review::{PluginReviews, req_failed};
use super::review_list::{LIST_BAR_ROWS, hunk_of_heading};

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
    /// The window of the base text; `None` in the inline view.
    base_win: Option<WindowId>,
    draft_win: WindowId,
    files: Vec<FileBuffers>,
    shown: usize,
    /// The view the user picked; `None` follows the recommended one.
    chosen: Option<ReviewLayout>,
    /// File and draft version the inline view's virtual lines were drawn
    /// for, with the answers they show.
    drawn: Option<(usize, BufferVersion, Vec<HunkDecision>)>,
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

/// Opens the two buffers of `file`, one of the files of `session`.
fn open_buffers(
    editor: &mut EditorState,
    session: &ReviewSession,
    file: &ReviewFile,
) -> FileBuffers {
    let filetype = guess_filetype(&file.path);
    let base = editor.add_unsaved(&file.before_text());
    let _ = editor.set_scratch(base);
    let draft = editor.add_unsaved(&file.after_text());
    protect(editor, draft, file);
    // A list is read as texts: where they are kept says nothing.
    let name = match session.list {
        Some(_) => session.title.clone(),
        None => file.path.display().to_string(),
    };
    let _ = editor.set_unsaved_name(base, Some(name.clone()));
    let _ = editor.set_unsaved_name(draft, Some(name));
    for id in [base, draft] {
        if let Some(buf) = editor.buffer_mut(id) {
            buf.set_filetype(filetype.clone());
        }
    }
    FileBuffers {
        base,
        draft,
        synced: version_of(editor, draft),
    }
}

/// Lets the user edit the proposal of `file`, but not that of a file that
/// goes: it has no text.
fn protect(editor: &mut EditorState, draft: BufferId, file: &ReviewFile) {
    let _ = if file.deletes() {
        editor.set_scratch(draft)
    } else {
        editor.set_draft(draft)
    };
}

fn version_of(editor: &EditorState, id: BufferId) -> BufferVersion {
    editor.buffer(id).map(Buffer::version).unwrap_or_default()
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
            .map(|file| open_buffers(editor, session, file))
            .collect();
        let base_win = editor.active_window().id;
        let draft_win = editor.split_active(SplitAxis::Vertical, true);
        let _ = editor.delete_buffer(placeholder, true);
        let bar_rows = match session.list {
            Some(_) => LIST_BAR_ROWS,
            None => REVIEW_BAR_ROWS,
        };
        let _ = editor.set_tab_dock_rows(tab, bar_rows);
        let mut view = Self {
            tab,
            came_from,
            base_win: Some(base_win),
            draft_win,
            files,
            shown: usize::MAX,
            chosen: None,
            drawn: None,
            opened: BTreeSet::new(),
        };
        let (file, hunk) = (session.active_file, session.active_hunk);
        view.show(editor, file, Some(hunk), session);
        view.apply_layout(editor, session);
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
            let base = self.base_win.map(|w| (w, buffers.base));
            for (win, buffer) in base.into_iter().chain([(self.draft_win, buffers.draft)]) {
                if editor.focus_window(win) {
                    let _ = editor.switch_buffer(buffer);
                }
            }
            if let Some(base_win) = self.base_win {
                editor.enable_diff_pair(base_win, self.draft_win);
            }
            self.shown = file;
            self.drawn = None;
            self.draw_virtual_lines(editor, session);
        }
        self.focus_text(editor, session);
        let on_base = Some(editor.active_window().id) == self.base_win;
        let (side, buffer) = if on_base {
            (DiffSide::Base, buffers.base)
        } else {
            (DiffSide::Proposed, buffers.draft)
        };
        let row = hunk.and_then(|h| session.files.get(file)?.hunk_row(side, h));
        if let Some(row) = row
            && let Some(buf) = editor.buffer(buffer)
        {
            let rope = buf.rope();
            let line = row.min(line_count(rope).saturating_sub(1));
            editor.set_cursor(ruvi_core::coords::CharIdx(rope.line_to_char(line)));
        }
    }

    /// Shows `session` after its files changed. `same` has, for each file it
    /// had, the base lines of the hunks that still do the same, before and
    /// now. New files come after those.
    pub(super) fn update(
        &mut self,
        editor: &mut EditorState,
        session: &ReviewSession,
        same: &[Vec<(BaseLines, BaseLines)>],
    ) -> Result<(), ResponseError> {
        for (buffers, file) in self.files.iter_mut().zip(&session.files) {
            editor
                .rewrite_unsaved(buffers.base, &file.before_text())
                .and_then(|()| editor.rewrite_unsaved(buffers.draft, &file.after_text()))
                .map_err(req_failed)?;
            protect(editor, buffers.draft, file);
            buffers.synced = version_of(editor, buffers.draft);
        }
        for file in session.files.iter().skip(self.files.len()) {
            self.files.push(open_buffers(editor, session, file));
        }
        self.opened = std::mem::take(&mut self.opened)
            .into_iter()
            .filter_map(|(file, start, count)| {
                let hunks = same.get(file)?.iter();
                let (_, now) = hunks.clone().find(|(old, _)| *old == (start, count))?;
                Some((file, now.0, now.1))
            })
            .collect();
        self.drawn = None;
        self.draw_virtual_lines(editor, session);
        Ok(())
    }

    /// Copies the user's edits of the proposals into `session`, and makes
    /// the hunk under the cursor the active one when the review tab is on
    /// screen.
    pub(crate) fn sync(
        &mut self,
        editor: &mut EditorState,
        session: &mut ReviewSession,
    ) -> ViewSync {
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
                // An open question was about the text before.
                session.revision += 1;
                changed = true;
            }
        }
        let windows = editor.tabs().get(&self.tab);
        let has = |w: WindowId| windows.is_some_and(|ws| ws.contains(&w));
        if !self.base_win.is_none_or(has) || !has(self.draft_win) {
            return ViewSync::Broken;
        }
        self.draw_virtual_lines(editor, session);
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
        let side = if Some(window.id) == self.base_win && window.buffer_id == buffers.base {
            DiffSide::Base
        } else if window.id == self.draft_win && window.buffer_id == buffers.draft {
            DiffSide::Proposed
        } else {
            return None;
        };
        let row = editor.cursor_row_byte_col().0.0;
        let file = session.files.get(self.shown)?;
        let heading = || {
            session.list.as_ref()?;
            hunk_of_heading(file, row)
        };
        let hunk = file.hunk_at_row(side, row).or_else(heading)?;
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
    /// tab the review came from, or stays where the user is if that is
    /// elsewhere.
    pub(crate) fn close(self, editor: &mut EditorState) {
        let here = editor.active_tab_id();
        let _ = editor.set_tab_dock_rows(self.tab, 0);
        // Files the user opened next to the review stay.
        let _ = editor.set_tab_label(self.tab, None);
        for win in [self.base_win, Some(self.draft_win)].into_iter().flatten() {
            if editor.tab_of_window(win) == Some(self.tab) && editor.focus_window(win) {
                let _ = editor.close_active_window();
            }
        }
        if editor.switch_tab(self.tab) {
            editor.diffoff_tab();
        }
        for buffers in &self.files {
            for id in [buffers.base, buffers.draft] {
                let _ = editor.delete_buffer(id, true);
            }
        }
        let back = if here == self.tab {
            self.came_from
        } else {
            here
        };
        let _ = editor.switch_tab(back);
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
            view.apply_layout(editor, session);
        }
    }

    /// Makes finishing review `id` go back to tab `tab`, unless that is
    /// the review's own.
    pub(super) fn return_to(&mut self, id: u64, tab: TabId) {
        if let Some(view) = self.views.get_mut(&id).filter(|v| v.tab != tab) {
            view.came_from = tab;
        }
    }

    /// The tab review `id` was opened from.
    pub(super) fn came_from(&self, id: u64) -> Option<TabId> {
        self.views.get(&id).map(|view| view.came_from)
    }

    /// The first hunk of file `path` of review `id` that `lines` touch.
    pub(super) fn hunk_on(&self, id: u64, path: &Path, lines: FlowLines) -> Option<usize> {
        let session = self.store.sessions().iter().find(|s| s.id == id)?;
        let file = session.files.iter().find(|f| f.path.ends_with(path))?;
        let hunks = file.hunks_on(lines.side, lines.first, lines.last);
        hunks.first().copied()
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
    pub(crate) fn sync(&mut self, editor: &mut EditorState) -> (bool, Vec<u64>) {
        let (mut changed, mut broken) = (false, Vec::new());
        for (id, view) in &mut self.views {
            let Some(session) = self.store.get_mut(*id) else {
                continue;
            };
            match view.sync(editor, session) {
                ViewSync::Open(c) => changed |= c,
                // It ends with what comes of the sending.
                ViewSync::Broken if self.sending.contains_key(id) => {}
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

    /// The tab of review `id`.
    pub(crate) fn tab_of(&self, id: u64) -> Option<TabId> {
        self.views.get(&id).map(ReviewView::tab)
    }

    /// The draft buffer of file `file` of review `id`: the proposal the
    /// user edits.
    pub(crate) fn draft_of(&self, id: u64, file: usize) -> Option<BufferId> {
        self.views.get(&id)?.files.get(file).map(|f| f.draft)
    }

    /// The review in the active tab, with its view.
    pub(crate) fn here(&self, editor: &EditorState) -> Option<(&ReviewSession, &ReviewView)> {
        let id = self.in_tab(editor.active_tab_id())?;
        let session = self.store.sessions().iter().find(|s| s.id == id)?;
        Some((session, self.views.get(&id)?))
    }

    /// The bar of the review in tab `tab`, with the view on screen.
    /// The plugin that owns the review shown in `tab`.
    pub(crate) fn owner_in_tab(&self, tab: TabId) -> Option<&str> {
        let id = self.in_tab(tab)?;
        let session = self.store.sessions().iter().find(|s| s.id == id)?;
        Some(&session.plugin)
    }

    pub(crate) fn snapshot_in_tab(&self, tab: TabId) -> Option<ReviewSnapshot> {
        let id = self.in_tab(tab)?;
        let session = self.store.sessions().iter().find(|s| s.id == id)?;
        let view = self.views.get(&id)?;
        let mut snapshot = session.snapshot();
        snapshot.layout = view.layout(session);
        snapshot.recommended = view.follows_recommendation();
        Some(snapshot)
    }

    /// Moves the review in the active tab to its next view (side by side,
    /// inline, recommended). Returns whether there is a review here.
    pub(crate) fn toggle_view(&mut self, editor: &mut EditorState) -> bool {
        let Some(id) = self.in_tab(editor.active_tab_id()) else {
            return false;
        };
        if let (Some(view), Some(session)) = (self.views.get_mut(&id), self.store.get_mut(id)) {
            view.toggle_layout(editor, session);
        }
        true
    }
}

#[path = "review_layout.rs"]
mod layout;

pub(crate) use self::layout::inline_lines;

#[cfg(test)]
#[path = "review_view_tests.rs"]
mod tests;
