//! Where the gutter draws the signs of Git, and how it draws a new file.

use ruvi_core::coords::BufferRow;
use ruvi_core::editor::{EditorState, RenderSnapshot, WindowOptions};
use ruvi_core::git_signs::{GitSign, GitSignStyle};
use ruvi_tui::ui::{CellGrid, Color, UiTheme, render_snapshot_to_grid};

const ROWS: usize = 4;

fn with_folds() -> WindowOptions {
    WindowOptions {
        foldcolumn: true,
        ..WindowOptions::default()
    }
}

/// Four lines with `sign` on each, a fold that starts at the second and a mark
/// on the third.
fn snapshot(options: WindowOptions, sign: GitSign) -> RenderSnapshot {
    let mut editor = EditorState::new();
    editor.set_window_options(options);
    editor.open_text("a\nb\nc\nd\n", None);
    let mut snapshot = editor.render_snapshot("NORMAL", None, None);
    let pane = &mut snapshot.windows[0];
    for row in 0..ROWS {
        let cell = GitSignStyle::default().cell(sign);
        pane.git_signs.insert(BufferRow(row), cell);
    }
    pane.fold_markers.insert(BufferRow(1), false);
    pane.mark_signs.insert(BufferRow(2), 'q');
    snapshot
}

fn drawn(snapshot: &RenderSnapshot, cols: u16) -> CellGrid {
    let mut grid = CellGrid::new(cols, 8);
    render_snapshot_to_grid(snapshot, &mut grid, &UiTheme::default());
    grid
}

/// The column of `sign` on each row.
fn columns(grid: &CellGrid, sign: char) -> Vec<Option<usize>> {
    (0..4)
        .map(|row| grid.row_text(row).chars().position(|c| c == sign))
        .collect()
}

/// Why: the signs moved one cell on the rows where a fold starts.
#[test]
fn the_signs_stay_in_one_column_beside_the_folds() {
    let grid = drawn(&snapshot(with_folds(), GitSign::Add), 40);
    assert_eq!(columns(&grid, '+'), [Some(7); ROWS]);
    let rows: Vec<_> = (0..4).map(|row| grid.row_text(row)).collect();
    assert!(rows[1].starts_with("    2 ▾+ b"), "{rows:?}");
    assert!(rows[2].starts_with("q   3  + c"), "{rows:?}");
}

#[test]
fn without_a_fold_column_they_stay_in_the_sign_column() {
    let options = WindowOptions {
        foldcolumn: false,
        ..WindowOptions::default()
    };
    let grid = drawn(&snapshot(options, GitSign::Change), 40);
    assert_eq!(columns(&grid, '~'), [Some(1); ROWS]);
}

#[test]
fn a_window_with_room_for_the_fold_marker_only_keeps_one_column_too() {
    let options = WindowOptions {
        number: false,
        ..with_folds()
    };
    let grid = drawn(&snapshot(options, GitSign::Add), 4);
    assert_eq!(columns(&grid, '+'), [Some(1); ROWS]);
    assert_eq!(columns(&grid, '▾')[1], Some(2));
}

/// Why: every line of a new file is new, so color on all of them says nothing.
#[test]
fn a_file_git_does_not_track_keeps_the_numbers_plain() {
    let theme = UiTheme::default();
    let color = |sign, col| -> Color {
        let grid = drawn(&snapshot(with_folds(), sign), 40);
        grid.get(3, col).unwrap().fg
    };
    assert_eq!(color(GitSign::Add, 4), theme.git.added);
    assert_eq!(color(GitSign::Untracked, 4), theme.gutter_fg);
    let signs = GitSignStyle::default().chars;
    assert_eq!(signs.of(GitSign::Untracked), None);
    // For who wants one, it is faint.
    let mut snapshot = snapshot(with_folds(), GitSign::Untracked);
    let cells = snapshot.windows[0].git_signs.values_mut();
    cells.for_each(|cell| cell.glyph = Some('┆'));
    let grid = drawn(&snapshot, 40);
    assert_eq!(columns(&grid, '┆'), [Some(7); ROWS]);
    assert_eq!(grid.get(3, 7).unwrap().fg, theme.gutter_fg);
}
