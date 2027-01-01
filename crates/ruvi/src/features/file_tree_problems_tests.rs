use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use ruvi_core::diagnostics::DiagnosticSeverity::{self, Error, Hint, Warn};
use ruvi_core::editor::FloatId;
use ruvi_modal::CommandId;
use ruvi_tui::ui::{BlockRow, CellGrid, Color, UiTheme};

use super::*;

const SCREEN: (u16, u16) = (60, 24);

/// A tree over the folder `src`, with `deep/c.rs` in it, and two files.
fn tree() -> (tempfile::TempDir, FileTree) {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("src/deep")).unwrap();
    for file in ["src/deep/c.rs", "a.rs", "b.rs", "src.rs"] {
        fs::write(dir.path().join(file), "").unwrap();
    }
    let mut tree = FileTree::new(dir.path().to_path_buf(), FloatId(1), false);
    tree.open(None);
    (dir, tree)
}

fn show(tree: &FileTree, root: &Path, files: &[(&str, DiagnosticSeverity)]) {
    let files = files.iter().map(|(file, s)| (root.join(file), *s));
    tree.show_problems(files.collect::<BTreeMap<_, _>>());
}

/// The row of `name` as text, and the color of its `mark`.
fn row(tree: &FileTree, theme: &UiTheme, name: &str, mark: &str) -> (String, Option<Color>) {
    let mut grid = CellGrid::new(SCREEN.0, SCREEN.1);
    tree.render_into_grid(&mut grid, theme);
    for row in 0..SCREEN.1 {
        let cells = (0..SCREEN.0).filter_map(|col| grid.get(row, col));
        let cells: Vec<_> = cells
            .map(|c| (grid.resolve_grapheme(&c.grapheme).to_owned(), c.fg))
            .collect();
        let text: String = cells.iter().map(|(text, _)| text.as_str()).collect();
        if text.split_whitespace().any(|word| word == name) {
            let color = cells.iter().find(|(text, _)| text == mark);
            return (text.trim_end().to_owned(), color.map(|(_, fg)| *fg));
        }
    }
    panic!("no {name}:\n{}", grid.snapshot_text());
}

#[test]
fn files_with_errors_and_warnings_have_the_mark_of_the_editor() {
    let (dir, tree) = tree();
    let theme = UiTheme::default();
    show(
        &tree,
        dir.path(),
        &[("a.rs", Error), ("b.rs", Warn), ("src.rs", Hint)],
    );

    assert_eq!(
        row(&tree, &theme, "a.rs", "•").1,
        Some(theme.diagnostic_error_fg)
    );
    assert_eq!(
        row(&tree, &theme, "b.rs", "•").1,
        Some(theme.diagnostic_warn_fg)
    );
    assert_eq!(
        row(&tree, &theme, "src.rs", "•").1,
        None,
        "a hint is no problem"
    );

    show(&tree, dir.path(), &[]);
    assert_eq!(row(&tree, &theme, "a.rs", "•").1, None);
}

#[test]
fn a_closed_folder_has_the_worst_mark_of_what_is_in_it() {
    let (dir, mut tree) = tree();
    let theme = UiTheme::default();
    show(
        &tree,
        dir.path(),
        &[("src/deep/c.rs", Error), ("src/z.rs", Warn)],
    );
    assert_eq!(
        row(&tree, &theme, "src", "•").1,
        Some(BlockRow::selected(&theme).fg(theme.diagnostic_error_fg)),
        "the cursor is on it"
    );
    assert_eq!(row(&tree, &theme, "src.rs", "•").1, None);

    let _ = tree.handle_command(&CommandId::new("file_tree.top"));
    let _ = tree.handle_command(&CommandId::new("file_tree.activate"));
    assert_eq!(row(&tree, &theme, "src", "•").1, None, "its entries say it");
    assert_eq!(
        row(&tree, &theme, "deep", "•").1,
        Some(theme.diagnostic_error_fg)
    );
}

#[test]
fn without_colors_the_mark_is_the_letter() {
    let (dir, tree) = tree();
    let theme = UiTheme {
        no_color: true,
        ..UiTheme::default()
    };
    show(&tree, dir.path(), &[("a.rs", Error), ("b.rs", Warn)]);
    assert!(row(&tree, &theme, "a.rs", "E").1.is_some());
    assert!(row(&tree, &theme, "b.rs", "W").1.is_some());
}
