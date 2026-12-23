//! A code node's code in the map tab (decision 0031, 2026-12-22 amendment):
//! the node's whole file full screen, its changed lines marked as in the
//! review's inline view, and the node's explanation in a note drawn like a
//! map box above the first change, its left line on the first column of
//! that code.
//!
//! While the user browses, the window shows a read-only copy of the
//! proposal and keeps the map's keys, so the arrows go on moving between
//! nodes and no key can change the code by accident. `<leader>htm` or `m`
//! swaps the copy for the proposal itself (the review's draft buffer) to
//! edit it with Vim keys, and back.

use compact_str::CompactString;
use ruvi_core::coords::{BufferRow, CharIdx};
use ruvi_core::editor::{BufferId, EditorState, VirtualLine, VirtualLineKind, WindowId};
use ruvi_core::flow::map::{text_width, wrap_text};
use ruvi_core::flow::{FlowNodeState, FlowSession, FlowTarget};
use ruvi_core::review::{DiffSide, ReviewFile, ReviewSession};
use ruvi_core::statusline::guess_filetype;
use ruvi_core::tx::BufferVersion;
use ruvi_modal::keymap_spec::{MAP_EDIT_FILETYPE, MAP_FILETYPE};

use super::review::PluginReviews;
use super::review_view::inline_lines;

/// Cells a note takes beside its text: its left line, and one space of
/// padding on each side.
const NOTE_FRAME_CELLS: usize = 3;
/// Rows the bar under the code takes (file, node, browsing or editing).
pub(crate) const CODE_BAR_ROWS: u16 = 1;

/// The code a map tab shows for one node.
#[derive(Clone, Debug)]
pub(crate) struct MapCode {
    /// The node whose code shows.
    pub(crate) node: String,
    review: u64,
    file: usize,
    /// The read-only copy of the proposal shown while browsing.
    copy: BufferId,
    /// The proposal's version the copy and the marks were made from.
    drawn: BufferVersion,
    /// The window's text columns the note was wrapped for.
    cols: u16,
    /// Whether the window shows the proposal itself, to edit it.
    pub(crate) editing: bool,
}

/// Where a node's code is: its review and the file's index there.
fn code_target(node: &FlowNodeState, reviews: &PluginReviews) -> Option<(u64, usize)> {
    let FlowTarget::Review {
        review,
        file: Some(path),
        ..
    } = &node.target
    else {
        return None;
    };
    let session = reviews
        .store()
        .sessions()
        .iter()
        .find(|s| s.id == *review)?;
    let file = session.files.iter().position(|f| &f.path == path)?;
    Some((*review, file))
}

fn review_file(
    reviews: &PluginReviews,
    review: u64,
    file: usize,
) -> Option<(&ReviewSession, &ReviewFile)> {
    let session = reviews.store().sessions().iter().find(|s| s.id == review)?;
    Some((session, session.files.get(file)?))
}

/// The note above the first change of `file`: `node`'s title and its
/// explanation at the first column of that change, wrapped at `textwidth`,
/// or narrower when the window's `cols` text columns leave less room.
fn note_lines(
    node: &FlowNodeState,
    file: &ReviewFile,
    (textwidth, cols): (usize, usize),
    tabstop: usize,
) -> Vec<VirtualLine> {
    let indent = file
        .hunks
        .first()
        .and_then(|h| {
            let d = h.diff;
            file.after_lines
                .get(d.new_start)
                .filter(|_| d.new_count > 0)
                .or_else(|| file.before_lines.get(d.old_start))
        })
        .map_or(0, |line| indent_cells(line, tabstop));
    let room = textwidth.min(cols.saturating_sub(indent));
    let text_cells = room.saturating_sub(NOTE_FRAME_CELLS).max(1);
    let body = wrap_text(&node.body, text_cells);
    let widest = body
        .iter()
        .map(|l| text_width(l))
        .chain([text_width(&node.title)])
        .max()
        .unwrap_or(0)
        .min(text_cells);
    let width = u16::try_from(widest + NOTE_FRAME_CELLS).unwrap_or(u16::MAX);
    let indent = u16::try_from(indent).unwrap_or(0);
    std::iter::once((node.title.clone(), true))
        .chain(body.into_iter().map(|l| (l, false)))
        .map(|(text, title)| VirtualLine {
            text,
            kind: VirtualLineKind::Note {
                indent,
                width,
                title,
                kind: node.kind,
            },
        })
        .collect()
}

/// Display columns of the blanks `line` starts with.
fn indent_cells(line: &str, tabstop: usize) -> usize {
    let tabstop = tabstop.max(1);
    line.chars()
        .take_while(|c| c.is_whitespace())
        .fold(0, |col, c| {
            if c == '\t' {
                col + tabstop - col % tabstop
            } else {
                col + 1
            }
        })
}

