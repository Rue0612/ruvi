//! What a map tab draws on a node's code (decision 0031): the inline diff,
//! with each row of deleted text known by its hunk, and the node's note
//! above its own lines (decision 0061).

use std::ops::Range;

use ruvi_core::coords::{BufferRow, CharIdx, VisualRow};
use ruvi_core::diff::{DiffHunk, DiffRowKind};
use ruvi_core::editor::{
    BufferId, EditorState, VirtualLine, VirtualLineKind, WindowId, WindowVirtualLines,
};
use ruvi_core::file_lines::line_count;
use ruvi_core::flow::map::{text_width, wrap_text};
use ruvi_core::flow::{FlowNodeState, FlowSession, FlowTarget};
use ruvi_core::review::{DiffSide, ReviewFile, ReviewSession};
use ruvi_core::visible_text::cut_text;

use super::map_code::MapCode;
use super::map_owners::{HunkKey, hunks_of};
use super::map_read::Piece;
use super::review_view::inline_lines;

/// Cells a note takes beside its text: its left line, and two spaces of
/// padding on each side.
const NOTE_FRAME_CELLS: usize = 5;
/// How a line starts that only brings in names from other files.
const IMPORTS: [&str; 6] = ["use ", "pub use ", "import ", "from ", "#include", "using "];

/// A node whose code shows.
#[derive(Clone, Copy)]
pub(super) struct Shown<'a> {
    pub(super) node: &'a FlowNodeState,
    pub(super) file: &'a ReviewFile,
    /// The row of the window's text where its changes start.
    pub(super) row: usize,
}

impl<'a> Shown<'a> {
    /// Node `id` of `flow`, about file `index` of `review`.
    pub(super) fn new(
        flow: &'a FlowSession,
        review: &'a ReviewSession,
        index: usize,
        id: &str,
    ) -> Option<Self> {
        let node = flow.nodes.iter().find(|n| n.id == id)?;
        let file = review.files.get(index)?;
        let start = |hunk: usize| file.hunks.get(hunk).map(|h| own_rows(file, h.diff).start);
        let side = if file.deletes() {
            DiffSide::Base
        } else {
            DiffSide::Proposed
        };
        let line = match node.target {
            FlowTarget::Review { lines, .. } => lines,
            _ => None,
        };
        let line = line.filter(|l| l.side == side);
        let hunks = hunks_of(flow, review, index, node);
        let telling = hunks.iter().find(|h| !only_imports(file, **h));
        let first = telling.or(hunks.first()).copied().and_then(start);
        let row = first.max(line.map(|l| l.first));
        let row = row.or_else(|| start(0)).unwrap_or(0);
        Some(Self { node, file, row })
    }
}

/// The rows `diff` has in the text the window shows: its new lines, or, in a
/// file that goes, its old ones.
pub(super) const fn own_rows(file: &ReviewFile, diff: DiffHunk) -> Range<usize> {
    let (start, count) = if file.deletes() {
        (diff.old_start, diff.old_count)
    } else {
        (diff.new_start, diff.new_count)
    };
    start..start + count
}

/// Whether hunk `hunk` of `file` changes nothing but blank lines and the
/// names that it takes from other files.
fn only_imports(file: &ReviewFile, hunk: usize) -> bool {
    let d = file.hunks[hunk].diff;
    let old = file.before_lines.iter().skip(d.old_start).take(d.old_count);
    let new = file.after_lines.iter().skip(d.new_start).take(d.new_count);
    old.chain(new)
        .map(|line| line.trim())
        .all(|line| line.is_empty() || IMPORTS.iter().any(|start| line.starts_with(start)))
}

/// The inline diff of `file`, or, of a file that goes, its text as deleted.
fn marked_lines(file: &ReviewFile) -> WindowVirtualLines {
    if !file.deletes() {
        return inline_lines(file);
    }
    let rows = (0..file.before_lines.len()).map(|row| (BufferRow(row), DiffRowKind::Deleted));
    WindowVirtualLines {
        row_kinds: rows.collect(),
        ..WindowVirtualLines::default()
    }
}

