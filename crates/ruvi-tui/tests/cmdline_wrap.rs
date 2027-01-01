#![forbid(unsafe_code)]
//! Regression tests: a command line wider than the screen wraps onto extra
//! rows that grow upward over the windows, like Vim and Neovim, instead of
//! being clipped at the right edge.
//!
//! The expected screens were captured from Neovim 0.13 in a 20-column
//! terminal (`nvim --clean` under tmux, typing `:` and the text):
//!
//! - the text wraps cell by cell, the area grows upward, the cursor follows;
//! - text that exactly fills the last row puts the cursor at column 0 of a
//!   new row;
//! - a double-width glyph that does not fit in the last column leaves a `>`
//!   filler there and moves to the next row.

use ruvi_core::editor::{CmdlineCompletionSnapshot, CmdlineSnapshot, EditorState, WindowOptions};
use ruvi_tui::ui::{CellGrid, UiTheme, render_snapshot_to_grid, viewport_text_size};

const COLS: u16 = 20;
const ROWS: u16 = 8;
const LONG: &str = "abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHI";

fn render(
    rows: u16,
    text: &str,
    cursor_byte: usize,
    completion: Option<CmdlineCompletionSnapshot>,
) -> CellGrid {
    let mut editor = EditorState::new();
    editor.open_text("hello", None);
    let (vcols, vrows) = viewport_text_size(COLS, rows, 1, &WindowOptions::default());
    editor.set_viewport(vcols, vrows);
    let cmdline = CmdlineSnapshot {
        prompt: ':',
        text: text.to_owned(),
        cursor_byte,
        completion,
    };
    let snapshot = editor.render_snapshot("COMMAND", Some(cmdline), None);
    let mut grid = CellGrid::new(COLS, rows);
    render_snapshot_to_grid(&snapshot, &mut grid, &UiTheme::default());
    grid
}

/// Long text wraps onto three rows ending at the bottom; the cursor sits after
/// the last glyph on the last row (Neovim: cursor 7,6).
#[test]
fn long_cmdline_wraps_and_grows_upward() {
    let grid = render(ROWS, LONG, LONG.len(), None);
    assert_eq!(grid.row_text(5), ":abcdefghijklmnopqrs");
    assert_eq!(grid.row_text(6), "tuvwxyz0123456789ABC");
    assert_eq!(grid.row_text(7), "DEFGHI");
    assert_eq!(grid.cursor_pos(), Some((7, 6)));
}

/// The window statusline is covered by the grown area but the rows above it
/// keep the buffer.
#[test]
fn grown_cmdline_leaves_rows_above_it_alone() {
    let grid = render(ROWS, LONG, LONG.len(), None);
    assert!(grid.row_text(0).ends_with("hello"));
}

/// A cursor in the middle of the text lands on its wrapped row and column.
#[test]
fn cursor_inside_wrapped_text_is_on_its_row() {
    let z = LONG.find('z').unwrap();
    let grid = render(ROWS, LONG, z, None);
    assert_eq!(grid.cursor_pos(), Some((6, 6)));
}

/// `:` plus 19 characters fills the row exactly: the cursor moves to column 0
/// of a new, empty row (Neovim: cursor 7,0).
#[test]
fn exactly_full_row_moves_the_cursor_to_a_new_row() {
    let text = "abcdefghijklmnopqrs";
    let grid = render(ROWS, text, text.len(), None);
    assert_eq!(grid.row_text(6), ":abcdefghijklmnopqrs");
    assert_eq!(grid.row_text(7), "");
    assert_eq!(grid.cursor_pos(), Some((7, 0)));
}

/// A wide glyph that would straddle the right edge leaves a `>` filler and
/// starts the next row (Neovim: `:abcdefghijklmnopqr>` / `你x`, cursor 7,3).
#[test]
fn wide_glyph_at_the_edge_wraps_with_a_filler() {
    let text = "abcdefghijklmnopqr你x";
    let grid = render(ROWS, text, text.len(), None);
    assert_eq!(grid.row_text(6), ":abcdefghijklmnopqr>");
    assert_eq!(grid.row_text(7), "你x");
    assert_eq!(grid.cursor_pos(), Some((7, 3)));
}

