//! Closing old files by itself (`max_file_tabs`, decision 0158).

use super::auto_save::is_free;
use crate::*;

/// Closes the files used longest ago when more than `max_file_tabs` are open.
/// Returns whether the screen changed.
pub(crate) fn tick(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    grid: &CellGrid,
    services: &mut RuntimeServices,
) -> bool {
    let limit = config.max_file_tabs;
    if limit == 0 || !is_free(editor, modal, services) || !editor.close_old_files(limit) {
        return false;
    }
    sync_buffer_services(editor, modal, services, config);
    // The bar of tabs may be gone.
    if viewports_need_sync(editor, grid.width(), grid.height()) {
        sync_viewport(editor, grid.width(), grid.height());
    }
    true
}

#[cfg(test)]
mod tests {
    use ruvi_core::coords::ByteIdx;
    use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};

    use super::*;

    /// Three files open, and how many are left after a turn of the loop.
    fn left(limit: usize, keys: &str) -> usize {
        let dir = tempfile::tempdir().unwrap();
        let mut editor = EditorState::new();
        for name in ["a", "b", "c"] {
            let path = dir.path().join(name);
            std::fs::write(&path, "text\n").unwrap();
            editor.open_file(&path).unwrap();
            // A file that was edited is no preview, so the next one leaves it.
            let edit = Edit::new(ByteIdx(0), ByteIdx(0), "x");
            let changes = ChangeSet::single(edit, editor.active_buffer().rope()).unwrap();
            let tx = Transaction::new(changes, None, None, None, TxOrigin::User);
            editor.commit_active(tx).unwrap();
            editor.save_active(None, false).unwrap();
        }
        let mut modal = ModalEngine::new();
        for key in keys.chars() {
            let key = KeyPress::new(ModalKeyCode::Char(key), ModalKeyModifiers::default());
            modal.handle_key(key, &build_scope_context(&editor));
        }
        let config = RuviConfig {
            max_file_tabs: limit,
            ..RuviConfig::default()
        };
        let mut services = RuntimeServices::bare(PluginHost::new());
        let grid = CellGrid::new(80, 24);
        tick(&mut editor, &mut modal, &config, &grid, &mut services);
        editor.tab_count()
    }

    #[test]
    fn old_files_close_only_with_a_limit_and_nothing_half_typed() {
        assert_eq!(left(RuviConfig::default().max_file_tabs, ""), 3);
        assert_eq!(left(2, "d"), 3);
        assert_eq!(left(2, ""), 2);
    }
}
