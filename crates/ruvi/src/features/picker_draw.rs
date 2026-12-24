//! Terminal drawing of the picker.

use ruvi_tui::ui::{
    CellGrid, CellModifiers, Color, CursorShape, UiTheme, draw_rounded_box, draw_selection_marker,
};

use super::super::file_tree::{display_width, write_sanitized_graphemes};
use super::Picker;
use super::source::{PickerSource, Role, Row};

/// Columns of a row's label, as wide as the longest one and a gap.
const LABEL_COLS: usize = 14;
/// Blank columns between a row's text and what sits at its right.
const RIGHT_GAP: usize = 2;

/// One line of the float that is being written.
struct Line<'g> {
    grid: &'g mut CellGrid,
    row: u16,
    base_col: u16,
    bg: Color,
}

impl Line<'_> {
    /// Writes `text` from the column `from`, cut at `to`; returns the column
    /// after it.
    fn put(&mut self, from: usize, to: usize, text: &str, fg: Color, bold: bool) -> usize {
        let modifiers = if bold {
            CellModifiers::BOLD
        } else {
            CellModifiers::NONE
        };
        write_sanitized_graphemes(
            self.grid,
            self.row,
            self.base_col,
            from,
            to,
            text,
            fg,
            self.bg,
            modifiers,
        )
    }

    fn row(&mut self, row: &Row<'_>, theme: &UiTheme, cols: usize, selected: bool) {
        let style = |role: Role| match role {
            Role::Text => (theme.float_fg, selected),
            Role::Muted => (theme.gutter_fg, false),
            Role::Match => (theme.statusline_mode_bg, true),
            Role::Icon(kind) => (theme.file_icons.get(kind), false),
        };
        let right_at = row
            .right
            .as_ref()
            .map(|s| cols.saturating_sub(display_width(&s.text)));
        let limit = right_at.map_or(cols, |at| at.saturating_sub(RIGHT_GAP));
        let mut off = 0;
        if let Some(label) = &row.label {
            let (fg, bold) = style(label.role);
            self.put(0, cols, &label.text, fg, bold);
            off = LABEL_COLS;
        }
        for span in &row.spans {
            let (fg, bold) = style(span.role);
            let next = self.put(off, limit, &span.text, fg, bold);
            // Nothing of it fit: what follows must not fill the gap.
            if next == off && display_width(&span.text) > 0 {
                break;
            }
            off = next;
        }
        if let (Some(right), Some(at)) = (&row.right, right_at) {
            let (fg, bold) = style(right.role);
            self.put(at, cols, &right.text, fg, bold);
        }
    }
}

fn geometry(cols: u16, rows: u16) -> (u16, u16, u16, u16) {
    let width = (u32::from(cols) * 80 / 100)
        .clamp(20, 120)
        .min(u32::from(cols)) as u16;
    let height = (u32::from(rows) * 80 / 100)
        .clamp(6, 40)
        .min(u32::from(rows)) as u16;
    (
        rows.saturating_sub(height) / 2,
        cols.saturating_sub(width) / 2,
        width,
        height,
    )
}

impl Picker {
    /// Draws the picker into `grid`.
    pub fn render_into_grid(&self, grid: &mut CellGrid, theme: &UiTheme) {
        let Some(source) = self.source.as_deref() else {
            return;
        };
        let (cols, rows) = (grid.width(), grid.height());
        if cols < 8 || rows < 4 {
            return;
        }
        let (top, left, width, height) = geometry(cols, rows);
        draw_rounded_box(
            grid,
            top,
            left,
            width,
            height,
            Some(source.title()),
            theme.float_border_fg,
            theme.float_bg,
        );
        let inner_cols = usize::from(width.saturating_sub(2));
        let inner_rows = usize::from(height.saturating_sub(2));
        if inner_cols == 0 || inner_rows < 2 {
            return;
        }
        let input = Line {
            grid: &mut *grid,
            row: top + 1,
            base_col: left + 1,
            bg: theme.float_bg,
        };
        self.draw_input(input, source, theme, inner_cols);
        self.draw_list(
            grid,
            source,
            theme,
            (top + 2, left + 1),
            (inner_cols, inner_rows - 1),
        );
    }

    /// `> query` with the match count on the right, and the cursor.
    fn draw_input(
        &self,
        mut line: Line<'_>,
        source: &dyn PickerSource,
        theme: &UiTheme,
        cols: usize,
    ) {
        let after_prompt = line.put(0, cols, "> ", theme.float_title_fg, true);
        let query_end = line.put(after_prompt, cols, &self.query, theme.float_fg, false);
        let count = source.count();
        let count_w = display_width(&count);
        if cols > query_end + count_w + 1 {
            line.put(cols - count_w, cols, &count, theme.gutter_fg, false);
        }
        let cursor = u16::try_from(query_end.min(cols.saturating_sub(1))).unwrap_or(0);
        line.grid
            .set_cursor(Some((line.row, line.base_col + cursor)), CursorShape::Bar);
    }

    fn draw_list(
        &self,
        grid: &mut CellGrid,
        source: &dyn PickerSource,
        theme: &UiTheme,
        (top, base_col): (u16, u16),
        (cols, rows): (usize, usize),
    ) {
        let scroll = self.scroll_for(rows);
        let visible = source.rows(scroll..scroll + rows, &self.query);
        for (vis, row) in visible.iter().enumerate() {
            let y = top.saturating_add(u16::try_from(vis).unwrap_or(0));
            let selected = scroll + vis == self.selected;
            let bg = if selected {
                theme.cursorline_bg
            } else {
                theme.float_bg
            };
            for off in 0..cols {
                let c = base_col.saturating_add(u16::try_from(off).unwrap_or(u16::MAX));
                grid.set_cell_with_char(y, c, ' ', theme.float_fg, bg, None, CellModifiers::NONE);
            }
            let marker_w = draw_selection_marker(grid, y, base_col, cols, selected, bg, theme);
            let mut line = Line {
                grid: &mut *grid,
                row: y,
                base_col: base_col.saturating_add(u16::try_from(marker_w).unwrap_or(0)),
                bg,
            };
            line.row(row, theme, cols.saturating_sub(marker_w), selected);
        }
    }
}
