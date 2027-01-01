use std::fs;

use ruvi_core::editor::FloatId;
use ruvi_tui::ui::{CellGrid, Color, KeyModifiers, UiTheme};

use super::super::FileTreeOutcome;
use super::*;
use crate::plugin::Plugin;

const PANEL: Rect = Rect {
    row: 0,
    col: 0,
    width: 35,
    height: 22,
};

fn mouse(kind: MouseKind, column: u16, row: u16) -> MouseEvent {
    MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    }
}

fn sidebar(files: &[&str]) -> (tempfile::TempDir, FileTree) {
    let dir = tempfile::tempdir().unwrap();
    for name in files {
        fs::write(dir.path().join(name), "").unwrap();
    }
    let mut tree = FileTree::new(dir.path().to_path_buf(), FloatId(1), false);
    tree.set_sidebar(Some(35));
    tree.open(None);
    tree.place(Some(PANEL));
    (dir, tree)
}

fn text(tree: &FileTree) -> Vec<String> {
    let mut grid = CellGrid::new(80, 24);
    tree.render_into_grid(&mut grid, &UiTheme::default());
    (0..24)
        .map(|row| {
            (0..80)
                .filter_map(|col| grid.get(row, col))
                .map(|cell| grid.resolve_grapheme(&cell.grapheme).to_string())
                .collect()
        })
        .collect()
}

#[test]
fn a_sidebar_draws_only_in_its_columns_and_shows_keys_when_focused() {
    let (_dir, mut tree) = sidebar(&["alpha.rs"]);
    let lines = text(&tree);
    assert!(lines.iter().any(|line| line.contains("alpha.rs")));
    assert!(lines.iter().any(|line| line.contains("Enter open")));
    assert!(
        lines
            .iter()
            .all(|line| line.chars().skip(35).all(|c| c == ' '))
    );
    tree.leave();
    assert!(tree.is_open() && !tree.side.has_keys());
    assert!(!text(&tree).iter().any(|line| line.contains("Enter open")));
}

#[test]
fn a_click_moves_the_keys_between_the_sidebar_and_the_code() {
    let (_dir, mut tree) = sidebar(&["alpha.rs"]);
    let left = MouseKind::Down(MouseButton::Left);
    assert_eq!(tree.sidebar_mouse(mouse(left, 50, 3)), SidebarMouse::Left);
    assert!(!tree.side.focused);
    assert_eq!(tree.sidebar_mouse(mouse(left, 50, 3)), SidebarMouse::Editor);
    assert_eq!(tree.sidebar_mouse(mouse(left, 5, 3)), SidebarMouse::Tree);
    assert!(tree.side.focused);
}

#[test]
fn the_wheel_scrolls_without_taking_the_keys() {
    let (dir, mut tree) = sidebar(&["a", "b", "c", "d", "e"]);
    tree.leave();
    let wheel = mouse(MouseKind::ScrollDown, 5, 5);
    assert_eq!(tree.sidebar_mouse(wheel), SidebarMouse::Taken);
    assert!(!tree.side.focused);
    assert_eq!(tree.selected_path(), Some(dir.path().join("d").as_path()));
}

#[test]
fn dragging_the_last_column_changes_the_width_until_the_config_does() {
    let (_dir, mut tree) = sidebar(&["alpha.rs"]);
    let down = mouse(MouseKind::Down(MouseButton::Left), 34, 4);
    assert_eq!(tree.sidebar_mouse(down), SidebarMouse::Taken);
    let drag = mouse(MouseKind::Drag(MouseButton::Left), 39, 4);
    assert_eq!(tree.sidebar_mouse(drag), SidebarMouse::Taken);
    assert_eq!(tree.sidebar_width(), Some(40));
    let up = mouse(MouseKind::Up(MouseButton::Left), 39, 4);
    tree.sidebar_mouse(up);
    tree.set_sidebar(Some(35));
    assert_eq!(tree.sidebar_width(), Some(40));
    tree.set_sidebar(Some(32));
    assert_eq!(tree.sidebar_width(), Some(32));
}

#[test]
fn where_it_does_not_fit_an_unfocused_sidebar_is_not_drawn() {
    let (_dir, mut tree) = sidebar(&["alpha.rs"]);
    tree.place(None);
    assert!(text(&tree).iter().any(|line| line.contains("alpha.rs")));
    tree.leave();
    assert!(!text(&tree).iter().any(|line| line.contains("alpha.rs")));
}

