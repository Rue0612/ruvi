//! A code node's code in the map tab (decision 0031, 2026-12-22 amendment):
//! the node's whole file full screen, its changed lines marked as in the
//! review's inline view, and the node's explanation in a note drawn like a
//! map box above the node's own lines, its left line on the first column of
//! that code.
//!
//! While the user browses, the window shows a read-only copy of the
//! proposal and keeps the map's keys, so the arrows go on moving between
//! nodes and no key can change the code by accident. `<leader>htm` or `m`
//! swaps the copy for the proposal itself (the review's draft buffer) to
//! edit it with Vim keys, and back.

use std::collections::BTreeMap;
use std::ops::Range;

use compact_str::CompactString;
use ruvi_core::coords::{BufferRow, CharIdx};
use ruvi_core::editor::{BufferId, EditorState, WindowId};
use ruvi_core::flow::{FlowNodeState, FlowSession};
use ruvi_core::review::{ReviewFile, ReviewSession};
use ruvi_core::statusline::guess_filetype;
use ruvi_core::tx::BufferVersion;
use ruvi_modal::keymap_spec::{MAP_EDIT_FILETYPE, MAP_FILETYPE};
use ruvi_tui::ui::review::DELETED_SUFFIX;

use super::map_marks::Shown;
use super::map_owners::{HunkKey, file_of};
use super::map_read::Piece;
use super::review::PluginReviews;
use super::review_actions::Tally;

/// Rows the bar under a review's map and its code takes.
pub(crate) const CODE_BAR_ROWS: u16 = 1;

/// The code a map tab shows for one node.
#[derive(Clone, Debug)]
pub(crate) struct MapCode {
    /// The node whose code shows.
    pub(crate) node: String,
    pub(super) review: u64,
    pub(super) file: usize,
    /// The read-only copy of the proposal shown while browsing.
    pub(super) copy: BufferId,
    /// The proposal's version the copy and the marks were made from.
    drawn: BufferVersion,
    /// The window's text columns the note was wrapped for.
    pub(super) cols: u16,
    /// Whether the window shows the proposal itself, to edit it.
    pub(crate) editing: bool,
    /// The hunks of the file, as drawn.
    pub(super) keys: Vec<HunkKey>,
    /// The rows of the proposal each hunk added.
    pub(super) added: Vec<Range<usize>>,
    /// Every row of deleted text, with its hunk.
    pub(super) deleted: Vec<(usize, Piece)>,
    /// What is drawn above each row of the proposal.
    pub(super) above: BTreeMap<BufferRow, Vec<Option<(usize, Piece)>>>,
    /// The hunk whose first rows of deleted text were read and are left out,
    /// and how many.
    pub(super) passed: Option<(usize, usize)>,
}

/// Where a node's code is: its review and the file's index there.
fn code_target(node: &FlowNodeState, reviews: &PluginReviews) -> Option<(u64, usize)> {
    let mut sessions = reviews.store().sessions().iter();
    sessions.find_map(|s| Some((s.id, file_of(node, s)?)))
}

fn review_file(
    reviews: &PluginReviews,
    review: u64,
    file: usize,
) -> Option<(&ReviewSession, &ReviewFile)> {
    let session = reviews.store().sessions().iter().find(|s| s.id == review)?;
    Some((session, session.files.get(file)?))
}

/// The node whose code `code` is, as it is now.
fn shown<'a>(
    code: &MapCode,
    session: &'a FlowSession,
    reviews: &'a PluginReviews,
) -> Option<Shown<'a>> {
    let (review, _) = review_file(reviews, code.review, code.file)?;
    Shown::new(session, review, code.file, &code.node)
}

/// Where the text of a proposal is.
#[derive(Clone, Copy)]
enum Source {
    /// In a buffer that the user may edit.
    Draft(BufferId),
    /// Only in the review, which is read (decision 0090).
    Review,
}

impl Source {
    fn of(reviews: &PluginReviews, review: u64, file: usize) -> Option<Self> {
        if reviews.is_read_only(review) {
            return Some(Self::Review);
        }
        reviews.draft_of(review, file).map(Self::Draft)
    }

    fn version(self, editor: &EditorState) -> Option<BufferVersion> {
        match self {
            Self::Draft(draft) => editor.buffer(draft).map(ruvi_core::buffer::Buffer::version),
            Self::Review => Some(BufferVersion::default()),
        }
    }
}

