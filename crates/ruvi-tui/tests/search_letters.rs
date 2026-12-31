//! Letters of a search match in the text, when the theme leaves them to the code.

use ruvi_core::coords::BufferRow;
use ruvi_core::editor::EditorState;
use ruvi_core::highlight::HighlightGroup;
use ruvi_tui::ui::{
    CellGrid, CellModifiers, Color, UiTheme, gutter_width, render_snapshot_to_grid,
};

const CREAM: Color = Color::Rgb(0xF1, 0xED, 0xE2);

fn theme() -> UiTheme {
    UiTheme {
        search_fg: None,
        search_bg: CREAM,
        ..UiTheme::default()
    }
}

/// `let lap`, with `let` as a keyword and a match on `t lap`.
fn draw(theme: &UiTheme) -> CellGrid {
    let mut editor = EditorState::new();
    editor.open_text("let lap", None);
    editor.window_options_mut().number = false;
    editor.window_options_mut().relativenumber = false;
    editor.window_options_mut().signcolumn = false;
    editor.sync_visible_viewports(20, 4, gutter_width);
    let mut snapshot = editor.render_snapshot("NORMAL", None, None);
    let window = &mut snapshot.windows[0];
    window.search_highlights.insert(BufferRow(0), vec![(2, 7)]);
    window
        .syntax_highlights
        .insert(BufferRow(0), vec![(0, 3, HighlightGroup::Keyword)]);
    let mut grid = CellGrid::new(20, 4);
    render_snapshot_to_grid(&snapshot, &mut grid, theme);
    grid
}

#[test]
fn each_letter_of_a_match_follows_its_own_code_and_is_bold() {
    let theme = theme();
    let grid = draw(&theme);
    let text = grid.row_text(0);
    let start = u16::try_from(text.find("let").unwrap()).unwrap();
    let cell = |col: u16| grid.get(0, start + col).unwrap();
    let keyword = theme.syntax.get(HighlightGroup::Keyword).unwrap().fg;

    assert_eq!(Some(cell(1).fg), keyword, "outside of the match");
    let (of_keyword, plain) = (cell(2), cell(4));
    for letter in [of_keyword, plain] {
        assert_eq!(letter.bg, CREAM);
        assert!(letter.modifiers.contains(CellModifiers::BOLD));
    }
    assert_ne!(Some(of_keyword.fg), keyword);
    assert_ne!(of_keyword.fg, plain.fg);
}