#[test]
fn a_press_opens_the_file_that_was_drawn_even_if_the_folder_changed() {
    let (dir, mut tree) = sidebar(&["b.rs", "c.rs"]);
    tree.leave();
    let row = text(&tree).iter().position(|line| line.contains("b.rs"));
    let row = u16::try_from(row.unwrap()).unwrap();
    fs::write(dir.path().join("a.rs"), "").unwrap();
    let press = mouse(MouseKind::Down(MouseButton::Left), 5, row);
    assert_eq!(tree.sidebar_mouse(press), SidebarMouse::Tree);
    assert_eq!(
        tree.handle_mouse(press, 80, 24),
        Some(FileTreeOutcome::OpenFile(dir.path().join("b.rs")))
    );
}

#[test]
fn a_drag_whose_release_was_lost_ends_with_the_next_event() {
    let (_dir, mut tree) = sidebar(&["alpha.rs"]);
    tree.sidebar_mouse(mouse(MouseKind::Down(MouseButton::Left), 34, 4));
    let moved = tree.sidebar_mouse(mouse(MouseKind::Moved, 50, 4));
    assert_eq!(moved, SidebarMouse::Editor);
    tree.sidebar_mouse(mouse(MouseKind::Drag(MouseButton::Left), 60, 4));
    assert_eq!(tree.sidebar_width(), Some(35));
}

#[test]
fn the_name_to_trash_is_written_in_full() {
    let name = "a_name_that_is_a_good_deal_longer_than_the_sidebar.rs";
    let (_dir, mut tree) = sidebar(&[name]);
    tree.handle_command(&ruvi_modal::CommandId::new("file_tree.delete"));
    let shown: String = text(&tree)
        .iter()
        .map(|line| line.chars().take(35).collect::<String>())
        .map(|line| line.trim_matches(['\u{258e}', ' ']).to_owned())
        .collect();
    assert!(shown.contains(name), "{shown}");
}

#[test]
fn a_file_saved_beside_a_filtered_sidebar_gets_its_mark() {
    use std::sync::{Arc, mpsc};
    use std::time::Duration;

    let (dir, mut tree) = sidebar(&["alpha.rs"]);
    let git = |args: &[&str]| {
        let status = std::process::Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(dir.path())
            .status();
        assert!(status.expect("git runs").success());
    };
    git(&["init", "-q"]);
    git(&["add", "."]);
    git(&["commit", "-qm", "one"]);
    let (woke, waiting) = mpsc::channel();
    tree.marks.set_wake(Arc::new(move || {
        let _ = woke.send(());
    }));
    let read = || {
        waiting
            .recv_timeout(Duration::from_secs(10))
            .expect("marks are ready");
    };
    let file = dir.path().join("alpha.rs");
    tree.filter_query = "alpha".to_owned();
    tree.refresh();
    read();
    assert_eq!(tree.marks.of(&file), None);

    fs::write(&file, "changed\n").unwrap();
    tree.reread();

    read();
    assert!(tree.marks.of(&file).is_some());
}

#[test]
fn the_command_line_leaves_a_sidebar_open_and_closes_the_box() {
    let (_dir, mut tree) = sidebar(&["alpha.rs"]);
    assert!(tree.release_keys());
    assert!(tree.is_open() && !tree.has_focus());

    tree.set_sidebar(None);
    assert!(tree.has_focus());
    assert!(tree.release_keys());
    assert!(!tree.is_open());
}

#[test]
fn a_theme_picks_the_color_of_the_letters_a_filter_found() {
    let (_dir, mut tree) = sidebar(&["alpha.rs", "beta.rs"]);
    tree.filter_query = "eta".to_owned();
    tree.refresh();
    let found_fg = |theme: &UiTheme| {
        let mut grid = CellGrid::new(80, 24);
        tree.render_into_grid(&mut grid, theme);
        let row = (0..24).find(|&row| grid.row_text(row).contains("beta.rs"));
        let row = row.unwrap();
        let text = grid.row_text(row);
        let col = text.chars().position(|c| c == 'e').unwrap();
        grid.get(row, u16::try_from(col).unwrap()).unwrap().fg
    };
    let mut theme = UiTheme::default();
    let on_row = |theme: &UiTheme, own| ruvi_tui::ui::BlockRow::selected(theme).found_fg(own);
    assert_eq!(found_fg(&theme), on_row(&theme, theme.float_border_fg));
    let purple = Color::Rgb(0x9A, 0x01, 0xA7);
    theme.boxes.match_fg = Some(purple);
    assert_eq!(found_fg(&theme), on_row(&theme, purple));
}
