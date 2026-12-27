#![forbid(unsafe_code)]
//! Regression tests for cancel-by-default file tree delete confirmation.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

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

use file_tree::{FileTree, FileTreeOutcome, TrashBackend};
use ruvi_core::editor::FloatId;
use ruvi_modal::keymap_spec::{BindEnv, register_defaults};
use ruvi_modal::{KeyCode, KeyModifiers, KeyPress, KeymapRegistry, ModalEngine};
use ruvi_tui::ui::{CellGrid, UiTheme};
use tempfile::tempdir;

fn bind_file_tree_keymaps(registry: &mut KeymapRegistry, float_id: FloatId) {
    let popup = |name: &str| (name == file_tree::CONTEXT).then_some(float_id);
    let env = BindEnv {
        popup: &popup,
        is_command: None,
    };
    register_defaults(registry, file_tree::KEYS_GLOBAL, &env);
    register_defaults(registry, file_tree::KEYS_POPUP, &env);
}

struct RecordingTrash(Arc<Mutex<Vec<PathBuf>>>);

impl TrashBackend for RecordingTrash {
    fn trash(&self, path: &Path) -> Result<(), String> {
        self.0.lock().unwrap().push(path.to_path_buf());
        fs::remove_file(path).map_err(|e| e.to_string())
    }
}

#[test]
fn delete_confirm_cancels_on_enter_and_ignores_modified_y() {
    let dir = tempdir().unwrap();
    let keep = dir.path().join("keep.txt");
    fs::write(&keep, "safe").unwrap();

    let mut modal = ModalEngine::new();
    let float_id = FloatId(7);
    bind_file_tree_keymaps(modal.registry_mut(), float_id);

    let log = Arc::new(Mutex::new(Vec::new()));
    let mut tree = FileTree::new(dir.path().to_path_buf(), float_id, false);
    tree.set_trash_backend(Box::new(RecordingTrash(Arc::clone(&log))));
    tree.open(None);

    let _ = tree.handle_popup_key(KeyPress::char('d'), modal.registry());
    assert!(tree.is_prompt_active());

    let mut grid = CellGrid::new(60, 16);
    tree.render_into_grid(&mut grid, &UiTheme::default());
    assert!(grid.snapshot_text().contains("Trash keep.txt? [y/N]"));

    // Modified `y` / `Y` must not trigger deletion.
    for key in [
        KeyPress::new(KeyCode::Char('y'), KeyModifiers::CTRL),
        KeyPress::new(KeyCode::Char('y'), KeyModifiers::ALT),
        KeyPress::new(KeyCode::Char('Y'), KeyModifiers::CTRL),
        KeyPress::new(KeyCode::Char('Y'), KeyModifiers::ALT),
    ] {
        assert_eq!(tree.handle_prompt_key(key), FileTreeOutcome::None);
        assert!(tree.is_prompt_active());
    }

    // `Enter` cancels without deleting.
    let outcome = tree.handle_prompt_key(KeyPress::new(KeyCode::Enter, KeyModifiers::NONE));
    assert_eq!(outcome, FileTreeOutcome::None);
    assert!(!tree.is_prompt_active());
    assert_eq!(tree.status_message(), Some("Delete cancelled"));
    assert!(keep.exists());
    assert!(log.lock().unwrap().is_empty());

    // Unmodified `Y` confirms and deletes.
    let _ = tree.handle_popup_key(KeyPress::char('d'), modal.registry());
    let outcome = tree.handle_prompt_key(KeyPress::char('Y'));
    assert_eq!(outcome, FileTreeOutcome::Deleted(keep.clone()));
    assert!(!keep.exists());
    assert_eq!(log.lock().unwrap().as_slice(), &[keep]);
}
