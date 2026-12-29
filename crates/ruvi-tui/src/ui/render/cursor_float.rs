//! The float anchored at the cursor: diagnostics, hover and the completion
//! menu, each in the shared box.

use unicode_width::UnicodeWidthStr;

use ruvi_core::editor::{CursorFloatSnapshot, FloatInk};
use ruvi_core::layout::Rect;

use super::UiTheme;
use super::pane::diagnostic_fg;
use crate::ui::block::{BAR, Block, RIGHT_PAD, TEXT_AT, draw_block, select_block_row};
use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::overlays::put_spans;
use crate::ui::responsive::wrap_text;
use crate::ui::sanitize::sanitize_text;

/// Widest text of a float, in columns.
const MAX_WIDTH: usize = 80;

/// Computed screen geometry and scroll metrics for a cursor float.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CursorFloatLayout {
    /// Outer top-left row on the terminal grid.
    pub top: u16,
    /// Outer top-left column on the terminal grid.
    pub col: u16,
    /// Outer width in terminal cells.
    pub width: u16,
    /// Outer height in terminal cells.
    pub height: u16,
    /// Inner text width in terminal cells.
    pub text_width: usize,
    /// Total number of wrapped (or raw, if selectable) display lines.
    pub total_lines: usize,
    /// Maximum visible content rows inside the float.
    pub max_lines: usize,
}

impl CursorFloatLayout {
    /// Returns `true` when the float has more display lines than visible rows.
    #[must_use]
    pub const fn overflows(&self) -> bool {
        self.total_lines > self.max_lines
    }

    /// Maximum valid `scroll_offset` that keeps the float filled without blank rows.
    #[must_use]
    pub const fn max_scroll_offset(&self) -> usize {
        self.total_lines.saturating_sub(self.max_lines)
    }

    /// Returns `true` when terminal cell `(col, row)` lies inside the float's outer box.
    #[must_use]
    pub const fn contains(&self, col: u16, row: u16) -> bool {
        col >= self.col
            && col < self.col.saturating_add(self.width)
            && row >= self.top
            && row < self.top.saturating_add(self.height)
    }
}

struct PreparedFloat<'a> {
    layout: CursorFloatLayout,
    block: Block<'a>,
    area: Rect,
    lines: Vec<(FloatInk, String)>,
}

/// Computes the rendered screen geometry and wrapped line metrics for `float`
/// anchored at `(cursor_row, cursor_col)` on a terminal of `(cols, rows)`.
#[must_use]
pub fn cursor_float_layout(
    float: &CursorFloatSnapshot,
    anchor: (u16, u16),
    term_size: (u16, u16),
) -> Option<CursorFloatLayout> {
    prepare_cursor_float(float, anchor, term_size, false).map(|prepared| prepared.layout)
}

fn prepare_cursor_float(
    float: &CursorFloatSnapshot,
    (cursor_row, cursor_col): (u16, u16),
    (cols, rows): (u16, u16),
    no_color: bool,
) -> Option<PreparedFloat<'_>> {
    if cols <= TEXT_AT + RIGHT_PAD || rows < 5 {
        return None;
    }
    let room = MAX_WIDTH.min(usize::from(cols - TEXT_AT - RIGHT_PAD));
    let lines = shown_lines(float, room, no_color);
    let mut text_width = lines
        .iter()
        .map(|(_, line)| line.width())
        .max()
        .unwrap_or(0)
        .min(room);
    // Rows between the editor text and the bottom two lines (status, command).
    let below = rows.saturating_sub(cursor_row.saturating_add(3));
    let above = cursor_row;
    // A list cut short needs room to say how much of it shows.
    if lines.len() > usize::from(below.max(above)) {
        let all = lines.len();
        text_width = text_width
            .max(count_of(all - 1, all, all).width())
            .min(room);
    }
    let block = Block {
        title: &float.title,
        ..Block::default()
    };
    let (width, wanted) = block.size(text_width, lines.len());
    let width = width.min(cols);
    let (row, height) = if wanted <= below || below >= above {
        (cursor_row + 1, wanted.min(below))
    } else {
        let h = wanted.min(above);
        (cursor_row - h, h)
    };
    let area = Rect {
        row,
        col: cursor_col.min(cols.saturating_sub(width)),
        width,
        height,
    };
    let inner = block.content(area);
    if inner.height == 0 {
        return None;
    }
    let inner_height = usize::from(inner.height);
    let cut = lines.len() > inner_height && inner_height > 1;
    let max_lines = if cut { inner_height - 1 } else { inner_height };
    let layout = CursorFloatLayout {
        top: area.row,
        col: area.col,
        width: area.width,
        height: area.height,
        text_width: usize::from(inner.width),
        total_lines: lines.len(),
        max_lines,
    };
    Some(PreparedFloat {
        layout,
        block,
        area,
        lines,
    })
}