/// Opens a read-only copy of the proposal of `file`, or of the text that
/// goes with a deleted file, in the active window.
fn open_copy(
    editor: &mut EditorState,
    source: Source,
    file: &ReviewFile,
) -> (BufferId, BufferVersion) {
    let version = source.version(editor).unwrap_or_default();
    let text = match source {
        _ if file.deletes() => file.before_text(),
        Source::Review => file.after_text(),
        Source::Draft(draft) => {
            let draft = editor.buffer(draft);
            draft.map(|b| b.rope().to_string()).unwrap_or_default()
        }
    };
    let copy = editor.open_text(&text, None);
    let _ = editor.set_scratch(copy);
    let name = CompactString::from(file.path.display().to_string());
    let _ = editor.set_unsaved_name(copy, Some(name));
    if let Some(buf) = editor.buffer_mut(copy) {
        buf.set_readonly(true);
        buf.set_filetype(guess_filetype(&file.path).map(CompactString::from));
    }
    (copy, version)
}

fn put_cursor_on_row(editor: &mut EditorState, row: usize) {
    let rope = editor.active_buffer().rope();
    let line = row.min(rope.len_lines().saturating_sub(1));
    editor.set_cursor(CharIdx(rope.line_to_char(line)));
}

/// Rows of code kept in sight above a node's note, such as the start of the
/// function that changed.
const CONTEXT_ROWS: usize = 3;

/// Puts the cursor on row `first`, where a node's changes start, near the
/// top of the active window: above it are its note and a little of the code
/// that comes before.
fn frame_own_lines(editor: &mut EditorState, first: usize) {
    put_cursor_on_row(editor, first);
    let rope = editor.active_buffer().rope();
    let top = editor
        .active_window()
        .display_map()
        .buffer_to_visual(BufferRow(first.saturating_sub(CONTEXT_ROWS)), 0, rope)
        .row;
    let _ = editor.set_active_top_visual_row(top);
}

/// `zz` while the code of `code` shows: frames its node's lines again.
pub(crate) fn frame(
    editor: &mut EditorState,
    win: WindowId,
    session: &FlowSession,
    code: &mut MapCode,
    reviews: &PluginReviews,
) {
    if let Some(shown) = shown(code, session, reviews)
        && editor.focus_window(win)
    {
        code.passed = None;
        let buffer = editor.active_buffer_id();
        code.draw_marks(editor, (win, buffer), shown);
        frame_own_lines(editor, shown.row);
    }
}

/// Shows the code of the active node of `session` in window `win`,
/// browsing, with the cursor on the first change. Returns the code shown,
/// or `None` when the node has no code to show.
pub(crate) fn show(
    editor: &mut EditorState,
    win: WindowId,
    session: &FlowSession,
    node_id: &str,
    reviews: &PluginReviews,
) -> Option<MapCode> {
    let node = session.nodes.iter().find(|n| n.id == node_id)?;
    let (review, file) = code_target(node, reviews)?;
    let source = Source::of(reviews, review, file)?;
    let (reviewed, _) = review_file(reviews, review, file)?;
    let shown = Shown::new(session, reviewed, file, node_id)?;
    if !editor.focus_window(win) {
        return None;
    }
    let (copy, drawn) = open_copy(editor, source, shown.file);
    if let Some(name) = reviews.name_of_read(review, file) {
        let _ = editor.set_unsaved_name(copy, Some(CompactString::from(name)));
    }
    let _ = editor.set_window_key_layer(win, Some(CompactString::new(MAP_FILETYPE)));
    // A line cut at the window's edge would hide part of a change.
    editor.window_options_mut().wrap = true;
    let mut code = MapCode {
        node: node_id.to_owned(),
        review,
        file,
        copy,
        drawn,
        cols: 0,
        editing: false,
        keys: Vec::new(),
        added: Vec::new(),
        deleted: Vec::new(),
        above: BTreeMap::new(),
        passed: None,
    };
    code.draw_marks(editor, (win, copy), shown);
    frame_own_lines(editor, shown.row);
    Some(code)
}

