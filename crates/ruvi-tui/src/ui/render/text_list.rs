//! The headings and titles of a review that shows a list of texts and not a
//! change (decision 0118). A heading is a line of the file, drawn as a rule
//! with the user's answer at its end:
//!
//! ```text
//! ──── Note 1 of 2 ─────────────── ✓ kept ──
//!    2 The title of the note
//! ```

use ruvi_core::editor::ListRow;
use ruvi_core::review::HunkDecision;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::UiTheme;
use super::virtual_rows::RowCols;
use crate::ui::PluginRole;
use crate::ui::grid::{CellGrid, CellModifiers, Color};

/// What a rule is made of.
const RULE: &str = "─";
/// Columns of rule after the answer.
const RULE_AFTER: u16 = 2;
/// Fewest columns of rule between a heading and its answer. With less room
/// the answer is left out, not the heading.
const MIN_RULE: u16 = 1;

/// The answer to a text, in words, with its mark and color.
fn answer(decision: HunkDecision, theme: &UiTheme) -> (&'static str, Color) {
    match decision {
        HunkDecision::Accepted => ("✓ kept", theme.plugin_fg(PluginRole::Ok)),
        HunkDecision::Rejected => ("✗ left out", theme.plugin_fg(PluginRole::Error)),
        HunkDecision::Pending => ("not kept yet", theme.plugin_fg(PluginRole::Muted)),
    }
}

/// Draws what `list_row` adds to screen row `row`, whose text is there
/// already. `wrapped` is a row that continues the line above it.
pub(super) fn render_list_row(
    grid: &mut CellGrid,
    row: u16,
    cols: RowCols,
    list_row: ListRow,
    wrapped: bool,
    theme: &UiTheme,
) {
    embolden(grid, row, cols);
    if let ListRow::Heading(decision) = list_row
        && !wrapped
    {
        render_rule(grid, row, cols, decision, theme);
    }
}

/// Makes the text of `row` bold.
fn embolden(grid: &mut CellGrid, row: u16, cols: RowCols) {
    let first = usize::from(row) * usize::from(grid.width()) + usize::from(cols.text);
    let count = usize::from(cols.end.saturating_sub(cols.text));
    for cell in grid.cells.iter_mut().skip(first).take(count) {
        cell.modifiers.insert(CellModifiers::BOLD);
    }
}

/// Writes `symbol` over a cell. The line of the cursor keeps its background.
fn put(grid: &mut CellGrid, (row, col): (u16, u16), symbol: &str, fg: Color, bg: Color) {
    let bg = grid.get(row, col).map_or(bg, |cell| cell.bg);
    grid.set_cell(row, col, symbol, fg, bg, None, CellModifiers::NONE);
}

/// The first column after the text of `row`.
fn text_end(grid: &CellGrid, row: u16, cols: RowCols) -> u16 {
    let blank = |col: &u16| {
        grid.get(row, *col)
            .is_none_or(|cell| grid.resolve_grapheme(&cell.grapheme) == " ")
    };
    let last = (cols.text..cols.end).rev().find(|col| !blank(col));
    last.map_or(cols.text, |col| col + 1)
}

fn render_rule(
    grid: &mut CellGrid,
    row: u16,
    cols: RowCols,
    decision: Option<HunkDecision>,
    theme: &UiTheme,
) {
    let muted = theme.plugin_fg(PluginRole::Muted);
    let gap = cols.text.saturating_sub(1).max(cols.start);
    let from = text_end(grid, row, cols).saturating_add(1);
    for col in (cols.start..gap).chain(from..cols.end) {
        put(grid, (row, col), RULE, muted, theme.bg);
    }
    if gap < cols.text {
        put(grid, (row, gap), " ", muted, theme.bg);
    }
    let Some((words, fg)) = decision.map(|decision| answer(decision, theme)) else {
        return;
    };
    let width = u16::try_from(words.width()).unwrap_or(u16::MAX);
    let Some(start) = cols.end.checked_sub(RULE_AFTER + 1 + width) else {
        return;
    };
    // A blank stands on each side of the words.
    if start < from.saturating_add(MIN_RULE + 1) {
        return;
    }
    put(grid, (row, start - 1), " ", fg, theme.bg);
    let mut col = start;
    for grapheme in words.graphemes(true) {
        put(grid, (row, col), grapheme, fg, theme.bg);
        col += u16::try_from(grapheme.width()).unwrap_or(0);
    }
    put(grid, (row, col), " ", fg, theme.bg);
}

#[cfg(test)]
mod tests {
    use super::*;

    const COLS: RowCols = RowCols {
        start: 0,
        text: 5,
        end: 40,
    };

    fn draw(end: u16, list_row: ListRow, text: &str) -> CellGrid {
        let theme = UiTheme::default();
        let mut grid = CellGrid::new(end, 1);
        for (col, ch) in (COLS.text..end).zip(text.chars()) {
            grid.set_cell_with_char(0, col, ch, theme.fg, theme.bg, None, CellModifiers::NONE);
        }
        let cols = RowCols { end, ..COLS };
        render_list_row(&mut grid, 0, cols, list_row, false, &theme);
        grid
    }

    /// The answer is in words, with a mark and not only a color.
    #[test]
    fn a_heading_is_a_rule_with_the_answer_at_its_end() {
        let row = |decision| draw(COLS.end, ListRow::Heading(decision), "Note 1 of 2").row_text(0);
        assert_eq!(
            row(Some(HunkDecision::Accepted)),
            format!("──── Note 1 of 2 {} ✓ kept ──", "─".repeat(13))
        );
        assert!(row(Some(HunkDecision::Pending)).ends_with("─ not kept yet ──"));
        assert!(row(Some(HunkDecision::Rejected)).ends_with("─ ✗ left out ──"));
        assert!(row(None).ends_with("────────"), "nothing to answer");
    }

    #[test]
    fn a_narrow_window_leaves_out_the_answer_and_not_the_heading() {
        let heading = ListRow::Heading(Some(HunkDecision::Pending));
        let grid = draw(24, heading, "Note 1 of 2");
        assert_eq!(grid.row_text(0), "──── Note 1 of 2 ───────");
    }

    #[test]
    fn a_title_is_bold_and_nothing_else() {
        let grid = draw(COLS.end, ListRow::Title, "Limits");
        assert_eq!(grid.row_text(0), "     Limits");
        let title = grid.get(0, COLS.text).unwrap();
        assert!(title.modifiers.contains(CellModifiers::BOLD));
    }
}
