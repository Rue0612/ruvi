//! Shared selection indicator primitive for interactive lists and dialogs.
//!
//! Renders a non-color focus glyph (`❯ `) in `theme.dialog_key_fg` on selected
//! rows and matching space padding on unselected rows, satisfying WCAG 2.2
//! SC 1.4.1 (Use of Color), SC 1.4.11 (Non-text Contrast), and SC 2.4.7
//! (Focus Visible).

use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::render::UiTheme;

/// Single-cell focus glyph for tight gutters (such as the chat transcript).
pub const SELECTION_GLYPH: &str = "❯";

/// Standard leading marker drawn before the selected row in interactive lists.
pub const SELECTION_MARKER: &str = "❯ ";

/// Display width in terminal cells of [`SELECTION_MARKER`].
pub const SELECTION_MARKER_WIDTH: usize = 2;

/// Space padding matching [`SELECTION_MARKER_WIDTH`] for unselected rows.
pub const SELECTION_PADDING: &str = "  ";

/// Paints [`SELECTION_MARKER`] when `selected` is `true`, or matching spaces
/// when `false`, starting at `(row, col)` within `max_cols` cells.
///
/// Returns the number of cells reserved (at most [`SELECTION_MARKER_WIDTH`]).
/// Safe on narrow grids: never writes past `col + max_cols` or `grid.width()`.
pub fn draw_selection_marker(
    grid: &mut CellGrid,
    row: u16,
    col: u16,
    max_cols: usize,
    selected: bool,
    bg: Color,
    theme: &UiTheme,
) -> usize {
    let reserved = SELECTION_MARKER_WIDTH.min(max_cols);
    if reserved == 0 || row >= grid.height() {
        return 0;
    }
    let width = grid.width();
    if col >= width {
        return 0;
    }
    if selected {
        grid.set_cell(
            row,
            col,
            SELECTION_GLYPH,
            theme.dialog_key_fg,
            bg,
            None,
            CellModifiers::BOLD,
        );
        if reserved >= 2 {
            let space_col = col.saturating_add(1);
            if space_col < width {
                grid.set_cell_with_char(
                    row,
                    space_col,
                    ' ',
                    theme.dialog_key_fg,
                    bg,
                    None,
                    CellModifiers::NONE,
                );
            }
        }
    } else {
        for off in 0..reserved {
            let c = col.saturating_add(u16::try_from(off).unwrap_or(u16::MAX));
            if c >= width {
                break;
            }
            grid.set_cell_with_char(row, c, ' ', theme.float_fg, bg, None, CellModifiers::NONE);
        }
    }
    reserved
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_width::UnicodeWidthStr;

    fn linearize(channel: u8) -> f64 {
        let s = f64::from(channel) / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    }

    fn relative_luminance(color: Color) -> f64 {
        let Color::Rgb(r, g, b) = color else {
            panic!("expected RGB color, got {color:?}");
        };
        0.2126 * linearize(r) + 0.7152 * linearize(g) + 0.0722 * linearize(b)
    }

    fn contrast_ratio(a: Color, b: Color) -> f64 {
        let l1 = relative_luminance(a);
        let l2 = relative_luminance(b);
        let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn marker_constants_match_expected_width() {
        assert_eq!(SELECTION_GLYPH.width(), 1);
        assert_eq!(SELECTION_MARKER.width(), SELECTION_MARKER_WIDTH);
        assert_eq!(SELECTION_PADDING.width(), SELECTION_MARKER_WIDTH);
    }

    #[test]
    fn draws_selected_marker_and_unselected_padding() {
        let theme = UiTheme::default();
        let mut grid = CellGrid::new(10, 2);
        let w_sel = draw_selection_marker(&mut grid, 0, 1, 8, true, theme.cursorline_bg, &theme);
        let w_unsel = draw_selection_marker(&mut grid, 1, 1, 8, false, theme.float_bg, &theme);
        assert_eq!(w_sel, SELECTION_MARKER_WIDTH);
        assert_eq!(w_unsel, SELECTION_MARKER_WIDTH);

        let glyph = grid.get(0, 1).unwrap();
        assert_eq!(grid.resolve_grapheme(&glyph.grapheme), SELECTION_GLYPH);
        assert_eq!(glyph.fg, theme.dialog_key_fg);
        assert_eq!(glyph.bg, theme.cursorline_bg);
        assert!(glyph.modifiers.contains(CellModifiers::BOLD));

        let gap = grid.get(0, 2).unwrap();
        assert_eq!(grid.resolve_grapheme(&gap.grapheme), " ");
        assert_eq!(gap.bg, theme.cursorline_bg);

        assert_eq!(
            grid.resolve_grapheme(&grid.get(1, 1).unwrap().grapheme),
            " "
        );
        assert_eq!(
            grid.resolve_grapheme(&grid.get(1, 2).unwrap().grapheme),
            " "
        );
    }

    #[test]
    fn handles_narrow_max_cols_without_panicking() {
        let theme = UiTheme::default();
        let mut grid = CellGrid::new(2, 1);
        assert_eq!(
            draw_selection_marker(&mut grid, 0, 0, 0, true, theme.cursorline_bg, &theme),
            0
        );
        assert_eq!(
            draw_selection_marker(&mut grid, 0, 0, 1, true, theme.cursorline_bg, &theme),
            1
        );
        assert_eq!(
            grid.resolve_grapheme(&grid.get(0, 0).unwrap().grapheme),
            SELECTION_GLYPH
        );
        assert_eq!(
            draw_selection_marker(&mut grid, 0, 5, 2, true, theme.cursorline_bg, &theme),
            0
        );
    }

    #[test]
    fn marker_foreground_meets_wcag_non_text_contrast_on_all_selection_backgrounds() {
        let theme = UiTheme::default();
        let backgrounds = [
            ("cursorline_bg", theme.cursorline_bg),
            ("dialog_selected_bg", theme.dialog_selected_bg),
            ("chat_selected_bg", theme.chat_selected_bg()),
            ("float_bg", theme.float_bg),
        ];
        for (name, bg) in backgrounds {
            let ratio = contrast_ratio(theme.dialog_key_fg, bg);
            assert!(
                ratio >= 3.0,
                "dialog_key_fg contrast against {name} was {ratio:.2}:1, expected >= 3.0:1"
            );
        }
    }
}
