//! Draws the breakpoint form.

use ruvi_core::layout::Rect;
use ruvi_tui::ui::docked_input::{DockedInputView, render_input_box};
use ruvi_tui::ui::{
    CellGrid, CellModifiers, Color, CursorShape, UiTheme, draw_rounded_box, render_compact_fallback,
};

use super::{FIELD_STEP, FIELDS, FIRST_FIELD, Open, area};
use crate::features::file_tree::write_sanitized_graphemes;

/// Name of each field, and what it shows while empty.
const LABELS: [(&str, &str); FIELDS] = [
    ("Stop only when", "(always)"),
    ("Stop after hits", "(every time)"),
    ("Print, no stop", "(nothing)   {name} prints a value"),
];
const WARNING: &str = "This runs as code each time the line is reached.";
const SOURCE: [&str; 2] = [
    "Only what you type here is used. Ruvi never reads one from",
    "the project, a plugin or an agent.",
];
const HINTS: &str = "Tab next field · Enter save · Esc cancel";
const HINTS_SMALL: &str = "Enter save · Esc cancel";

/// Columns from the window's edge to the names and to the fields.
const LABEL_COL: u16 = 2;
const FIELD_COL: u16 = 19;
/// Space inside a field, before its text.
const FIELD_PAD: u16 = 1;
/// Rows of the window under the fields.
const ERROR_ROW: u16 = 7;
const WARNING_ROW: u16 = 8;
const HINTS_ROW: u16 = 12;

pub(super) fn draw(open: &Open, grid: &mut CellGrid, theme: &UiTheme) {
    let Some(area) = area((grid.width(), grid.height())) else {
        return render_compact_fallback(grid, &open.title, HINTS_SMALL, theme);
    };
    draw_rounded_box(
        grid,
        area.row,
        area.col,
        area.width,
        area.height,
        Some(&open.title),
        theme.float_border_fg,
        theme.float_bg,
    );
    let line = |grid: &mut CellGrid, row: u16, text: &str, fg: Color, bold: bool| {
        let style = if bold {
            CellModifiers::BOLD
        } else {
            CellModifiers::NONE
        };
        let cols = usize::from(area.width - 2 * LABEL_COL);
        let at = (area.row + row, area.col + LABEL_COL);
        write_sanitized_graphemes(grid, at.0, at.1, 0, cols, text, fg, theme.float_bg, style);
    };
    let mut cursor = None;
    let rows = (FIRST_FIELD..).step_by(FIELD_STEP.into());
    for (i, ((label, placeholder), row)) in LABELS.into_iter().zip(rows).enumerate() {
        let current = i == open.current;
        let fg = if current {
            theme.float_border_fg
        } else {
            theme.gutter_fg
        };
        line(grid, row, label, fg, current);
        let back = Rect {
            row: area.row + row,
            col: area.col + FIELD_COL,
            width: area.width - FIELD_COL - LABEL_COL,
            height: 1,
        };
        for col in back.col..back.col + back.width {
            let bg = theme.cursorline_bg;
            grid.set_cell_with_char(back.row, col, ' ', fg, bg, None, CellModifiers::NONE);
        }
        let view = DockedInputView {
            prompt: "",
            placeholder,
            input: &open.fields[i],
            focused: current,
            notes: &[],
        };
        let text = Rect {
            col: back.col + FIELD_PAD,
            width: back.width - 2 * FIELD_PAD,
            ..back
        };
        cursor = render_input_box(&view, text, theme.cursorline_bg, grid, theme).or(cursor);
    }
    if let Some(error) = open.error {
        line(grid, ERROR_ROW, error, theme.diagnostic_error_fg, false);
    }
    line(grid, WARNING_ROW, WARNING, theme.diagnostic_warn_fg, false);
    for (row, text) in (WARNING_ROW + 1..).zip(SOURCE) {
        line(grid, row, text, theme.gutter_fg, false);
    }
    line(grid, HINTS_ROW, HINTS, theme.gutter_fg, false);
    grid.set_cursor(cursor, CursorShape::Bar);
}