/// Draws the float anchored at the cursor: below it when it fits there,
/// above it otherwise, and shifted left to stay on screen.
pub(super) fn render_cursor_float(
    float: &CursorFloatSnapshot,
    anchor: (u16, u16),
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let Some(prepared) =
        prepare_cursor_float(float, anchor, (grid.width(), grid.height()), theme.no_color)
    else {
        return;
    };
    let inner = draw_block(grid, prepared.area, &prepared.block, theme);
    for head in prepared.area.row..inner.row {
        put_bar(
            grid,
            (head, prepared.area.col),
            theme.float_border_fg,
            theme,
        );
    }
    put_lines(
        grid,
        (prepared.area, inner),
        &prepared.lines,
        (float.selected, float.scroll_offset),
        theme,
    );
}

/// The float's lines as they are written: wrapped to `room`, except those of
/// a menu, which keeps one row for each entry.
fn shown_lines(
    float: &CursorFloatSnapshot,
    room: usize,
    no_color: bool,
) -> Vec<(FloatInk, String)> {
    let clean = float.lines.iter().map(|(ink, line)| {
        let line = sanitize_text(line).into_owned();
        match *ink {
            // Without colors the severity is written.
            FloatInk::Diagnostic {
                severity,
                head: true,
            } if no_color => (*ink, format!("{} {line}", severity.prefix())),
            _ => (*ink, line),
        }
    });
    if float.selected.is_some() {
        return clean.collect();
    }
    clean
        .flat_map(|(ink, line)| {
            wrap_indented(&line, room)
                .into_iter()
                .map(move |part| (ink, part))
        })
        .collect()
}

/// Wraps `line` at its words, each part keeping the line's indentation.
fn wrap_indented(line: &str, room: usize) -> Vec<String> {
    if line.width() <= room {
        return vec![line.to_owned()];
    }
    let text = line.trim_start_matches(' ');
    let indent = line.len() - text.len();
    let indent = if indent * 2 < room { indent } else { 0 };
    let pad = " ".repeat(indent);
    wrap_text(text, room - indent)
        .into_iter()
        .map(|part| format!("{pad}{part}"))
        .collect()
}

/// Writes the lines that fit in `inner`, and on its last row how many of
/// them those are when some don't.
fn put_lines(
    grid: &mut CellGrid,
    (area, inner): (Rect, Rect),
    lines: &[(FloatInk, String)],
    (selected, scroll_offset): (Option<usize>, usize),
    theme: &UiTheme,
) {
    let height = usize::from(inner.height);
    let cut = lines.len() > height && height > 1;
    let visible = if cut { height - 1 } else { height };
    let start = scroll_window_start(selected, scroll_offset, lines.len(), visible);
    let shown = lines.iter().enumerate().skip(start).take(visible);
    for (row, (index, line)) in (inner.row..).zip(shown) {
        let is_selected = selected == Some(index);
        put_line(grid, (area, inner, row), line, is_selected, theme);
    }
    if cut {
        let end = (start + visible).min(lines.len());
        let room = usize::from(inner.width);
        let count = format_scroll_indicator(selected, start, end, lines.len(), room);
        let row = inner.row + inner.height - 1;
        put_bar(grid, (row, area.col), theme.float_border_fg, theme);
        let at = room.saturating_sub(count.width());
        let col = inner.col + u16::try_from(at).unwrap_or(0);
        let span = [(count, theme.gutter_fg, CellModifiers::NONE)];
        put_spans(grid, row, col, &span, room, theme.block_bg());
    }
}