/// Puts the map back in window `win` (showing `map_buffer`) and drops the
/// copy of `code`.
pub(crate) fn hide(editor: &mut EditorState, win: WindowId, map_buffer: BufferId, code: &MapCode) {
    if editor.focus_window(win) {
        let _ = editor.switch_buffer(map_buffer);
    }
    let _ = editor.set_window_virtual_lines(win, None);
    let _ = editor.set_window_key_layer(win, None);
    drop_copy(editor, code);
}

/// Deletes the read-only copy of `code`.
pub(crate) fn drop_copy(editor: &mut EditorState, code: &MapCode) {
    let _ = editor.delete_buffer(code.copy, true);
}

/// Swaps the copy for the proposal (to edit it) or back (to browse), with
/// the cursor on the same row.
pub(crate) fn toggle_editing(
    editor: &mut EditorState,
    win: WindowId,
    session: &FlowSession,
    code: &mut MapCode,
    reviews: &PluginReviews,
) {
    let Some(draft) = reviews.draft_of(code.review, code.file) else {
        return;
    };
    let Some(shown) = shown(code, session, reviews) else {
        return;
    };
    if !editor.focus_window(win) {
        return;
    }
    let row = editor.cursor_row_byte_col().0.0;
    if code.editing {
        let old = code.copy;
        (code.copy, code.drawn) = open_copy(editor, Source::Draft(draft), shown.file);
        let _ = editor.delete_buffer(old, true);
        let _ = editor.set_window_key_layer(win, Some(CompactString::new(MAP_FILETYPE)));
        code.draw_marks(editor, (win, code.copy), shown);
    } else {
        let _ = editor.switch_buffer(draft);
        let _ = editor.set_window_key_layer(win, Some(CompactString::new(MAP_EDIT_FILETYPE)));
        code.draw_marks(editor, (win, draft), shown);
    }
    code.editing = !code.editing;
    put_cursor_on_row(editor, row);
}

/// Brings the copy and the marks up to date when the proposal changed (an
/// edit here or in the review's tab) or the window changed width. Returns
/// whether anything changed.
pub(crate) fn refresh(
    editor: &mut EditorState,
    win: WindowId,
    session: &FlowSession,
    code: &mut MapCode,
    reviews: &PluginReviews,
) -> bool {
    let Some(source) = Source::of(reviews, code.review, code.file) else {
        return false;
    };
    let (Some(shown), Some(version)) = (shown(code, session, reviews), source.version(editor))
    else {
        return false;
    };
    let back = editor.active_window().id;
    if !editor.focus_window(win) {
        return false;
    }
    let cols = editor.active_window().viewport().0;
    let edited = version != code.drawn;
    if edited && !code.editing {
        let row = editor.cursor_row_byte_col().0.0;
        let old = code.copy;
        (code.copy, code.drawn) = open_copy(editor, source, shown.file);
        let _ = editor.delete_buffer(old, true);
        put_cursor_on_row(editor, row);
    }
    let changed = edited || cols != code.cols;
    if changed {
        let buffer = match source {
            Source::Draft(draft) if code.editing => draft,
            _ => code.copy,
        };
        code.draw_marks(editor, (win, buffer), shown);
        code.drawn = version;
    }
    let _ = editor.focus_window(back);
    changed
}

/// The answers so far to review `id`.
pub(super) fn tally(id: u64, reviews: &PluginReviews) -> (usize, usize, usize) {
    let review = reviews.store().sessions().iter().find(|s| s.id == id);
    let tally = review.map_or_else(Tally::default, Tally::of);
    (tally.accepted, tally.rejected, tally.pending)
}

/// What the bar under the code says: the file and the node.
pub(crate) fn bar_text(
    code: &MapCode,
    session: &FlowSession,
    reviews: &PluginReviews,
) -> (String, String) {
    let path = review_file(reviews, code.review, code.file)
        .map(|(s, f)| {
            let path = f.path.strip_prefix(&s.root).unwrap_or(&f.path);
            let suffix = if f.deletes() { DELETED_SUFFIX } else { "" };
            format!("{}{suffix}", path.display())
        })
        .unwrap_or_default();
    let title = session
        .nodes
        .iter()
        .find(|n| n.id == code.node)
        .map(|n| n.title.clone())
        .unwrap_or_default();
    (path, title)
}

#[cfg(test)]
#[path = "map_code_tests.rs"]
mod tests;
