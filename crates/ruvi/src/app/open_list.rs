//! The list of open tabs (`<leader><leader>`): what the picker shows, and
//! closing a tab from it.

use std::path::Path;

use ruvi_core::editor::TabId;
use ruvi_modal::{ConfirmChoice, ExCommand};

use crate::app::services::finish_open_file;
use crate::features::picker::{self, Picker};
use crate::*;

/// Command that lists the open tabs.
const COMMAND: &str = "picker.buffers";

/// Whether `id` is the list this module opens.
pub(crate) fn is_command(id: &str) -> bool {
    id == COMMAND
}

/// Opens the open tabs in the picker.
pub(crate) fn open(editor: &EditorState, services: &mut RuntimeServices) {
    let tab_root = services
        .externals
        .as_ref()
        .and_then(|ext| ext.active_tab_root(editor))
        .map(Path::to_path_buf);
    services.plugins.load(picker::PLUGIN_NAME);
    if let Some(picker) = services.plugins.get_mut::<Picker>() {
        picker.follow_tab_root(tab_root.as_deref());
        picker.open_tabs(editor.open_tabs_by_use());
    }
}

/// Brings the list up to date, when it is showing.
pub(crate) fn refresh(editor: &mut EditorState, services: &mut RuntimeServices) {
    if let Some(picker) = services.plugins.get_mut::<Picker>() {
        if let Some(back) = picker.take_return_tab() {
            editor.switch_tab(back);
        }
        picker.refresh_open_tabs(editor.open_tabs_by_use());
    }
}

/// Closes `tab` as a click on its mark does. The last tab keeps its place,
/// with an empty file.
fn close_tab(tab: TabId, editor: &mut EditorState, modal: &mut ModalEngine) {
    if editor.tab_count() > 1 {
        // The only error is the last tab, ruled out here.
        let _ = modal.close_tab(tab, editor);
    } else {
        modal.close_listed_file(editor.active_buffer_id(), editor);
    }
}

/// Closes `tab` for the list, saving its file first when `save` says so. A
/// question takes the list's place.
pub(crate) fn close(
    tab: TabId,
    save: bool,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    grid: &CellGrid,
    services: &mut RuntimeServices,
) {
    let back = editor.active_tab_id();
    close_tab(tab, editor, modal);
    let asks = editor.confirm_prompt().is_some();
    // Saving is the answer to that question, given by the key. A file without
    // a name can't be saved, so it is asked about.
    let save_now = asks && save && editor.active_buffer().path().is_some();
    if save_now {
        let answer = ExCommand::AnswerConfirm(ConfirmChoice::Save);
        services.dialog.answered = Some(Action::RunEx(answer));
        // Saving took the user to that tab; they were only looking at the list.
        if let Some(picker) = services.plugins.get_mut::<Picker>() {
            picker.return_after_close(back);
        }
    } else if asks {
        if let Some(picker) = services.plugins.get_mut::<Picker>() {
            picker.close();
        }
    } else {
        refresh(editor, services);
    }
    finish_open_file(editor, modal, config, grid, services);
    if !save_now {
        super::save_question::ask(editor, modal, services);
    }
}

#[cfg(test)]
#[path = "open_list_tests.rs"]
mod tests;
