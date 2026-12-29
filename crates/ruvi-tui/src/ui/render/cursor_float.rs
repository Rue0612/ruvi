//! The float anchored at the cursor: diagnostics, hover and the completion menu.

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use ruvi_core::editor::{CursorFloatSnapshot, FloatInk};

use super::UiTheme;
use super::draw_rounded_box;
use super::pane::diagnostic_fg;
use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::sanitize::sanitize_text;
use crate::ui::selection::{SELECTION_MARKER_WIDTH, draw_selection_marker};

/// Marks selectable completion rows cut to fit inside the float width.
const ELLIPSIS: &str = "…";

/// Computed screen geometry and scroll metrics for a cursor float.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CursorFloatLayout {
    /// Outer top-left row on the terminal grid.
    pub top: u16,
    /// Outer top-left column on the terminal grid.
    pub col: u16,
    /// Outer width in terminal cells (including borders).
    pub width: u16,
    /// Outer height in terminal cells (including borders).
    pub height: u16,
    /// Inner text width in terminal cells.
    pub text_width: usize,
    /// Total number of wrapped (or raw, if selectable) display lines.
    pub total_lines: usize,
    /// Maximum visible content rows inside the float (`height - 2`).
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

/// Computes the rendered screen geometry and wrapped line metrics for `float`
/// anchored at `(cursor_row, cursor_col)` on a terminal of `(cols, rows)`.
#[must_use]
pub fn cursor_float_layout(
    float: &CursorFloatSnapshot,
    anchor: (u16, u16),
    term_size: (u16, u16),
) -> Option<CursorFloatLayout> {
    prepare_cursor_float(float, anchor, term_size).map(|(layout, _)| layout)
}

fn prepare_cursor_float(
    float: &CursorFloatSnapshot,
    (cursor_row, cursor_col): (u16, u16),
    (cols, rows): (u16, u16),
) -> Option<(CursorFloatLayout, Vec<(FloatInk, String)>)> {
    const MAX_WIDTH: usize = 80;
    if cols < 5 || rows < 5 {
        return None;
    }
    let selectable = float.selected.is_some();
    let marker_w = if selectable {
        SELECTION_MARKER_WIDTH
    } else {
        0
    };
    let sanitized: Vec<(FloatInk, String)> = float
        .lines
        .iter()
        .map(|(ink, l)| (*ink, sanitize_text(l).into_owned()))
        .collect();
    let max_text_width = MAX_WIDTH.min(usize::from(cols).saturating_sub(2));
    let text_width = sanitized
        .iter()
        .map(|(_, l)| UnicodeWidthStr::width(l.as_str()).saturating_add(marker_w))
        .chain(std::iter::once(
            UnicodeWidthStr::width(float.title.as_str()) + 2,
        ))
        .max()
        .unwrap_or(0)
        .min(max_text_width);
    let display_lines: Vec<(FloatInk, String)> = if selectable {
        sanitized
    } else {
        sanitized
            .into_iter()
            .flat_map(|(ink, line)| {
                wrap_line(&line, text_width)
                    .into_iter()
                    .map(move |segment| (ink, segment))
            })
            .collect()
    };
    let width = u16::try_from(text_width + 2).unwrap_or(cols);
    // Rows between the editor text and the bottom two lines (status, command).
    let below = rows.saturating_sub(cursor_row.saturating_add(3));
    let above = cursor_row;
    let wanted = u16::try_from(display_lines.len() + 2).unwrap_or(u16::MAX);
    let (top, height) = if wanted <= below || below >= above {
        (cursor_row + 1, wanted.min(below))
    } else {
        let h = wanted.min(above);
        (cursor_row - h, h)
    };
    if height < 3 {
        return None;
    }
    let col = cursor_col.min(cols.saturating_sub(width));
    let max_lines = usize::from(height - 2);
    let total_lines = display_lines.len();
    let layout = CursorFloatLayout {
        top,
        col,
        width,
        height,
        text_width,
        total_lines,
        max_lines,
    };
    Some((layout, display_lines))
}

