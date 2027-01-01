//! Rows a pane draws between its buffer's lines: diff filler rows and
//! virtual lines (a review's deleted text in its inline view, decision
//! 0031).

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::ops::Range;

use ruvi_core::coords::BufferRow;
use ruvi_core::editor::{
    ListRow, VirtualLine, VirtualLineKind, WindowOptions, WindowRenderSnapshot,
};
use ruvi_core::flow::FlowNodeKind;
use ruvi_core::visible_text::visible_grapheme;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::UiTheme;
use super::diagnostic_draw::{BLOCK_PAD, MessageInk};
use super::pane::invisible_colors;
use crate::ui::flow::kind_color;
use crate::ui::grid::{CellGrid, CellModifiers};
use crate::ui::sanitize::sanitize_text;

/// A tab in a virtual line's text.
const TAB: &str = "\t";
/// Sign of a deleted virtual line in the gutter.
const DELETED_SIGN: char = '-';

/// The rows a pane draws between buffer lines.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Between<'a> {
    /// Diff filler rows before each buffer row.
    pub(super) filler_before: Option<&'a BTreeMap<BufferRow, u16>>,
    /// Diff filler rows after the last buffer row.
    pub(super) filler_eof: u16,
    /// Virtual lines before each buffer row (a row past the end holds those
    /// after the last line).
    pub(super) virtual_lines: Option<&'a BTreeMap<BufferRow, Vec<VirtualLine>>>,
    /// The headings and titles of a list of texts.
    pub(super) list_rows: Option<&'a BTreeMap<BufferRow, ListRow>>,
}

impl<'a> Between<'a> {
    /// Nothing between the lines.
    pub(super) const NONE: Self = Self {
        filler_before: None,
        filler_eof: 0,
        virtual_lines: None,
        list_rows: None,
    };

    /// The rows between the lines of window `win`.
    pub(super) fn of(win: &'a WindowRenderSnapshot) -> Self {
        Self {
            filler_before: Some(&win.diff_filler_before),
            filler_eof: win.diff_filler_eof,
            virtual_lines: Some(&win.virtual_lines),
            list_rows: Some(&win.list_rows),
        }
    }

    /// Diff filler rows before buffer row `row`.
    pub(super) fn fillers_before(&self, row: BufferRow) -> u16 {
        self.filler_before
            .and_then(|m| m.get(&row))
            .copied()
            .unwrap_or(0)
    }

    /// What buffer row `row` is in a list of texts.
    pub(super) fn list_row(&self, row: BufferRow) -> Option<ListRow> {
        self.list_rows.and_then(|m| m.get(&row)).copied()
    }

    /// Virtual lines before buffer row `row`.
    pub(super) fn virtual_before(&self, row: BufferRow) -> &'a [VirtualLine] {
        self.virtual_lines
            .and_then(|m| m.get(&row))
            .map_or(&[], Vec::as_slice)
    }
}

/// Columns of one pane row: where it starts, where its text starts and
/// where it ends.
#[derive(Clone, Copy, Debug)]
pub(super) struct RowCols {
    pub(super) start: u16,
    pub(super) text: u16,
    pub(super) end: u16,
}

/// How a window shows its virtual lines.
#[derive(Clone, Copy, Debug)]
pub(super) struct VirtualView {
    /// Display columns scrolled off to the left.
    left_col: usize,
    tabstop: usize,
    /// Whether the user wants messages as blocks, if they said.
    blocks: Option<bool>,
}

impl VirtualView {
    /// The view of a window with `options`, scrolled sideways by `left_col`.
    pub(super) fn of(options: &WindowOptions, left_col: usize) -> Self {
        Self {
            left_col,
            tabstop: usize::from(options.tabstop.max(1)),
            blocks: options.diagnostic_blocks,
        }
    }
}

/// Draws one filler row: blank, in `diff_filler_bg`, across the text
/// columns, so the gap where the other side has lines reads as a quiet band
/// and not as removed lines.
pub(super) fn render_diff_filler_row(
    grid: &mut CellGrid,
    row: u16,
    cols: RowCols,
    theme: &UiTheme,
) {
    for c in cols.start..cols.text {
        grid.set_cell_with_char(
            row,
            c,
            ' ',
            theme.gutter_fg,
            theme.bg,
            None,
            CellModifiers::NONE,
        );
    }
    for c in cols.text..cols.end {
        grid.set_cell_with_char(
            row,
            c,
            ' ',
            theme.gutter_fg,
            theme.diff.filler_bg,
            None,
            CellModifiers::NONE,
        );
    }
}