/// A cursor on a wide glyph that wrapped is drawn on the glyph, not on the
/// filler cell it left behind.
#[test]
fn cursor_on_a_wrapped_wide_glyph_follows_the_glyph() {
    let text = "abcdefghijklmnopqr你x";
    let grid = render(ROWS, text, text.find('你').unwrap(), None);
    assert_eq!(grid.cursor_pos(), Some((7, 0)));
}

/// Text taller than the screen keeps the cursor row visible at the bottom.
#[test]
fn text_taller_than_the_screen_keeps_the_cursor_visible() {
    let text = "x".repeat(100);
    let rows = 3;
    let grid = render(rows, &text, text.len(), None);
    // 101 cells: rows of 20, the cursor after the last one at row 5, col 1.
    assert_eq!(grid.cursor_pos(), Some((rows - 1, 1)));
    assert_eq!(grid.row_text(rows - 1), "x");
    assert_eq!(grid.row_text(rows - 2), "x".repeat(20));
}

/// The completion popup sits right above the grown area, aligned with the
/// word being completed on its wrapped row.
#[test]
fn completion_popup_sits_above_the_grown_area() {
    let text = format!("{} wr", "a".repeat(22));
    let completion = CmdlineCompletionSnapshot {
        start_byte: 23,
        items: vec![
            ("wrap".to_owned(), String::new()),
            ("wrapscan".to_owned(), String::new()),
        ],
        selected: None,
        total: 2,
    };
    let grid = render(ROWS, &text, text.len(), Some(completion));
    // The command line takes rows 6-7; ":" + 22 "a" + " " puts "wr" at row 7, col 4.
    assert_eq!(grid.row_text(6), format!(":{}", "a".repeat(19)));
    assert_eq!(grid.row_text(7), "aaa wr");
    // The bar and a blank stand before the candidates, in line with "wr".
    assert_eq!(grid.row_text(4), "  \u{258e} wrap");
    assert_eq!(grid.row_text(5), "  \u{258e} wrapscan");
}

#[test]
fn selected_completion_row_carries_marked_and_reverses_only_under_no_color() {
    let completion = CmdlineCompletionSnapshot {
        start_byte: 0,
        items: vec![
            ("write".to_owned(), "save".to_owned()),
            ("wq".to_owned(), "quit".to_owned()),
        ],
        selected: Some(0),
        total: 2,
    };
    let grid = render(ROWS, "w", 1, Some(completion));
    let sel_row = (0..ROWS)
        .find(|&row| grid.row_text(row).contains("write"))
        .unwrap();
    let other_row = (0..ROWS)
        .find(|&row| grid.row_text(row).contains("wq"))
        .unwrap();
    let row_text = grid.row_text(sel_row);
    let start = row_text.find("write").unwrap();
    let end = row_text.find("save").unwrap() + "save".len();
    for col in start..end {
        let cell = grid.get(sel_row, u16::try_from(col).unwrap()).unwrap();
        assert!(
            cell.modifiers.contains(ruvi_tui::ui::CellModifiers::MARKED),
            "selected completion cell at col {col} missing MARKED"
        );
    }
    let other_col = u16::try_from(grid.row_text(other_row).find("wq").unwrap()).unwrap();
    assert!(
        !grid
            .get(other_row, other_col)
            .unwrap()
            .modifiers
            .contains(ruvi_tui::ui::CellModifiers::MARKED)
    );

    let mut no_color = ruvi_tui::tui::terminal::FrameSerializer::with_no_color(true);
    let nc_out = String::from_utf8(no_color.serialize(&grid).to_vec()).unwrap();
    assert!(nc_out.contains("\x1b[7m") || nc_out.contains(";7m"));

    let mut color = ruvi_tui::tui::terminal::FrameSerializer::with_no_color(false);
    let color_out = String::from_utf8(color.serialize(&grid).to_vec()).unwrap();
    assert!(!color_out.contains("\x1b[7m") && !color_out.contains(";7m"));
}
