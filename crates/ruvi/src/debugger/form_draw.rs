//! Draws the breakpoint form.

use ruvi_core::layout::Rect;
use ruvi_tui::ui::docked_input::{DockedInputView, render_input_box};
use ruvi_tui::ui::{
    CellGrid, CellModifiers, Color, CursorShape, UiTheme, draw_block, put_spans,
    render_compact_fallback,
};

use super::{FIELD_STEP, FIELDS, Open, area, block};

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
const HINTS_SMALL: &str = "Enter save · Esc cancel";

/// Column of the fields, after their names.
const FIELD_COL: u16 = 17;
/// Space inside a field, before its text.
const FIELD_PAD: u16 = 1;
/// Rows under the fields.
const ERROR_ROW: u16 = 5;
const WARNING_ROW: u16 = 6;

/// Draws the field of a window at `area`, and says where its cursor is.
pub(in crate::debugger) fn draw_field(
    view: &DockedInputView<'_>,
    area: Rect,
    grid: &mut CellGrid,
    theme: &UiTheme,
) -> Option<(u16, u16)> {
    let bg = theme.float_bg;
    for col in area.col..area.col + area.width {
        let fg = theme.float_fg;
        grid.set_cell_with_char(area.row, col, ' ', fg, bg, None, CellModifiers::NONE);
    }
    let text = Rect {
        col: area.col + FIELD_PAD,
        width: area.width.saturating_sub(2 * FIELD_PAD),
        ..area
    };
    render_input_box(view, text, bg, grid, theme)
}

pub(super) fn draw(open: &Open, grid: &mut CellGrid, theme: &UiTheme) {
    let block = block(&open.title);
    let Some(area) = area(&block, (grid.width(), grid.height())) else {
        return render_compact_fallback(grid, &open.title, HINTS_SMALL, theme);
    };
    grid.dim();
    let inner = draw_block(grid, area, &block, theme);
    let line = |grid: &mut CellGrid, row: u16, text: &str, fg: Color, bold: bool| {
        let style = if bold {
            CellModifiers::BOLD
        } else {
            CellModifiers::NONE
        };
        let spans = [(text.to_owned(), fg, style)];
        let (row, bg) = (inner.row + row, theme.block_bg());
        put_spans(grid, row, inner.col, &spans, inner.width.into(), bg);
    };
    let mut cursor = None;
    let rows = (0..).step_by(FIELD_STEP.into());
    for (i, ((label, placeholder), row)) in LABELS.into_iter().zip(rows).enumerate() {
        let current = i == open.current;
        let fg = if current {
            theme.float_border_fg
        } else {
            theme.gutter_fg
        };
        line(grid, row, label, fg, current);
        let view = DockedInputView {
            prompt: "",
            placeholder,
            input: &open.fields[i],
            focused: current,
            notes: &[],
        };
        let field = Rect {
            row: inner.row + row,
            col: inner.col + FIELD_COL,
            width: inner.width - FIELD_COL,
            height: 1,
        };
        cursor = draw_field(&view, field, grid, theme).or(cursor);
    }
    if let Some(error) = open.error {
        line(grid, ERROR_ROW, error, theme.diagnostic_error_fg, false);
    }
    line(grid, WARNING_ROW, WARNING, theme.diagnostic_warn_fg, false);
    for (row, text) in (WARNING_ROW + 1..).zip(SOURCE) {
        line(grid, row, text, theme.gutter_fg, false);
    }
    grid.set_cursor(cursor, CursorShape::Bar);
}