/// Draws deleted line `line` in `row`, its text shifted left by `left_col`
/// display columns (when the window scrolls sideways), tabs as `tabstop`
/// spaces and control characters made visible.
fn render_deleted_line(
    grid: &mut CellGrid,
    row: u16,
    cols: RowCols,
    line: &VirtualLine,
    (left_col, tabstop): (usize, usize),
    theme: &UiTheme,
) {
    let (fg, bg) = (theme.fg, theme.diff.delete_bg);
    for c in cols.start..cols.text {
        grid.set_cell_with_char(
            row,
            c,
            ' ',
            theme.gutter_fg,
            theme.bg,
            None,
            CellModifiers::NONE,
        );
    }
    if cols.start < cols.text {
        let sign_col = cols.text - 1;
        grid.set_cell_with_char(
            row,
            sign_col,
            DELETED_SIGN,
            theme.gutter_fg,
            theme.bg,
            None,
            CellModifiers::NONE,
        );
    }
    for c in cols.text..cols.end {
        grid.set_cell_with_char(row, c, ' ', fg, bg, None, CellModifiers::NONE);
    }
    let tabstop = tabstop.max(1);
    let mut display_col = 0usize;
    let pieces = line.text.graphemes(true).flat_map(cell_pieces);
    for (piece, is_code) in pieces {
        let is_tab = piece == TAB;
        let width = if is_tab {
            tabstop - display_col % tabstop
        } else {
            piece.width()
        };
        let start = display_col;
        display_col += width;
        if start < left_col {
            continue;
        }
        let Ok(offset) = u16::try_from(start - left_col) else {
            return;
        };
        let col = cols.text.saturating_add(offset);
        let Ok(w) = u16::try_from(width) else {
            return;
        };
        if col.saturating_add(w) > cols.end {
            return;
        }
        let symbol = if is_tab { " " } else { &piece };
        let (fg, bg) = if is_code {
            invisible_colors(theme)
        } else {
            (fg, bg)
        };
        grid.set_cell(row, col, symbol, fg, bg, None, CellModifiers::NONE);
    }
}

/// What to draw for `grapheme`, cell by cell, and whether it is the code of
/// an invisible character. A tab stays a tab.
fn cell_pieces(grapheme: &str) -> Vec<(String, bool)> {
    if grapheme == TAB {
        return vec![(TAB.into(), false)];
    }
    let shown = visible_grapheme(grapheme);
    let is_code = matches!(shown, Cow::Owned(_));
    shown
        .graphemes(true)
        .map(|piece| (piece.into(), is_code))
        .collect()
}

/// Draws virtual line `line` in `row`: a deleted line, or a line of a
/// note or of a message.
pub(super) fn render_virtual_line(
    grid: &mut CellGrid,
    row: u16,
    cols: RowCols,
    line: &VirtualLine,
    view: VirtualView,
    theme: &UiTheme,
) {
    let left_col = view.left_col;
    match line.kind {
        VirtualLineKind::Deleted => {
            render_deleted_line(grid, row, cols, line, (left_col, view.tabstop), theme);
        }
        VirtualLineKind::Note {
            indent,
            width,
            title,
            kind,
        } => {
            let note = Note {
                indent,
                width,
                title,
                kind,
            };
            render_note_line(grid, row, cols, &line.text, note, left_col, theme);
        }
        VirtualLineKind::Diagnostic {
            indent,
            lead,
            width,
            severity,
        } => {
            let skip = u16::try_from(left_col).unwrap_or(u16::MAX);
            let start = cols.text.saturating_add(indent.saturating_sub(skip));
            let ink = MessageInk::new(severity, view.blocks, theme);
            let block = ink.filled.then(|| {
                let text = start.saturating_add(lead);
                // The blank at each side of the message.
                let left = text.saturating_sub(BLOCK_PAD).max(start);
                left..text.saturating_add(width + BLOCK_PAD).min(cols.end)
            });
            render_message_line(grid, row, cols, &line.text, (start, block), ink, theme);
        }
    }
}

/// Draws one line of a plugin diagnostic's message: the gutter blank, then
/// `text` from column `start`, filled over the columns of `block`.
fn render_message_line(
    grid: &mut CellGrid,
    row: u16,
    cols: RowCols,
    text: &str,
    (start, block): (u16, Option<Range<u16>>),
    ink: MessageInk,
    theme: &UiTheme,
) {
    for c in cols.start..cols.end {
        grid.set_cell_with_char(row, c, ' ', theme.fg, theme.bg, None, CellModifiers::NONE);
    }
    let block = block.unwrap_or_default();
    for c in block.clone() {
        grid.set_cell_with_char(row, c, ' ', ink.fg, ink.bg, None, CellModifiers::NONE);
    }
    let mut col = start;
    for grapheme in sanitize_text(text).graphemes(true) {
        let Ok(w) = u16::try_from(grapheme.width()) else {
            return;
        };
        if w == 0 {
            continue;
        }
        if col.saturating_add(w) > cols.end {
            return;
        }
        let (fg, bg) = if block.contains(&col) {
            (ink.fg, ink.bg)
        } else {
            (ink.plain, theme.bg)
        };
        grid.set_cell(row, col, grapheme, fg, bg, None, CellModifiers::NONE);
        col += w;
    }
}

