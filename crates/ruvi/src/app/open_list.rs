//! The list of open files (`<leader><leader>`): what the picker shows, and
//! closing a file from it.

use std::path::Path;

use crate::app::services::finish_open_file;
use crate::features::picker::{self, OpenEntry, Picker};
use crate::*;

/// Command that lists the open files.
const COMMAND: &str = "picker.buffers";

/// Whether `id` is the list this module opens.
pub(crate) fn is_command(id: &str) -> bool {
    id == COMMAND
}

fn entries(editor: &EditorState) -> Vec<OpenEntry> {
    editor
        .open_files_by_use()
        .into_iter()
        .filter_map(|id| {
            let buffer = editor.buffer(id)?;
            Some(OpenEntry {
                id,
                path: buffer.path().cloned(),
                unsaved: buffer.is_dirty(),
            })
        })
        .collect()
}

/// Opens the open files in the picker.
pub(crate) fn open(editor: &EditorState, services: &mut RuntimeServices) {
    let tab_root = services
        .externals
        .as_ref()
        .and_then(|ext| ext.active_tab_root(editor))
        .map(Path::to_path_buf);
    services.plugins.load(picker::PLUGIN_NAME);
    if let Some(picker) = services.plugins.get_mut::<Picker>() {
        picker.follow_tab_root(tab_root.as_deref());
        picker.open_files(entries(editor));
    }
}

/// Closes file `id` for the list. A saved one goes and the list stays; for
/// unsaved changes the list gives way to the question.
pub(crate) fn close(
    id: BufferId,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    grid: &CellGrid,
    services: &mut RuntimeServices,
) {
    modal.close_listed_file(id, editor);
    let asks = editor.confirm_prompt().is_some();
    if let Some(picker) = services.plugins.get_mut::<Picker>() {
        if asks {
            picker.close();
        } else {
            picker.refresh_open_files(entries(editor));
        }
    }
    finish_open_file(editor, modal, config, grid, services);
    super::save_question::ask(editor, modal, services);
}

#[cfg(test)]
#[path = "open_list_tests.rs"]
mod tests;
