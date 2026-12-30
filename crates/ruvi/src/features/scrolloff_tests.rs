//! Regression tests: the file picker and the file tree keep the editor's
//! `scrolloff` around the selection (`ruvi_core::list_scroll`), like Neovim,
//! instead of letting it reach the last visible row.

use crate::config::RuviConfig;
use crate::features::{FileTree, file_tree, picker};
use crate::plugin::PluginHost;
use ruvi_core::editor::{EditorState, FloatId, MemoryClipboard};
use ruvi_modal::{CommandId, KeyCode, KeyModifiers, KeyPress, KeymapRegistry};
use ruvi_tui::ui::KeyModifiers as MouseModifiers;
use ruvi_tui::ui::{CellGrid, MouseButton, MouseEvent, MouseKind, UiTheme};
use std::fs;
use std::path::Path;

/// Rue's `scrolloff` (nvim-spec/options.md), also the option's default.
const SO: usize = 10;
/// Files in the test project: more than either list shows at once.
const TOTAL: usize = 60;
/// Tall enough that both lists show more than `2 * SO + 1` rows.
const TERM: (u16, u16) = (100, 45);

fn project(dir: &Path) {
    for i in 0..TOTAL {
        fs::write(dir.join(format!("f{i:02}.txt")), "").unwrap();
    }
}

fn screen(host: &PluginHost) -> Vec<String> {
    let mut grid = CellGrid::new(TERM.0, TERM.1);
    host.render(&mut grid, &UiTheme::default());
    (0..TERM.1).map(|r| grid.row_text(r)).collect()
}

/// Rows of the rendered screen below the one that shows `name`, counting
/// only rows that show one of the project's files.
fn files_below(host: &PluginHost, name: &str) -> usize {
    let rows = screen(host);
    let at = rows.iter().position(|r| r.contains(name)).expect(name);
    rows[at + 1..].iter().filter(|r| r.contains(".txt")).count()
}

/// Screen cell `(column, row)` where `name` is drawn.
fn cell_of(host: &PluginHost, name: &str) -> (u16, u16) {
    let rows = screen(host);
    let row = rows.iter().position(|r| r.contains(name)).expect(name);
    let byte = rows[row].find(name).unwrap();
    let col = rows[row][..byte].chars().count();
    (u16::try_from(col).unwrap(), u16::try_from(row).unwrap())
}

#[test]
fn picker_keeps_scrolloff_rows_below_the_selection() {
    let dir = tempfile::tempdir().unwrap();
    project(dir.path());
    let (mut editor, registry) = (EditorState::new(), KeymapRegistry::new());
    let mut host = PluginHost::new();
    host.register(picker::plugin_spec(
        dir.path().to_path_buf(),
        false,
        crate::config::PickerLayout::default(),
        picker::Hooks::default(),
    ));
    let open = CommandId::new(picker::FILES_COMMAND);
    host.dispatch_command(&open, &editor, &registry, TERM);
    host.get_mut::<picker::Picker>().unwrap().wait_for_idle();
    let down = KeyPress::new(KeyCode::Down, KeyModifiers::NONE);
    for _ in 0..25 {
        host.handle_key(down, &editor, &registry, TERM);
    }
    assert_eq!(files_below(&host, "f25.txt"), SO);
    // Moving back up inside the window leaves the view where it is.
    let up = KeyPress::new(KeyCode::Up, KeyModifiers::NONE);
    host.handle_key(up, &editor, &registry, TERM);
    assert_eq!(files_below(&host, "f24.txt"), SO + 1);
    // The value comes from config.toml, through the editor's window options.
    let config: RuviConfig = toml::from_str("scrolloff = 0").unwrap();
    editor =
        EditorState::with_options(config.to_window_options(), Box::new(MemoryClipboard::new()));
    for _ in 0..12 {
        host.handle_key(down, &editor, &registry, TERM);
    }
    assert_eq!(files_below(&host, "f36.txt"), 0);
}

#[test]
fn file_tree_keeps_scrolloff_rows_below_the_selection() {
    let dir = tempfile::tempdir().unwrap();
    project(dir.path());
    let (editor, registry) = (EditorState::new(), KeymapRegistry::new());
    let mut host = PluginHost::new();
    let root = dir.path().to_path_buf();
    host.register(file_tree::plugin_spec(
        root,
        FloatId(1),
        false,
        std::sync::Arc::new(|| {}),
        std::sync::Arc::new(|_: &std::path::Path, _| Vec::new()),
        Box::new(crate::features::file_preview::FilePreview::new(
            std::sync::Arc::new(|| {}),
        )),
    ));
    let cmd = |name: &str| CommandId::new(name);
    host.dispatch_command(&cmd("file_tree.toggle"), &editor, &registry, TERM);
    for _ in 0..25 {
        host.dispatch_command(&cmd("file_tree.down"), &editor, &registry, TERM);
    }
    assert_eq!(files_below(&host, "f25.txt"), SO);
    host.dispatch_command(&cmd("file_tree.up"), &editor, &registry, TERM);
    assert_eq!(files_below(&host, "f24.txt"), SO + 1);
    // A click near the top selects without moving the list under the pointer.
    let (column, row) = cell_of(&host, "f09.txt");
    let kind = MouseKind::Down(MouseButton::Right);
    let modifiers = MouseModifiers::NONE;
    let click = MouseEvent {
        kind,
        column,
        row,
        modifiers,
    };
    host.handle_mouse(click, &editor, &registry, TERM);
    let tree = host.get_mut::<FileTree>().unwrap();
    assert!(tree.selected_path().unwrap().ends_with("f09.txt"));
    assert_eq!(cell_of(&host, "f09.txt"), (column, row));
}
