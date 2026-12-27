//! What of a node's code was on the screen (decision 0061): a yes counts
//! only once every row the node asks about was drawn, and the last one for
//! `question_delay`.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use ruvi_core::coords::{BufferRow, VisualRow};
use ruvi_core::editor::EditorState;
use ruvi_core::review::{DiffSide, ReviewFile};

use super::map_code::MapCode;
use super::map_marks::own_rows;
use super::map_owners::{Asked, HunkKey};

/// One screen row of a hunk: line `line` of its old text drawn between the
/// rows, or of the window's own text (`new`), from its first, and `part` of it when it wraps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Piece {
    pub(super) new: bool,
    pub(super) line: usize,
    pub(super) part: usize,
}

/// The rows of each hunk that were drawn, in a window `cols` wide.
#[derive(Clone, Debug, Default)]
pub(super) struct Reading {
    cols: u16,
    rows: BTreeMap<HunkKey, BTreeSet<Piece>>,
    /// Since when all the shown node asks about was drawn.
    pub(super) whole: Option<Instant>,
}

impl Reading {
    /// Notes the rows of `code` that the active window draws.
    pub(super) fn note(&mut self, editor: &EditorState, code: &MapCode) {
        let window = editor.active_window();
        let (cols, height) = window.viewport();
        if self.cols != cols {
            // Lines wrap elsewhere now.
            self.rows.clear();
            self.cols = cols;
        }
        let map = window.display_map();
        let mut left = usize::from(height);
        let mut vrow = window.top_visual_row.0;
        while left > 0 {
            let entry = map.visual_row(VisualRow(vrow));
            let row = entry.map_or(editor.active_buffer().rope().len_lines(), |e| {
                e.buffer_row.0
            });
            if entry.is_none_or(|e| !e.is_continuation) {
                let above = code.above(BufferRow(row));
                for (hunk, piece) in above.iter().take(left).flatten() {
                    self.add(code, *hunk, *piece);
                }
                left = left.saturating_sub(above.len());
            }
            if entry.is_none() || left == 0 {
                return;
            }
            if let Some((hunk, line)) = code.new_line(row) {
                let part = vrow - map.visual_rows_for_buffer_row(BufferRow(row)).start;
                let new = true;
                self.add(code, hunk, Piece { new, line, part });
            }
            left -= 1;
            vrow += 1;
        }
    }

    fn add(&mut self, code: &MapCode, hunk: usize, piece: Piece) {
        if let Some(key) = code.keys.get(hunk) {
            self.rows.entry(key.clone()).or_default().insert(piece);
        }
    }

    /// The first row of `asked` that was not drawn yet.
    pub(super) fn missing(
        &self,
        editor: &EditorState,
        code: &MapCode,
        file: &ReviewFile,
        asked: &[Asked],
    ) -> Option<(usize, Piece)> {
        asked.iter().find_map(|a| {
            let drawn = code.keys.get(a.hunk).and_then(|key| self.rows.get(key));
            let pieces = pieces(editor, code, file, *a);
            let mut missing = pieces.into_iter();
            missing
                .find(|p| drawn.is_none_or(|rows| !rows.contains(p)))
                .map(|p| (a.hunk, p))
        })
    }
}

/// Every screen row that `asked` is about, from the top.
fn pieces(editor: &EditorState, code: &MapCode, file: &ReviewFile, asked: Asked) -> Vec<Piece> {
    let diff = file.hunks[asked.hunk].diff;
    let map = editor.active_window().display_map();
    let old = code.deleted.iter().filter(|(hunk, _)| *hunk == asked.hunk);
    let old = old.map(|(_, piece)| *piece);
    let rows = own_rows(file, diff);
    let new = rows.clone().enumerate().flat_map(|(line, row)| {
        let row = BufferRow(row);
        let parts = map.visual_rows_for_buffer_row(row).len();
        (0..parts).map(move |part| Piece {
            new: true,
            line,
            part,
        })
    });
    let all: Vec<Piece> = old.chain(new).collect();
    let Some(lines) = asked.lines else {
        return all;
    };
    let own = |p: &&Piece| {
        let (side, start) = if p.new && !file.deletes() {
            (DiffSide::Proposed, rows.start)
        } else {
            (DiffSide::Base, diff.old_start)
        };
        side == lines.side && (lines.first..=lines.last).contains(&(start + p.line))
    };
    let own: Vec<Piece> = all.iter().filter(own).copied().collect();
    if own.is_empty() { all } else { own }
}
