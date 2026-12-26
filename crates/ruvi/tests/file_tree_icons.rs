#![forbid(unsafe_code)]
//! File Tree icon alignment and per-file-type, theme-driven icon colors.

use std::fs;

#[expect(
    dead_code,
    reason = "integration test includes binary module via #[path] and uses a subset of items"
)]
#[path = "../src/features/file_tree.rs"]
mod file_tree;
#[expect(
    dead_code,
    reason = "integration test includes binary module via #[path] and uses a subset of items"
)]
#[path = "../src/plugin.rs"]
mod plugin;
#[expect(dead_code, reason = "test includes binary module via #[path]")]
#[path = "../src/trash.rs"]
mod trash;

use file_tree::{FileTree, file_icon};
use ruvi_core::editor::FloatId;
use ruvi_tui::ui::{CellGrid, Color, FileIconKind, UiTheme};
use tempfile::tempdir;

/// Graphemes of `row`, one per grid column.
fn row_cells(grid: &CellGrid, row: u16) -> Vec<String> {
    (0..grid.width())
        .map(|c| {
            let cell = grid.get(row, c).unwrap();
            grid.resolve_grapheme(&cell.grapheme).to_owned()
        })
        .collect()
}

/// Finds the row showing `name` and returns `(row, name_start_col)`.
fn find_name(grid: &CellGrid, name: &str) -> (u16, usize) {
    let chars: Vec<String> = name.chars().map(String::from).collect();
    for row in 0..grid.height() {
        let cells = row_cells(grid, row);
        if let Some(col) = cells
            .windows(chars.len())
            .position(|w| w == chars.as_slice())
        {
            // Must be the whole name, not a prefix of a longer one.
            if cells.get(col + chars.len()).is_none_or(|c| c == " ") {
                return (row, col);
            }
        }
    }
    panic!("{name} not rendered:\n{}", grid.snapshot_text());
}

fn render(tree: &FileTree, theme: &UiTheme) -> CellGrid {
    let mut grid = CellGrid::new(80, 24);
    tree.render_into_grid(&mut grid, theme);
    grid
}

#[test]
fn files_line_up_with_sibling_folders() {
    let dir = tempdir().unwrap();
    fs::create_dir(dir.path().join("crates")).unwrap();
    fs::write(dir.path().join("rust-toolchain.toml"), "").unwrap();
    fs::write(dir.path().join("AGENTS.md"), "").unwrap();
    fs::write(dir.path().join("Cargo.lock"), "").unwrap();
    fs::write(dir.path().join("nvim.log"), "").unwrap();

    for nerd in [true, false] {
        let mut tree = FileTree::new(dir.path().to_path_buf(), FloatId(1), nerd);
        tree.open(None);
        let grid = render(&tree, &UiTheme::default());
        let (_, folder_col) = find_name(&grid, "crates");
        for file in ["rust-toolchain.toml", "AGENTS.md", "Cargo.lock", "nvim.log"] {
            let (row, col) = find_name(&grid, file);
            assert_eq!(col, folder_col, "{file} name misaligned (nerd={nerd})");
            if nerd {
                // Icon sits two columns before the name, in the folder-icon column;
                // the folder's arrow column stays blank for files.
                let cells = row_cells(&grid, row);
                assert_ne!(cells[col - 2], " ", "{file} has no icon");
                assert_eq!(cells[col - 4], " ", "{file} drew in the arrow column");
            }
        }
    }
}

#[test]
fn file_icons_use_theme_colors_per_type() {
    let dir = tempdir().unwrap();
    fs::create_dir(dir.path().join("src")).unwrap();
    fs::write(dir.path().join("main.rs"), "").unwrap();
    fs::write(dir.path().join("README.md"), "").unwrap();
    fs::write(dir.path().join("deny.toml"), "").unwrap();
    fs::write(dir.path().join("data.json"), "").unwrap();

    let mut theme = UiTheme::default();
    theme
        .file_icons
        .set(FileIconKind::Rust, Color::Rgb(1, 2, 3));
    let mut tree = FileTree::new(dir.path().to_path_buf(), FloatId(1), true);
    tree.open(None);
    let grid = render(&tree, &theme);

    let icon_fg = |name: &str| {
        let (row, col) = find_name(&grid, name);
        grid.get(row, u16::try_from(col - 2).unwrap()).unwrap().fg
    };
    assert_eq!(icon_fg("main.rs"), Color::Rgb(1, 2, 3));
    assert_eq!(
        icon_fg("README.md"),
        theme.file_icons.get(FileIconKind::Markdown)
    );
    assert_eq!(
        icon_fg("deny.toml"),
        theme.file_icons.get(FileIconKind::Config)
    );
    assert_eq!(
        icon_fg("data.json"),
        theme.file_icons.get(FileIconKind::Json)
    );

    // Different file types get different colors in the default theme.
    let defaults = UiTheme::default().file_icons;
    let kinds = [
        FileIconKind::Rust,
        FileIconKind::Markdown,
        FileIconKind::Config,
        FileIconKind::Json,
        FileIconKind::Default,
    ];
    for (i, a) in kinds.iter().enumerate() {
        for b in &kinds[i + 1..] {
            assert_ne!(
                defaults.get(*a),
                defaults.get(*b),
                "{a:?} and {b:?} share a color"
            );
        }
    }
}