/// The solid line on the left edge of a note, as on a map box.
const NOTE_LINE: &str = "┃";
/// Columns from a note's left line to its text.
const NOTE_TEXT_INSET: u16 = 3;

/// Where a note line sits and which line it is.
#[derive(Clone, Copy)]
struct Note {
    indent: u16,
    width: u16,
    title: bool,
    kind: FlowNodeKind,
}

/// Draws one line of a note: the gutter blank, then, `indent` columns into
/// the text (less what the window scrolled sideways), a box styled like
/// the selected box of the map, with `text` in it.
fn render_note_line(
    grid: &mut CellGrid,
    row: u16,
    cols: RowCols,
    text: &str,
    note: Note,
    left_col: usize,
    theme: &UiTheme,
) {
    for c in cols.start..cols.end {
        grid.set_cell_with_char(row, c, ' ', theme.fg, theme.bg, None, CellModifiers::NONE);
    }
    let skip = u16::try_from(left_col).unwrap_or(u16::MAX);
    let left = cols.text.saturating_add(note.indent.saturating_sub(skip));
    let right = left.saturating_add(note.width).min(cols.end);
    // A note is no selection, which with blocks is one bright block.
    let bg = if theme.map.blocks {
        theme.map.node_bg
    } else {
        theme.map.selected_bg
    };
    for c in left..right {
        grid.set_cell_with_char(row, c, ' ', theme.fg, bg, None, CellModifiers::NONE);
    }
    if left < right {
        grid.set_cell(
            row,
            left,
            NOTE_LINE,
            kind_color(note.kind, theme),
            bg,
            None,
            CellModifiers::NONE,
        );
    }
    let (fg, mods) = if note.title {
        let own = if theme.map.blocks {
            theme.fg
        } else {
            theme.map.selected_fg
        };
        (own, CellModifiers::BOLD)
    } else {
        (theme.fg, CellModifiers::NONE)
    };
    let mut col = left.saturating_add(NOTE_TEXT_INSET);
    for grapheme in sanitize_text(text).graphemes(true) {
        let Ok(w) = u16::try_from(grapheme.width()) else {
            return;
        };
        if w == 0 {
            continue;
        }
        if col.saturating_add(w) > right {
            return;
        }
        grid.set_cell(row, col, grapheme, fg, bg, None, mods);
        col += w;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::PluginRole;

    const COLS: RowCols = RowCols {
        start: 0,
        text: 3,
        end: 12,
    };

    fn view(left_col: usize) -> VirtualView {
        let options = WindowOptions {
            tabstop: 4,
            ..WindowOptions::default()
        };
        VirtualView::of(&options, left_col)
    }

    fn draw(text: &str, left_col: usize) -> String {
        let mut grid = CellGrid::new(COLS.end, 1);
        let line = VirtualLine {
            text: text.to_owned(),
            kind: VirtualLineKind::Deleted,
        };
        render_virtual_line(
            &mut grid,
            0,
            COLS,
            &line,
            view(left_col),
            &UiTheme::default(),
        );
        grid.row_text(0)
    }

    #[test]
    fn a_virtual_line_has_a_sign_expands_tabs_and_is_cut_at_the_edge() {
        assert_eq!(draw("a\tb", 0), "  -a   b");
        assert_eq!(draw("0123456789abc", 0), "  -012345678");
        assert_eq!(draw("0123456789", 4), "  -456789");
    }

    /// A note is a box like a map node: blank gutter, its left line at the
    /// column of the code it explains, its text after the line.
    #[test]
    fn a_note_line_sits_at_the_code_column() {
        let mut grid = CellGrid::new(COLS.end, 1);
        let line = VirtualLine {
            text: "why".to_owned(),
            kind: VirtualLineKind::Note {
                indent: 2,
                width: 8,
                title: true,
                kind: FlowNodeKind::Risk,
            },
        };
        let theme = UiTheme::default();
        render_virtual_line(&mut grid, 0, COLS, &line, view(0), &theme);
        assert_eq!(grid.row_text(0), "     ┃  why");
        assert_eq!(
            grid.get(0, 5).unwrap().fg,
            theme.plugin_fg(PluginRole::Error),
            "kind's color"
        );
        assert_eq!(grid.get(0, 5).unwrap().bg, theme.map.selected_bg);
        assert_eq!(grid.get(0, 4).unwrap().bg, theme.bg);
    }

    #[test]
    fn invisible_characters_in_a_deleted_line_show_their_code() {
        assert_eq!(draw("a\u{200B}b", 3), "  -+200B>b");
        assert_eq!(draw("a\u{1b}[31mb", 4), "  -001B>[31m");
    }
}
