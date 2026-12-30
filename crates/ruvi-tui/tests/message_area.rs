//! The message area on the grid: a message that does not fit on the command
//! row is in a box over the bottom rows (regression: it used to be cut to one
//! row with no way to read the rest), and every row is sanitized.

use ruvi_core::editor::{EditorState, ReplaceQuestion};
use ruvi_core::message_pager::PagerScroll;
use ruvi_tui::ui::{
    CellGrid, PluginRole, UiTheme, gutter_width, message_layout, render_snapshot_to_grid,
};

const COLS: u16 = 40;
const ROWS: u16 = 8;

fn row_text(grid: &CellGrid, row: u16) -> String {
    let text: String = (0..grid.width())
        .map(|col| grid.resolve_grapheme(&grid.get(row, col).unwrap().grapheme))
        .collect();
    text.trim_end().to_owned()
}

fn draw(editor: &mut EditorState, message: Option<&str>, error: bool) -> (CellGrid, UiTheme) {
    editor.sync_visible_viewports(COLS, ROWS, gutter_width);
    let mut snapshot = editor.render_snapshot("NORMAL", None, message);
    snapshot.status_msg_error = error;
    let mut grid = CellGrid::new(COLS, ROWS);
    let theme = UiTheme::catppuccin_mocha_transparent();
    render_snapshot_to_grid(&snapshot, &mut grid, &theme);
    (grid, theme)
}

fn render(editor: &mut EditorState, message: &str) -> (CellGrid, UiTheme) {
    draw(editor, Some(message), false)
}

#[test]
fn a_long_message_is_in_a_box_over_the_bottom_rows() {
    let mut editor = EditorState::new();
    let message = "cannot write the file, because the disk is full";
    let (grid, _) = render(&mut editor, message);
    assert_eq!(
        row_text(&grid, ROWS - 3),
        "▎ cannot write the file, because the"
    );
    assert_eq!(row_text(&grid, ROWS - 2), "▎ disk is full");
    let keys = row_text(&grid, ROWS - 1);
    assert_eq!(keys, "▎ Enter continue   : type a command");
    assert_eq!(grid.cursor_pos(), None, "the box takes the keys");
}

#[test]
fn a_short_message_keeps_the_command_row_and_the_cursor() {
    let mut editor = EditorState::new();
    let (grid, theme) = render(&mut editor, "written");
    assert_eq!(row_text(&grid, ROWS - 1), "written");
    assert_eq!(grid.get(ROWS - 1, 0).unwrap().fg, theme.cmdline_fg);
    assert!(grid.cursor_pos().is_some());
}

#[test]
fn an_error_has_a_mark_and_its_color() {
    let mut editor = EditorState::new();
    let (grid, theme) = draw(&mut editor, Some("E492: Not a command"), true);
    let red = theme.plugin_fg(PluginRole::Error);
    assert_eq!(row_text(&grid, ROWS - 1), "▲ E492: Not a command");
    assert_eq!(grid.get(ROWS - 1, 2).unwrap().fg, red);

    let (grid, _) = draw(&mut editor, Some("first\nsecond"), true);
    assert_eq!(row_text(&grid, ROWS - 3), "▎ ▲ first");
    assert_eq!(grid.get(ROWS - 2, 0).unwrap().fg, red);
    assert_eq!(grid.get(ROWS - 2, 2).unwrap().fg, red);
}

#[test]
fn control_sequences_are_escaped_on_every_row() {
    // A plugin notification must not reach the terminal as escape codes, on
    // any of the rows it wraps over.
    let mut editor = EditorState::new();
    let (grid, _) = render(&mut editor, "first\u{1b}]0;x\u{7}\nsecond\u{1b}[2J");
    assert_eq!(row_text(&grid, ROWS - 3), "▎ first<U+001B>]0;x<U+0007>");
    assert_eq!(row_text(&grid, ROWS - 2), "▎ second<U+001B>[2J");
}

#[test]
fn a_message_taller_than_the_screen_has_pages() {
    let mut editor = EditorState::new();
    let message = (1..=20)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    let (grid, _) = render(&mut editor, &message);
    assert_eq!(row_text(&grid, 0), "▎ line 1");
    // The words of five keys don't fit in 40 columns.
    assert_eq!(row_text(&grid, ROWS - 1), "▎ Space b j k q");

    let layout = message_layout(&message, false, COLS);
    let screen = usize::from(ROWS);
    editor
        .message_pager_mut()
        .scroll(&message, &layout, screen, PagerScroll::PageDown);
    let (grid, _) = render(&mut editor, &message);
    assert_eq!(row_text(&grid, 0), "▎ line 8");
}

#[test]
fn the_question_about_a_match_shows_the_text_and_leaves_the_cursor_there() {
    let mut editor = EditorState::new();
    editor.set_replace_question(Some(ReplaceQuestion {
        replacement: "a\u{1b}[2J".to_owned(),
        at: 1,
        total: 14,
    }));
    let (grid, _) = draw(&mut editor, None, false);
    let title = row_text(&grid, ROWS - 2);
    assert!(
        title.starts_with("▎ Replace with \"a<U+001B>[2J\"?"),
        "{title}"
    );
    assert!(title.ends_with(" 1/14"), "{title}");
    assert_eq!(row_text(&grid, ROWS - 1), "▎ y n a l q");
    assert!(grid.cursor_pos().is_some());
}