/// Draws the float anchored at the cursor: below it when it fits there,
/// above it otherwise, and shifted left to stay on screen.
pub(super) fn render_cursor_float(
    float: &CursorFloatSnapshot,
    anchor: (u16, u16),
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let Some((layout, display_lines)) =
        prepare_cursor_float(float, anchor, (grid.width(), grid.height()))
    else {
        return;
    };
    let selectable = float.selected.is_some();
    draw_rounded_box(
        grid,
        layout.top,
        layout.col,
        layout.width,
        layout.height,
        Some(&float.title),
        theme.float_border_fg,
        theme.float_bg,
    );
    let window_start = scroll_window_start(
        float.selected,
        float.scroll_offset,
        layout.total_lines,
        layout.max_lines,
    );
    for (row_idx, (ink, line)) in display_lines
        .iter()
        .skip(window_start)
        .take(layout.max_lines)
        .enumerate()
    {
        let r = layout
            .top
            .saturating_add(1)
            .saturating_add(u16::try_from(row_idx).unwrap_or(0));
        let item_idx = window_start.saturating_add(row_idx);
        draw_float_line(
            grid,
            (r, layout.col.saturating_add(1)),
            layout.text_width,
            line,
            (*ink, selectable, float.selected == Some(item_idx)),
            theme,
        );
    }
    if layout.overflows() {
        let inner_width = usize::from(layout.width.saturating_sub(2));
        let indicator = format_scroll_indicator(
            float.selected,
            window_start,
            layout.max_lines,
            layout.total_lines,
            inner_width,
        );
        let bottom = layout.top.saturating_add(layout.height - 1);
        draw_scroll_indicator(grid, bottom, layout.col, layout.width, &indicator, theme);
    }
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

/// Formats a compact overflow position label for the bottom border.
///
/// For non-selectable floats, includes a compact scroll key hint when width
/// permits and falls back to `start-end/total` on narrow floats.
fn format_scroll_indicator(
    selected: Option<usize>,
    window_start: usize,
    max_lines: usize,
    total: usize,
    inner_width: usize,
) -> String {
    if let Some(sel) = selected
        && sel < total
    {
        return format!("{}/{total}", sel + 1);
    }
    let start = window_start + 1;
    let end = window_start.saturating_add(max_lines).min(total);
    let range = format!("{start}-{end}/{total}");
    if selected.is_none() {
        let with_hint = format!("{range} · C-d/C-u");
        if UnicodeWidthStr::width(with_hint.as_str()).saturating_add(2) <= inner_width {
            return with_hint;
        }
    }
    range
}

/// Draws a right-aligned scroll position indicator on the float's bottom border
/// when it fits inside the horizontal border segment.
fn draw_scroll_indicator(
    grid: &mut CellGrid,
    bottom: u16,
    col: u16,
    width: u16,
    indicator: &str,
    theme: &UiTheme,
) {
    if bottom >= grid.height() || width < 4 {
        return;
    }
    let label = format!(" {indicator} ");
    let label_w = UnicodeWidthStr::width(label.as_str());
    if label_w == 0 || label_w > usize::from(width.saturating_sub(2)) {
        return;
    }
    let right = col.saturating_add(width - 1);
    let Some(label_w_u16) = u16::try_from(label_w).ok() else {
        return;
    };
    let mut cur_col = right.saturating_sub(label_w_u16);
    if cur_col <= col {
        return;
    }
    for ch in label.chars() {
        if cur_col >= right || cur_col >= grid.width() {
            break;
        }
        grid.set_cell_with_char(
            bottom,
            cur_col,
            ch,
            theme.float_border_fg,
            theme.float_bg,
            None,
            CellModifiers::NONE,
        );
        cur_col = cur_col.saturating_add(1);
    }
}

/// Wraps `line` on grapheme boundaries so each segment fits within `max_width`
/// terminal cells, preserving empty lines.
fn wrap_line(line: &str, max_width: usize) -> Vec<String> {
    if line.is_empty() || max_width == 0 {
        return vec![line.to_owned()];
    }
    let mut out = Vec::new();
    let mut current = String::new();
    let mut cur_w = 0usize;
    for g in line.graphemes(true) {
        let gw = UnicodeWidthStr::width(g);
        if gw == 0 {
            continue;
        }
        if cur_w > 0 && cur_w.saturating_add(gw) > max_width {
            out.push(std::mem::take(&mut current));
            cur_w = 0;
        }
        current.push_str(g);
        cur_w = cur_w.saturating_add(gw);
    }
    if !current.is_empty() || out.is_empty() {
        out.push(current);
    }
    out
}

/// Paints a single row inside the cursor float, including its selection marker
/// gutter when the float is selectable and a trailing ellipsis when truncated.
fn draw_float_line(
    grid: &mut CellGrid,
    (r, start_col): (u16, u16),
    text_width: usize,
    line: &str,
    (ink, selectable, is_selected): (FloatInk, bool, bool),
    theme: &UiTheme,
) {
    let (fg, bg) = match ink {
        _ if is_selected => (theme.float_fg, theme.dialog_selected_bg),
        FloatInk::Plain => (theme.float_fg, theme.float_bg),
        FloatInk::Severity(severity) => (diagnostic_fg(severity, theme), theme.float_bg),
        FloatInk::Added => (theme.float_fg, theme.diff.add_bg),
        FloatInk::Removed => (theme.float_fg, theme.diff.delete_bg),
    };
    if bg != theme.float_bg {
        fill_row(grid, r, start_col, text_width, bg);
    }
    let marker_end = if selectable {
        draw_selection_marker(grid, r, start_col, text_width, is_selected, bg, theme)
    } else {
        0
    };
    let mods = if is_selected {
        CellModifiers::BOLD
    } else {
        CellModifiers::NONE
    };
    let avail = text_width.saturating_sub(marker_end);
    let total_w: usize = line.graphemes(true).map(UnicodeWidthStr::width).sum();
    let truncated = total_w > avail;
    let limit = if truncated {
        text_width.saturating_sub(1)
    } else {
        text_width
    };
    let mut offset = marker_end;
    for g in line.graphemes(true) {
        let gw = UnicodeWidthStr::width(g);
        if gw == 0 {
            continue;
        }
        if offset.saturating_add(gw) > limit {
            break;
        }
        let c = start_col.saturating_add(u16::try_from(offset).unwrap_or(u16::MAX));
        grid.set_cell(r, c, g, fg, bg, None, mods);
        if gw == 2 {
            grid.set_continuation(r, c.saturating_add(1), fg, bg, None, mods);
        }
        offset += gw;
    }
    if truncated && avail > 0 && offset >= marker_end && offset < text_width {
        let c = start_col.saturating_add(u16::try_from(offset).unwrap_or(u16::MAX));
        grid.set_cell(r, c, ELLIPSIS, fg, bg, None, mods);
    }
}

/// Paints `width` cells of row `r` from column `col` with `bg`.
fn fill_row(grid: &mut CellGrid, r: u16, col: u16, width: usize, bg: Color) {
    for offset in 0..width {
        let c = col.saturating_add(u16::try_from(offset).unwrap_or(u16::MAX));
        grid.set_cell(r, c, " ", bg, bg, None, CellModifiers::NONE);
    }
}

#[cfg(test)]
#[path = "cursor_float_tests.rs"]
mod tests;
