//! The uses of what is under the cursor, on the screen.

use ruvi_core::editor::EditorState;
use ruvi_tui::ui::{
    CellGrid, CellModifiers, Color, UiTheme, gutter_width, render_snapshot_to_grid,
};

const COLS: u16 = 40;

/// The columns of `row` whose background is `bg`.
fn columns(grid: &CellGrid, row: u16, bg: Color) -> Vec<u16> {
    (0..COLS)
        .filter(|&col| grid.get(row, col).unwrap().bg == bg)
        .collect()
}

fn draw(editor: &mut EditorState, theme: &UiTheme) -> (CellGrid, u16) {
    editor.sync_visible_viewports(COLS, 6, gutter_width);
    let mut grid = CellGrid::new(COLS, 6);
    render_snapshot_to_grid(
        &editor.render_snapshot("NORMAL", None, None),
        &mut grid,
        theme,
    );
    let text = (0..COLS).find(|&col| {
        let cell = grid.get(0, col).unwrap();
        grid.resolve_grapheme(&cell.grapheme) == "v"
    });
    let text = text.unwrap();
    (grid, text)
}

/// A color of its own: in the built-in themes it is the selection's too.
fn theme() -> UiTheme {
    UiTheme {
        word_bg: Color::Rgb(1, 2, 3),
        ..UiTheme::default()
    }
}

#[test]
fn uses_are_lit_behind_their_own_colors() {
    let theme = theme();
    let mut editor = EditorState::new();
    editor.open_text("val val\n\u{6f22}val\n", None);
    // The second is in a row with a wide character, and one is that character.
    editor.set_word_uses(vec![0..3, 4..7, 8..11]);
    let (grid, text) = draw(&mut editor, &theme);
    let at = |cols: &[u16]| cols.iter().map(|col| text + col).collect::<Vec<_>>();
    assert_eq!(columns(&grid, 0, theme.word_bg), at(&[0, 1, 2, 4, 5, 6]));
    assert_eq!(columns(&grid, 1, theme.word_bg), at(&[0, 1]));
    let cell = grid.get(0, text).unwrap();
    assert_eq!(cell.fg, theme.fg);
    // Without colors, an underline shows them.
    assert!(cell.modifiers.contains(CellModifiers::MARKED_SUBTLE));
}

#[test]
fn a_search_match_stays_on_top() {
    let theme = theme();
    let mut editor = EditorState::new();
    editor.open_text("val val\n", None);
    let found = [(ruvi_core::coords::BufferRow(0), vec![(4, 7)])];
    editor.set_search_highlights(found.into(), None);
    editor.set_word_uses(vec![0..3, 4..7]);
    let (grid, text) = draw(&mut editor, &theme);
    assert_eq!(columns(&grid, 0, theme.search_bg).len(), 3);
    assert_eq!(columns(&grid, 0, theme.word_bg), [text, text + 1, text + 2]);
}
