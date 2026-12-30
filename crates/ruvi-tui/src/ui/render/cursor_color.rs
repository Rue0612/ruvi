//! The color of the terminal's cursor, and the letter under it.

use super::contrast::{LEAST_CONTRAST, contrast};
use super::{CellGrid, Color, CursorShape, UiTheme};

impl UiTheme {
    /// Gives the cursor of a finished frame the theme's color. Call it last,
    /// once the cursor is where it stays.
    pub fn color_cursor(&self, grid: &mut CellGrid) {
        let Some(cursor) = self.cursor_bg.filter(|_| !self.no_color) else {
            return;
        };
        grid.set_cursor_color(Some(cursor));
        if grid.cursor_shape() == CursorShape::Block
            && let Some((row, col)) = grid.cursor_pos()
        {
            self.make_letter_read(cursor, grid, row, col);
        }
    }

    /// Terminals draw the letter under a block cursor in the background color
    /// of its cell. When that doesn't read on `cursor`, the cell gets a color
    /// of the theme that does.
    fn make_letter_read(&self, cursor: Color, grid: &mut CellGrid, row: u16, col: u16) {
        let Some(cell) = grid.get(row, col).cloned() else {
            return;
        };
        if contrast(cell.bg, cursor).is_none_or(|found| found >= LEAST_CONTRAST) {
            return;
        }
        let bg = self.text_on(cursor, LEAST_CONTRAST);
        // Some terminals drop the cursor's color when a cell's own two are close.
        let fg = self.letter_on(cell.fg, bg);
        let (underline, mods) = (cell.underline_color, cell.modifiers);
        let wide = grid.get(row, col + 1).is_some_and(|c| c.is_continuation);
        let text = grid.resolve_grapheme(&cell.grapheme).to_owned();
        grid.set_cell(row, col, &text, fg, bg, underline, mods);
        if wide {
            grid.set_continuation(row, col + 1, fg, bg, underline, mods);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::grid::CellModifiers;

    const WHITE: Color = Color::Rgb(255, 255, 255);
    const CREAM: Color = Color::Rgb(241, 237, 226);
    const GRAY: Color = Color::Rgb(48, 48, 48);

    fn theme() -> UiTheme {
        UiTheme {
            cursor_bg: Some(WHITE),
            ..UiTheme::default()
        }
    }

    /// `界` on `bg`, with the cursor on it.
    fn drawn(theme: &UiTheme, bg: Color, shape: CursorShape) -> CellGrid {
        let mut grid = CellGrid::new(4, 1);
        let bold = CellModifiers::BOLD;
        grid.set_cell(0, 1, "界", GRAY, bg, None, bold);
        grid.set_continuation(0, 2, GRAY, bg, None, bold);
        grid.set_cursor(Some((0, 1)), shape);
        theme.color_cursor(&mut grid);
        grid
    }

    #[test]
    fn a_bright_cell_under_a_bright_cursor_gets_dark() {
        let theme = theme();
        let grid = drawn(&theme, CREAM, CursorShape::Block);
        assert_eq!(grid.cursor_color(), Some(WHITE));
        for col in [1, 2] {
            let cell = grid.get(0, col).unwrap();
            assert!(contrast(cell.bg, WHITE).unwrap() >= LEAST_CONTRAST);
            assert!(contrast(cell.fg, cell.bg).unwrap() >= LEAST_CONTRAST);
            assert!(cell.modifiers.contains(CellModifiers::BOLD));
        }
        assert!(grid.get(0, 2).unwrap().is_continuation);
        assert_eq!(grid.row_text(0).trim(), "界");
    }

    #[test]
    fn other_cells_stay_as_they_are() {
        let theme = theme();
        let bg = |grid: &CellGrid| grid.get(0, 1).unwrap().bg;
        assert_eq!(bg(&drawn(&theme, GRAY, CursorShape::Block)), GRAY);
        assert_eq!(
            bg(&drawn(&theme, Color::Reset, CursorShape::Block)),
            Color::Reset
        );
        // These don't cover the letter.
        assert_eq!(bg(&drawn(&theme, CREAM, CursorShape::Bar)), CREAM);
        assert_eq!(bg(&drawn(&theme, CREAM, CursorShape::Underline)), CREAM);
        let plain = drawn(&UiTheme::default(), CREAM, CursorShape::Block);
        assert_eq!((bg(&plain), plain.cursor_color()), (CREAM, None));
        let without_colors = UiTheme {
            no_color: true,
            ..theme
        };
        assert_eq!(
            bg(&drawn(&without_colors, CREAM, CursorShape::Block)),
            CREAM
        );
    }
}
