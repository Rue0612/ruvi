//! The current tab is a block set apart by a stripe and a gap; the others are
//! loose names. A tab has at most one mark, after its name.

use std::path::{Path, PathBuf};

use ruvi_core::diagnostics::{Diagnostic, DiagnosticSeverity};
use ruvi_core::editor::EditorState;
use ruvi_core::tx::BufferVersion;
use ruvi_tui::ui::{
    CellGrid, CellModifiers, Color, UiTheme, gutter_width, render_snapshot_to_grid,
};

const COLS: u16 = 40;
const ROWS: u16 = 6;

/// Renders three tabs with the middle one current and returns the grid.
fn three_tabs(theme: &UiTheme) -> CellGrid {
    let mut editor = EditorState::new();
    editor.open_text("a", Some(PathBuf::from("a.rs")));
    let _ = editor.new_tab();
    editor.open_text("b", Some(PathBuf::from("b.rs")));
    let _ = editor.new_tab();
    editor.open_text("c", Some(PathBuf::from("c.rs")));
    editor.prev_tab();
    editor.sync_visible_viewports(COLS, ROWS, gutter_width);
    let snapshot = editor.render_snapshot("NORMAL", None, None);
    let mut grid = CellGrid::new(COLS, ROWS);
    render_snapshot_to_grid(&snapshot, &mut grid, theme);
    grid
}

/// The tabs take columns 0..9, 9..18 and 18..27. The current one starts with
/// `┃` drawn in the bar's color on its own: a stripe, a gap and the block.
#[test]
fn only_the_current_tab_is_set_apart() {
    let theme = UiTheme::default();
    let grid = three_tabs(&theme);
    assert!(grid.row_text(0).starts_with("  a.rs   ┃ b.rs     c.rs"));
    let cell = |col| grid.get(0, col).unwrap();
    assert_eq!(cell(9).fg, theme.tabline.fill_bg);
    assert_eq!(cell(9).bg, theme.tabline.active_bg);
    assert_eq!(cell(9).modifiers, CellModifiers::MARKED);
    assert_eq!(cell(11).fg, theme.tabline.active_fg);
    assert_eq!(
        cell(11).modifiers,
        CellModifiers::BOLD | CellModifiers::MARKED
    );
    for col in (0..9).chain(18..27) {
        assert_eq!(cell(col).bg, theme.tabline.bg, "column {col}");
        assert_eq!(cell(col).modifiers, CellModifiers::NONE, "column {col}");
    }
    assert_eq!(cell(30).bg, theme.tabline.fill_bg);
}

/// The terminal's own background can't be a text color, so there the stripe
/// is drawn, and not the gap.
#[test]
fn a_see_through_bar_keeps_the_stripe_and_the_gap() {
    let mut theme = UiTheme::default();
    theme.tabline.fill_bg = Color::Reset;
    let grid = three_tabs(&theme);
    let stripe = grid.get(0, 9).unwrap();
    assert_eq!(grid.resolve_grapheme(&stripe.grapheme), "▎");
    assert_eq!(
        (stripe.fg, stripe.bg),
        (theme.tabline.active_bg, Color::Reset)
    );
    assert_eq!(grid.get(0, 10).unwrap().bg, theme.tabline.active_bg);
}

/// Renders a tab with a file that is unsaved and has two errors.
fn a_tab_with_errors(theme: &UiTheme) -> CellGrid {
    let mut editor = EditorState::new();
    let file = editor.open_text("ab", Some(PathBuf::from("a.rs")));
    let error = |at: usize| Diagnostic {
        range: at..at + 1,
        severity: DiagnosticSeverity::Error,
        message: "bad".to_owned(),
        source: None,
        code: None,
        server: "ls".to_owned(),
    };
    assert!(editor.publish_diagnostics(
        file,
        "ls",
        BufferVersion::default(),
        vec![error(0), error(1)],
    ));
    let _ = editor.new_tab();
    editor.open_text("b", Some(PathBuf::from("b.rs")));
    editor.sync_visible_viewports(COLS, ROWS, gutter_width);
    let snapshot = editor.render_snapshot("NORMAL", None, None);
    let mut grid = CellGrid::new(COLS, ROWS);
    render_snapshot_to_grid(&snapshot, &mut grid, theme);
    grid
}

#[test]
fn errors_are_a_small_block_after_the_name() {
    let theme = UiTheme::default();
    let grid = a_tab_with_errors(&theme);
    assert!(grid.row_text(0).starts_with("  a.rs  2  ┃ b.rs"));
    let (text, fill) = theme.diagnostic_block(DiagnosticSeverity::Error);
    for col in 7..10 {
        let cell = grid.get(0, col).unwrap();
        assert_eq!((cell.fg, cell.bg), (text, fill), "column {col}");
    }
    assert_eq!(grid.get(0, 6).unwrap().bg, theme.tabline.bg);
}

#[test]
fn without_colors_a_letter_says_that_the_count_is_of_errors() {
    let theme = UiTheme {
        no_color: true,
        ..UiTheme::default()
    };
    let row = a_tab_with_errors(&theme).row_text(0);
    assert!(row.starts_with("  a.rs E2  ┃ b.rs"), "{row:?}");
}