#[test]
fn special_file_names_and_extensions() {
    assert_eq!(file_icon("Cargo.toml").1, FileIconKind::Rust);
    assert_eq!(file_icon("rust-toolchain.toml").1, FileIconKind::Rust);
    assert_eq!(file_icon("Cargo.lock").1, FileIconKind::Lock);
    assert_eq!(file_icon("deny.toml").1, FileIconKind::Config);
    assert_eq!(file_icon("ARCHITECTURE.md").1, FileIconKind::Markdown);
    assert_eq!(file_icon(".gitignore").1, FileIconKind::Git);
    assert_eq!(file_icon("LICENSE").1, FileIconKind::License);
    assert_eq!(file_icon("CACHEDIR.TAG").1, FileIconKind::Default);
    assert_eq!(file_icon("nvim.log").1, FileIconKind::Text);
    assert_eq!(file_icon(".bashrc").1, FileIconKind::Default);
    assert_eq!(file_icon("SCRIPT.SH").1, FileIconKind::Shell);
}

#[test]
fn file_icon_kind_names_round_trip() {
    for kind in FileIconKind::ALL {
        assert_eq!(FileIconKind::from_name(kind.name()), Some(kind));
    }
}

#[test]
fn selected_directory_is_distinguished_from_unselected_directory_by_marker() {
    use ruvi_tui::ui::{CellModifiers, SELECTION_GLYPH};

    let dir = tempdir().unwrap();
    fs::create_dir(dir.path().join("alpha_dir")).unwrap();
    fs::create_dir(dir.path().join("beta_dir")).unwrap();

    let mut tree = FileTree::new(dir.path().to_path_buf(), FloatId(1), false);
    tree.open(None);
    let theme = UiTheme::default();
    let grid = render(&tree, &theme);

    let (row_sel, col_sel) = find_name(&grid, "alpha_dir");
    let (row_unsel, col_unsel) = find_name(&grid, "beta_dir");
    assert_eq!(col_sel, col_unsel, "directory names stay aligned");

    // Both directories are bold, so the leading marker distinguishes selection.
    assert!(
        grid.get(row_sel, u16::try_from(col_sel).unwrap())
            .unwrap()
            .modifiers
            .contains(CellModifiers::BOLD)
    );
    assert!(
        grid.get(row_unsel, u16::try_from(col_unsel).unwrap())
            .unwrap()
            .modifiers
            .contains(CellModifiers::BOLD)
    );

    let sel_text = grid.row_text(row_sel);
    let unsel_text = grid.row_text(row_unsel);
    assert!(sel_text.contains("│❯ "), "{sel_text:?}");
    assert!(unsel_text.contains("│  "), "{unsel_text:?}");
    assert!(!unsel_text.contains(SELECTION_GLYPH), "{unsel_text:?}");

    let marker_col = u16::try_from(sel_text.chars().position(|c| c == '❯').unwrap()).unwrap();
    let marker = grid.get(row_sel, marker_col).unwrap();
    assert_eq!(grid.resolve_grapheme(&marker.grapheme), SELECTION_GLYPH);
    assert_eq!(marker.fg, theme.dialog_key_fg);
    assert_eq!(marker.bg, theme.cursorline_bg);
    assert!(marker.modifiers.contains(CellModifiers::BOLD));

    // Narrow terminals render without panicking.
    for (w, h) in [(10, 6), (16, 8), (19, 10)] {
        let mut narrow = CellGrid::new(w, h);
        tree.render_into_grid(&mut narrow, &theme);
    }
}