/// Says which lines of how many show, from the index `start` to `end`.
fn count_of(start: usize, end: usize, all: usize) -> String {
    format!("{}\u{2013}{end} of {all}", start + 1)
}

/// Formats the bottom overflow indicator, appending a compact scroll key hint
/// for non-selectable floats when `room` permits.
fn format_scroll_indicator(
    selected: Option<usize>,
    start: usize,
    end: usize,
    all: usize,
    room: usize,
) -> String {
    let base = count_of(start, end, all);
    if selected.is_none() {
        let with_hint = format!("{base} · C-d/C-u");
        if with_hint.width() <= room {
            return with_hint;
        }
    }
    base
}

/// Writes one row of the float, with the bar its ink gives it.
fn put_line(
    grid: &mut CellGrid,
    (area, inner, row): (Rect, Rect, u16),
    (ink, line): &(FloatInk, String),
    selected: bool,
    theme: &UiTheme,
) {
    let (mut fg, mut bg) = (theme.float_fg, theme.block_bg());
    let mut modifiers = CellModifiers::NONE;
    let mut bar = Some(theme.float_border_fg);
    match *ink {
        FloatInk::Plain => {}
        FloatInk::Gap => bar = None,
        FloatInk::Diagnostic { severity, head } => {
            bar = Some(diagnostic_fg(severity, theme));
            if head {
                fg = diagnostic_fg(severity, theme);
                modifiers = CellModifiers::BOLD;
            }
        }
        FloatInk::Added => bg = theme.diff.add_bg,
        FloatInk::Removed => bg = theme.diff.delete_bg,
    }
    if selected {
        bg = select_block_row(grid, row, area, theme);
        modifiers = CellModifiers::BOLD | CellModifiers::MARKED;
    } else {
        match bar {
            Some(bar) => put_bar(grid, (row, area.col), bar, theme),
            None => grid.set_cell(row, area.col, " ", fg, bg, None, CellModifiers::NONE),
        }
        for col in inner.col..inner.col + inner.width {
            grid.set_cell(row, col, " ", fg, bg, None, CellModifiers::NONE);
        }
    }
    let span = [(line.clone(), fg, modifiers)];
    let room = usize::from(inner.width);
    put_spans(grid, row, inner.col, &span, room, bg);
}

fn put_bar(grid: &mut CellGrid, (row, col): (u16, u16), fg: Color, theme: &UiTheme) {
    grid.set_cell(
        row,
        col,
        BAR,
        fg,
        theme.block_bg(),
        None,
        CellModifiers::NONE,
    );
}

/// Computes the first visible row index for the cursor float viewport.
///
/// For selectable floats, keeps `selected` inside the `max_lines` window; for
/// non-selectable floats, uses `scroll_offset` clamped to `total.saturating_sub(max_lines)`.
fn scroll_window_start(
    selected: Option<usize>,
    scroll_offset: usize,
    total: usize,
    max_lines: usize,
) -> usize {
    let max_start = total.saturating_sub(max_lines);
    match selected {
        Some(sel) => sel
            .saturating_add(1)
            .saturating_sub(max_lines)
            .min(max_start),
        None => scroll_offset.min(max_start),
    }
}

#[cfg(test)]
#[path = "cursor_float_tests.rs"]
mod tests;