/// Marks the code in window `win` (the active one) showing buffer
/// `buffer`: the inline diff of the file and the note of `node` above its
/// first change. Returns the window's text columns the note fits in.
fn draw_marks(
    editor: &mut EditorState,
    win: WindowId,
    buffer: BufferId,
    node: &FlowNodeState,
    file: &ReviewFile,
) -> u16 {
    let window = editor.active_window();
    let cols = window.viewport().0;
    let textwidth = usize::from(window.options.textwidth);
    let tabstop = usize::from(window.options.tabstop);
    let mut lines = inline_lines(file);
    if let Some(hunk) = file.hunks.first() {
        let row = BufferRow(hunk.diff.new_start);
        let mut before = note_lines(node, file, (textwidth, usize::from(cols)), tabstop);
        before.extend(lines.before.remove(&row).unwrap_or_default());
        lines.before.insert(row, before);
    }
    lines.buffer = buffer;
    let _ = editor.set_window_virtual_lines(win, Some(lines));
    cols
}

/// Opens a read-only copy of the proposal of `file` in the active window.
fn open_copy(
    editor: &mut EditorState,
    draft: BufferId,
    file: &ReviewFile,
) -> (BufferId, BufferVersion) {
    let (text, version) = editor
        .buffer(draft)
        .map(|b| (b.rope().to_string(), b.version()))
        .unwrap_or_default();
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

/// Puts the cursor on the first change of `file` and that change, with
/// the note above it, at the top of the active window.
fn frame_first_change(editor: &mut EditorState, file: &ReviewFile) {
    let first = file.hunk_row(DiffSide::Proposed, 0).unwrap_or(0);
    put_cursor_on_row(editor, first);
    let rope = editor.active_buffer().rope();
    let top = editor
        .active_window()
        .display_map()
        .buffer_to_visual(BufferRow(first), 0, rope)
        .row;
    let _ = editor.set_active_top_visual_row(top);
}

/// `zz` while the code of `code` shows: frames its first change again.
pub(crate) fn frame(
    editor: &mut EditorState,
    win: WindowId,
    code: &MapCode,
    reviews: &PluginReviews,
) {
    if let Some((_, file)) = review_file(reviews, code.review, code.file)
        && editor.focus_window(win)
    {
        frame_first_change(editor, file);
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
    let draft = reviews.draft_of(review, file)?;
    let (_, review_file) = review_file(reviews, review, file)?;
    if !editor.focus_window(win) {
        return None;
    }
    let (copy, drawn) = open_copy(editor, draft, review_file);
    let _ = editor.set_window_key_layer(win, Some(CompactString::new(MAP_FILETYPE)));
    let cols = draw_marks(editor, win, copy, node, review_file);
    frame_first_change(editor, review_file);
    Some(MapCode {
        node: node_id.to_owned(),
        review,
        file,
        copy,
        drawn,
        cols,
        editing: false,
    })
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
    let (Some(node), Some((_, file))) = (
        session.nodes.iter().find(|n| n.id == code.node),
        review_file(reviews, code.review, code.file),
    ) else {
        return;
    };
    if !editor.focus_window(win) {
        return;
    }
    let row = editor.cursor_row_byte_col().0.0;
    if code.editing {
        let old = code.copy;
        (code.copy, code.drawn) = open_copy(editor, draft, file);
        let _ = editor.delete_buffer(old, true);
        let _ = editor.set_window_key_layer(win, Some(CompactString::new(MAP_FILETYPE)));
        code.cols = draw_marks(editor, win, code.copy, node, file);
    } else {
        let _ = editor.switch_buffer(draft);
        let _ = editor.set_window_key_layer(win, Some(CompactString::new(MAP_EDIT_FILETYPE)));
        code.cols = draw_marks(editor, win, draft, node, file);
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
    let Some(draft) = reviews.draft_of(code.review, code.file) else {
        return false;
    };
    let (Some(node), Some((_, file)), Some(version)) = (
        session.nodes.iter().find(|n| n.id == code.node),
        review_file(reviews, code.review, code.file),
        editor.buffer(draft).map(ruvi_core::buffer::Buffer::version),
    ) else {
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
        (code.copy, code.drawn) = open_copy(editor, draft, file);
        let _ = editor.delete_buffer(old, true);
        put_cursor_on_row(editor, row);
    }
    let changed = edited || cols != code.cols;
    if changed {
        let shown = if code.editing { draft } else { code.copy };
        code.cols = draw_marks(editor, win, shown, node, file);
        code.drawn = version;
    }
    let _ = editor.focus_window(back);
    changed
}

/// What the bar under the code says: the file and the node.
pub(crate) fn bar_text(
    code: &MapCode,
    session: &FlowSession,
    reviews: &PluginReviews,
) -> (String, String) {
    let path = review_file(reviews, code.review, code.file)
        .map(|(_, f)| f.path.display().to_string())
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
