//! Who last changed the cursor's line, after its text (`git_signs.blame_line`).

use unicode_width::UnicodeWidthChar;

use crate::ui::CellGrid;
use crate::ui::{CellModifiers, UiTheme, sanitize_text};

/// Spaces between the text of the line and the message.
const SPACING: u16 = 4;

/// Non-color delimiter separating inline blame metadata from editable code.
const DELIMITER: &str = "│ ";
const DELIMITER_WIDTH: u16 = 2;

/// The text part of one screen row.
#[derive(Clone, Copy)]
pub(super) struct Room {
    pub(super) row: u16,
    pub(super) start: u16,
    pub(super) end: u16,
}

/// Writes `message` after what the row already shows, prefixed with a
/// non-color delimiter and styled like inlay virtual text, as far as it fits.
pub(super) fn render(grid: &mut CellGrid, room: Room, message: &str, theme: &UiTheme) {
    let written = (room.start..room.end).rev().find(|&col| {
        let cell = grid.get(room.row, col);
        cell.is_some_and(|c| c.is_continuation || grid.resolve_grapheme(&c.grapheme) != " ")
    });
    let after = written.map_or(room.start, |col| col + 1);
    let Some(mut col) = after.checked_add(SPACING) else {
        return;
    };
    let sanitized = sanitize_text(message);
    let Some(first_width) = sanitized
        .chars()
        .filter_map(|ch| u16::try_from(UnicodeWidthChar::width(ch).unwrap_or(0)).ok())
        .find(|&w| w > 0)
    else {
        return;
    };
    let needed = col
        .checked_add(DELIMITER_WIDTH)
        .and_then(|c| c.checked_add(first_width));
    if needed.is_none_or(|end| end > room.end) {
        return;
    }

    let fg = theme.inlay_hint_fg;
    let mods = CellModifiers::ITALIC.union(CellModifiers::MARKED_SUBTLE);
    for ch in DELIMITER.chars().chain(sanitized.chars()) {
        let width = UnicodeWidthChar::width(ch).unwrap_or(0);
        let width = u16::try_from(width).unwrap_or(0);
        if width == 0 {
            continue;
        }
        if col.saturating_add(width) > room.end {
            return;
        }
        // Over the row's own background, such as the cursor line's.
        let Some(bg) = grid.get(room.row, col).map(|cell| cell.bg) else {
            return;
        };
        grid.set_cell_with_char(room.row, col, ch, fg, bg, None, mods);
        if width == 2 {
            grid.set_continuation(room.row, col + 1, fg, bg, None, mods);
        }
        col += width;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::FrameSerializer;

    fn row_text(grid: &CellGrid, row: u16) -> String {
        (0..grid.width())
            .map(|col| {
                let cell = grid.get(row, col).unwrap();
                if cell.is_continuation {
                    " "
                } else {
                    grid.resolve_grapheme(&cell.grapheme)
                }
            })
            .collect()
    }

    fn grid_with_code(cols: u16, code: &str, theme: &UiTheme) -> CellGrid {
        let mut grid = CellGrid::new(cols, 1);
        for col in 0..cols {
            grid.set_cell_with_char(
                0,
                col,
                ' ',
                theme.fg,
                theme.cursorline_bg,
                None,
                CellModifiers::NONE,
            );
        }
        for (i, ch) in code.chars().enumerate() {
            let col = u16::try_from(i).unwrap();
            grid.set_cell_with_char(
                0,
                col,
                ch,
                theme.fg,
                theme.cursorline_bg,
                None,
                CellModifiers::NONE,
            );
        }
        grid
    }

    #[test]
    fn renders_inlay_fg_modifiers_delimiter_and_wide_continuation() {
        let theme = UiTheme::catppuccin_mocha_transparent();
        let mut grid = grid_with_code(40, "let x = 1;", &theme);
        let room = Room {
            row: 0,
            start: 0,
            end: 40,
        };

        render(&mut grid, room, "山田, 2d - 修正", &theme);

        let expected_mods = CellModifiers::ITALIC.union(CellModifiers::MARKED_SUBTLE);
        // "let x = 1;" occupies cols 0..10; SPACING = 4 -> blame starts at col 14.
        let blame_start = 14;
        assert_eq!(
            row_text(&grid, 0).trim_end(),
            "let x = 1;    │ 山 田 , 2d - 修 正"
        );

        // Editable code keeps its default style.
        let code_cell = grid.get(0, 0).unwrap();
        assert_eq!(code_cell.fg, theme.fg);
        assert_eq!(code_cell.modifiers, CellModifiers::NONE);

        // Delimiter + message (including wide CJK primary and continuation cells) use inlay_hint_fg
        // and ITALIC | MARKED_SUBTLE over the preserved cursorline_bg.
        for col in blame_start..31 {
            let cell = grid.get(0, col).unwrap();
            assert_eq!(cell.fg, theme.inlay_hint_fg, "col {col}");
            assert_eq!(cell.bg, theme.cursorline_bg, "col {col}");
            assert_eq!(cell.modifiers, expected_mods, "col {col}");
        }
        // '山' is at col 16, continuation at col 17.
        assert_eq!(
            grid.resolve_grapheme(&grid.get(0, 16).unwrap().grapheme),
            "山"
        );
        assert!(grid.get(0, 17).unwrap().is_continuation);
        assert_eq!(grid.get(0, 17).unwrap().modifiers, expected_mods);
    }

    #[test]
    fn narrow_room_skips_stray_delimiter_and_truncates_cleanly() {
        let theme = UiTheme::catppuccin_mocha_transparent();

        // Code is 4 cols ("fn f"), SPACING is 4 -> blame would start at col 8.
        // Room ending at 8, 9, or 10 fits at most "│ " (2 cols) with no message char.
        for end in [8, 9, 10] {
            let mut grid = grid_with_code(16, "fn f", &theme);
            render(
                &mut grid,
                Room {
                    row: 0,
                    start: 0,
                    end,
                },
                "Alice, 1h - init",
                &theme,
            );
            assert_eq!(row_text(&grid, 0).trim_end(), "fn f", "end={end}");
        }

        // Wide first character needs 2 (delimiter) + 2 (char) = 4 cols; 3 cols must draw nothing.
        let mut wide_grid = grid_with_code(16, "fn f", &theme);
        render(
            &mut wide_grid,
            Room {
                row: 0,
                start: 0,
                end: 11,
            },
            "山田",
            &theme,
        );
        assert_eq!(row_text(&wide_grid, 0).trim_end(), "fn f");

        // Room ending at 13 fits "│ Ali" (5 cols).
        let mut fit_grid = grid_with_code(16, "fn f", &theme);
        render(
            &mut fit_grid,
            Room {
                row: 0,
                start: 0,
                end: 13,
            },
            "Alice, 1h - init",
            &theme,
        );
        assert_eq!(row_text(&fit_grid, 0).trim_end(), "fn f    │ Ali");

        // Empty message draws no stray delimiter.
        let mut empty_grid = grid_with_code(20, "fn f", &theme);
        render(
            &mut empty_grid,
            Room {
                row: 0,
                start: 0,
                end: 20,
            },
            "",
            &theme,
        );
        assert_eq!(row_text(&empty_grid, 0).trim_end(), "fn f");
    }

    #[test]
    fn no_color_emits_italic_and_underline_without_color_sgr() {
        let theme = UiTheme::catppuccin_mocha_transparent();
        let mut grid = grid_with_code(36, "let x = 1;", &theme);
        render(
            &mut grid,
            Room {
                row: 0,
                start: 0,
                end: 36,
            },
            "Rue, 2h - fix",
            &theme,
        );

        let mut no_color = FrameSerializer::with_no_color(true);
        let no_color_out = String::from_utf8(no_color.serialize(&grid).to_vec()).unwrap();
        assert!(
            no_color_out.contains("\x1b[3m\x1b[4m│ Rue, 2h - fix"),
            "expected italic + underline on blame in NO_COLOR output: {no_color_out:?}"
        );
        assert!(!no_color_out.contains("\x1b[38;"));
        assert!(!no_color_out.contains("\x1b[48;"));
        assert!(!no_color_out.contains("\x1b[58;"));

        let mut color = FrameSerializer::with_no_color(false);
        let color_out = String::from_utf8(color.serialize(&grid).to_vec()).unwrap();
        assert!(color_out.contains("\x1b[3m"));
        assert!(!color_out.contains("\x1b[4m"));
    }
}