/// The note above the first row of a node's changes: its title and its explanation at
/// the first column of that row, wrapped at `textwidth`, or narrower when
/// the window's `cols` text columns leave less room. Empty rows keep it
/// apart from the code, and its title and text apart from its edges.
fn note_lines(
    Shown { node, file, row }: Shown<'_>,
    (textwidth, cols): (usize, usize),
    tabstop: usize,
) -> Vec<VirtualLine> {
    // Above a pure deletion the code to line up with is the deleted one.
    let deleted = file.hunks.iter().map(|h| h.diff);
    let deleted = deleted
        .filter(|d| d.new_start == row && d.new_count == 0)
        .find_map(|d| file.before_lines.get(d.old_start));
    let deleted = if file.deletes() {
        file.before_lines.get(row)
    } else {
        deleted
    };
    let indent = deleted
        .or_else(|| file.after_lines.get(row))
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
    let row = |text: String, width, title| VirtualLine {
        text,
        kind: VirtualLineKind::Note {
            indent,
            width,
            title,
            kind: node.kind,
        },
    };
    let apart = || row(String::new(), 0, false);
    let edge = || row(String::new(), width, false);
    let mut lines = vec![apart(), edge(), row(node.title.clone(), width, true)];
    if !node.body.is_empty() {
        lines.push(edge());
        lines.extend(body.into_iter().map(|text| row(text, width, false)));
    }
    lines.extend([edge(), apart()]);
    lines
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

impl MapCode {
    /// The rows of deleted text drawn above buffer row `row`, note included
    /// (`None`), from the top.
    pub(super) fn above(&self, row: BufferRow) -> &[Option<(usize, Piece)>] {
        self.above.get(&row).map_or(&[], Vec::as_slice)
    }

    /// The hunk that added row `row` of the proposal, and which of its lines
    /// that is.
    pub(super) fn new_line(&self, row: usize) -> Option<(usize, usize)> {
        let mut added = self.added.iter().enumerate();
        added.find_map(|(hunk, rows)| rows.contains(&row).then(|| (hunk, row - rows.start)))
    }

    /// Marks the code in window `win` (the active one) showing buffer
    /// `buffer`: the inline diff of the file and the note of `node` above its
    /// own first line.
    pub(super) fn draw_marks(
        &mut self,
        editor: &mut EditorState,
        (win, buffer): (WindowId, BufferId),
        shown: Shown<'_>,
    ) {
        let file = shown.file;
        let window = editor.active_window();
        self.cols = window.viewport().0;
        let cols = usize::from(self.cols).max(1);
        let textwidth = usize::from(window.options.textwidth);
        let tabstop = usize::from(window.options.tabstop);
        let mut lines = marked_lines(file);
        lines.buffer = buffer;
        lines.before.clear();
        self.above.clear();
        self.deleted.clear();
        let hunks = file.hunks.iter().map(|h| h.diff);
        self.added = hunks.map(|d| own_rows(file, d)).collect();
        let keys: Vec<_> = (0..file.hunks.len())
            .map(|hunk| HunkKey::of(self.file, file, hunk))
            .collect();
        // Nothing was read of a change that an edit made or moved there.
        let same = |hunk: usize| self.keys.get(hunk) == keys.get(hunk);
        self.passed = self.passed.filter(|&(hunk, _)| same(hunk));
        self.keys = keys;
        let first = BufferRow(shown.row);
        if self.passed.is_none() {
            let note = note_lines(shown, (textwidth, cols), tabstop);
            self.above.insert(first, vec![None; note.len()]);
            lines.before.insert(first, note);
        }
        let above = if file.deletes() { &[] } else { &file.hunks[..] };
        for (hunk, h) in above.iter().enumerate() {
            let d = h.diff;
            let old = file.before_lines.iter().skip(d.old_start).take(d.old_count);
            let rows = old.enumerate().flat_map(|(line, text)| {
                let parts = cut_text(text, cols, tabstop).into_iter().enumerate();
                parts.map(move |(part, text)| {
                    let new = false;
                    (Piece { new, line, part }, text)
                })
            });
            let rows: Vec<_> = rows.collect();
            self.deleted.extend(rows.iter().map(|(p, _)| (hunk, *p)));
            let passed = self.passed.filter(|(h, _)| *h == hunk);
            let passed = passed.map_or(0, |(_, rows)| rows);
            for (piece, text) in rows.into_iter().skip(passed) {
                let row = BufferRow(d.new_start);
                self.above.entry(row).or_default().push(Some((hunk, piece)));
                let kind = VirtualLineKind::Deleted;
                let line = VirtualLine { text, kind };
                lines.before.entry(row).or_default().push(line);
            }
        }
        let _ = editor.set_window_virtual_lines(win, Some(lines));
    }

    /// Brings row `piece` of hunk `hunk` to the top of the active window,
    /// which shows this code. Deleted rows above it that were read are left
    /// out: they may fill more than a window, and no cursor can be on them.
    pub(super) fn scroll_to(
        &mut self,
        editor: &mut EditorState,
        shown: Shown<'_>,
        (hunk, piece): (usize, Piece),
    ) {
        let old = self.deleted.iter().filter(|(h, _)| *h == hunk);
        let passed = if piece.new && piece.line > 0 {
            0
        } else {
            old.take_while(|(_, p)| *p != piece).count()
        };
        self.passed = (passed > 0).then_some((hunk, passed));
        let (win, buffer) = (editor.active_window().id, editor.active_buffer_id());
        self.draw_marks(editor, (win, buffer), shown);
        let rows = own_rows(shown.file, shown.file.hunks[hunk].diff);
        let row = rows.start + if piece.new { piece.line } else { 0 };
        let part = if piece.new { piece.part } else { 0 };
        let map = editor.active_window().display_map();
        let top = VisualRow(map.visual_rows_for_buffer_row(BufferRow(row)).start + part);
        let start = map.visual_row(top).map_or(0, |e| e.byte_range.start);
        let rope = editor.active_buffer().rope();
        let line = row.min(line_count(rope).saturating_sub(1));
        let at = rope.byte_to_char(rope.line_to_byte(line) + start);
        editor.set_cursor(CharIdx(at));
        let _ = editor.set_active_top_visual_row(top);
    }
}
