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

use file_tree::{FileTree, file_icon};
use ruvi_core::editor::FloatId;
use ruvi_tui::ui::{BoxColors, CellGrid, CellModifiers, Color, FileIconKind, UiTheme};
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
                // Icon sits three columns before the name, in the folder-icon column.
                let cells = row_cells(&grid, row);
                assert_ne!(cells[col - 3], " ", "{file} has no icon");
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
        grid.get(row, u16::try_from(col - 3).unwrap()).unwrap().fg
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

/// A folder's icon has the mode's color unless the theme gives it its own.
#[test]
fn a_theme_can_color_folders() {
    let dir = tempdir().unwrap();
    fs::create_dir(dir.path().join("src")).unwrap();
    fs::create_dir(dir.path().join("tests")).unwrap();
    for nerd in [true, false] {
        let mut tree = FileTree::new(dir.path().to_path_buf(), FloatId(1), nerd);
        tree.open(None);
        let icon_fg = |theme: &UiTheme| {
            let grid = render(&tree, theme);
            let (row, col) = find_name(&grid, "tests");
            let icon = if nerd { col - 3 } else { col - 2 };
            grid.get(row, u16::try_from(icon).unwrap()).unwrap().fg
        };
        let mut theme = UiTheme::default();
        assert_eq!(icon_fg(&theme), theme.statusline_mode_bg);
        theme.file_icons.folder = Some(Color::Rgb(1, 2, 3));
        assert_eq!(icon_fg(&theme), Color::Rgb(1, 2, 3));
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
fn selected_directory_is_distinguished_from_unselected_directory_by_its_row() {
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

    // Color and bold, not a marker, show the selection.
    let selected = grid.get(row_sel, u16::try_from(col_sel).unwrap()).unwrap();
    let other = grid
        .get(row_unsel, u16::try_from(col_unsel).unwrap())
        .unwrap();
    assert_eq!(selected.bg, theme.dialog_selected_bg);
    assert_eq!(other.bg, theme.block_bg());
    assert!(selected.modifiers.contains(CellModifiers::MARKED));
    assert!(!other.modifiers.contains(CellModifiers::MARKED));
    assert!(!grid.row_text(row_sel).contains('\u{276f}'));
    assert_eq!(grid.cursor_pos().map(|(row, _)| row), Some(row_sel));

    // Narrow terminals render without panicking.
    for (w, h) in [(10, 6), (16, 8), (19, 10)] {
        let mut narrow = CellGrid::new(w, h);
        tree.render_into_grid(&mut narrow, &theme);
    }
}

/// Why: on a full block of one tone the colors of Git and of the kind of file
/// can't be read, and the letter alone already says the state.
#[test]
fn the_selected_row_takes_the_text_color_of_the_theme() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("a.rs"), "").unwrap();
    fs::write(dir.path().join("b.rs"), "").unwrap();
    let mut tree = FileTree::new(dir.path().to_path_buf(), FloatId(1), true);
    tree.open(None);
    let (sand, night) = (Color::Rgb(174, 167, 152), Color::Rgb(21, 21, 21));
    let theme = UiTheme {
        dialog_selected_bg: sand,
        boxes: BoxColors {
            selected_fg: Some(night),
            ..BoxColors::UNSET
        },
        ..UiTheme::default()
    };
    let grid = render(&tree, &theme);
    let (row, col) = find_name(&grid, "a.rs");
    let (other, _) = find_name(&grid, "b.rs");
    let fg = |row: u16, col: usize| grid.get(row, u16::try_from(col).unwrap()).unwrap().fg;
    let icon = row_cells(&grid, row)[..col]
        .iter()
        .rposition(|text| text != " ")
        .unwrap();
    assert_eq!([fg(row, icon), fg(row, col)], [night, night]);
    assert_eq!(fg(other, icon), theme.file_icons.get(FileIconKind::Rust));
    assert_eq!(fg(other, col), theme.float_fg);
}
