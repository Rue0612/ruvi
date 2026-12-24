//! The message area on the grid: a message that does not fit on the command
//! row wraps over the rows above it, under the hit-enter or more prompt
//! (regression: it used to be cut to one row with no way to read the rest),
//! and every row is sanitized before it is drawn.

use ruvi_core::editor::EditorState;
use ruvi_core::message_pager::{HIT_ENTER_PROMPT, MORE_PROMPT, PagerScroll};
use ruvi_tui::ui::{CellGrid, UiTheme, gutter_width, message_layout, render_snapshot_to_grid};

const COLS: u16 = 40;
const ROWS: u16 = 8;

fn row_text(grid: &CellGrid, row: u16) -> String {
    let text: String = (0..grid.width())
        .map(|col| grid.resolve_grapheme(&grid.get(row, col).unwrap().grapheme))
        .collect();
    text.trim_end().to_owned()
}

fn render(editor: &mut EditorState, message: &str) -> (CellGrid, UiTheme) {
    editor.sync_visible_viewports(COLS, ROWS, gutter_width);
    let snapshot = editor.render_snapshot("NORMAL", None, Some(message));
    let mut grid = CellGrid::new(COLS, ROWS);
    let theme = UiTheme::catppuccin_mocha_transparent();
    render_snapshot_to_grid(&snapshot, &mut grid, &theme);
    (grid, theme)
}

#[test]
fn a_long_message_wraps_upward_over_the_windows() {
    let mut editor = EditorState::new();
    let message = format!("{}{}", "a".repeat(40), "b".repeat(10));
    let (grid, theme) = render(&mut editor, &message);
    assert_eq!(row_text(&grid, ROWS - 3), "a".repeat(40));
    assert_eq!(row_text(&grid, ROWS - 2), "b".repeat(10));
    assert_eq!(row_text(&grid, ROWS - 1), HIT_ENTER_PROMPT);
    assert_eq!(grid.get(ROWS - 1, 0).unwrap().fg, theme.more_msg_fg);
    assert_eq!(grid.get(ROWS - 2, 0).unwrap().fg, theme.cmdline_fg);
}

#[test]
fn a_short_message_keeps_the_command_row_and_no_prompt() {
    let mut editor = EditorState::new();
    let (grid, _) = render(&mut editor, "written");
    assert_eq!(row_text(&grid, ROWS - 1), "written");
    assert!(!row_text(&grid, ROWS - 2).contains(HIT_ENTER_PROMPT));
}

#[test]
fn control_sequences_are_escaped_on_every_row() {
    // A plugin notification must not reach the terminal as escape codes, on
    // any of the rows it wraps over.
    let mut editor = EditorState::new();
    let (grid, _) = render(&mut editor, "first\u{1b}]0;x\u{7}\nsecond\u{1b}[2J");
    assert_eq!(row_text(&grid, ROWS - 3), "first<U+001B>]0;x<U+0007>");
    assert_eq!(row_text(&grid, ROWS - 2), "second<U+001B>[2J");
}

#[test]
fn the_more_prompt_pages_through_a_tall_message() {
    let mut editor = EditorState::new();
    let message = (1..=20)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    let (grid, _) = render(&mut editor, &message);
    assert_eq!(row_text(&grid, 0), "line 1");
    assert_eq!(row_text(&grid, ROWS - 1), MORE_PROMPT);

    let layout = message_layout(&message, COLS);
    let screen = usize::from(ROWS);
    editor
        .message_pager_mut()
        .scroll(&message, &layout, screen, PagerScroll::PageDown);
    let (grid, _) = render(&mut editor, &message);
    assert_eq!(row_text(&grid, 0), "line 8");
}