/// Under `NO_COLOR`, the active tab span is reversed (`SGR 7`) while inactive
/// tabs are not; under color mode, `MARKED` is stripped and no `SGR 7` is emitted.
#[test]
fn active_tab_is_reversed_only_under_no_color() {
    use ruvi_tui::tui::FrameSerializer;

    let theme = UiTheme::default();
    let grid = three_tabs(&theme);

    let mut no_color = FrameSerializer::with_no_color(true);
    let nc_out = String::from_utf8_lossy(no_color.serialize(&grid)).into_owned();
    assert!(!nc_out.contains("\x1b[38;"), "{nc_out:?}");
    assert!(!nc_out.contains("\x1b[48;"), "{nc_out:?}");
    let pos_a = nc_out.find("a.rs").expect("inactive tab a");
    let pos_b = nc_out.find('┃').expect("active tab stripe");
    let pos_c = nc_out.find("c.rs").expect("inactive tab c");
    assert!(!nc_out[..pos_a].contains("\x1b[7m"), "{nc_out:?}");
    assert!(nc_out[pos_a..pos_b].contains("\x1b[7m"), "{nc_out:?}");
    assert!(nc_out[pos_b..pos_c].contains("\x1b[0m"), "{nc_out:?}");

    let mut color = FrameSerializer::with_no_color(false);
    let color_out = String::from_utf8_lossy(color.serialize(&grid)).into_owned();
    assert!(!color_out.contains("\x1b[7m"), "{color_out:?}");
}

/// Two tabs, `a.rs` and the preview tab `p.rs`, which is current.
fn preview_editor() -> EditorState {
    let mut editor = EditorState::new();
    editor.open_text("a", Some(PathBuf::from("a.rs")));
    // A file that is not on disk yet opens empty, and is a preview too.
    editor.open_file(Path::new("/nowhere/p.rs")).unwrap();
    editor.sync_visible_viewports(COLS, ROWS, gutter_width);
    editor
}

/// The preview tab has a dotted stripe, the word `preview` and an italic name.
#[test]
fn the_preview_tab_is_dotted_and_italic() {
    let theme = UiTheme::default();
    let snapshot = preview_editor().render_snapshot("NORMAL", None, None);
    let mut grid = CellGrid::new(COLS, ROWS);
    render_snapshot_to_grid(&snapshot, &mut grid, &theme);
    let text = grid.row_text(0);
    assert!(text.starts_with("  a.rs   ┋ preview p.rs"), "{text}");
    let cell = |col| grid.get(0, col).unwrap();
    // The stripe, on the bar. The block of this theme is too dark for dots,
    // so they have the color of the name.
    assert_eq!(cell(9).fg, theme.tabline.active_fg);
    assert_eq!(cell(9).bg, theme.tabline.fill_bg);
    assert_eq!(cell(10).bg, theme.tabline.active_bg);
    // The word is quieter than the name.
    assert_eq!(cell(11).fg, theme.tabline.preview_gray());
    assert_eq!(cell(11).modifiers, CellModifiers::MARKED);
    assert_eq!(cell(19).fg, theme.tabline.active_fg);
    assert_eq!(
        cell(19).modifiers,
        CellModifiers::BOLD | CellModifiers::ITALIC | CellModifiers::MARKED
    );
}

/// A block that is strong enough gives its color to the dots, so the current
/// tab reads as one thing.
#[test]
fn a_light_block_colors_the_dots_of_its_preview_tab() {
    let mut theme = UiTheme::default();
    theme.tabline.active_bg = Color::Rgb(241, 237, 226);
    theme.tabline.active_fg = Color::Rgb(21, 21, 21);
    let snapshot = preview_editor().render_snapshot("NORMAL", None, None);
    let mut grid = CellGrid::new(COLS, ROWS);
    render_snapshot_to_grid(&snapshot, &mut grid, &theme);
    assert_eq!(grid.get(0, 9).unwrap().fg, theme.tabline.active_bg);
}

/// Away from the current tab and the mouse, the dotted mark still tells the
/// preview tab, in the color of its name.
#[test]
fn a_preview_tab_in_the_background_keeps_its_dotted_mark() {
    let theme = UiTheme::default();
    let mut editor = preview_editor();
    editor.prev_tab();
    let snapshot = editor.render_snapshot("NORMAL", None, None);
    let mut grid = CellGrid::new(COLS, ROWS);
    render_snapshot_to_grid(&snapshot, &mut grid, &theme);
    let mark = grid.get(0, 9).unwrap();
    assert!(grid.row_text(0).contains("┋ preview p.rs"));
    assert_eq!((mark.fg, mark.bg), (theme.tabline.fg, theme.tabline.bg));
}

/// The default theme keeps the current tab, the other tabs and the fill
/// apart, so the current tab never looks like plain text on the row.
#[test]
fn default_theme_gives_every_tabline_part_its_own_background() {
    let theme = UiTheme::default();
    let backgrounds = [
        theme.tabline.active_bg,
        theme.tabline.bg,
        theme.tabline.fill_bg,
    ];
    for (i, a) in backgrounds.iter().enumerate() {
        for b in &backgrounds[i + 1..] {
            assert_ne!(a, b);
        }
    }
    assert_ne!(theme.tabline.active_bg, theme.bg);
}
