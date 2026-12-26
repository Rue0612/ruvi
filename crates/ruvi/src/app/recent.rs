//! The recently used files: keeping their order, and listing them
//! (`<leader>s.`).

use std::path::{Path, PathBuf};

use ruvi_core::persistence::PersistentState;

use crate::app::history::History;

use crate::features::picker::{self, Picker};
use crate::*;

/// Command that lists the recently used files.
const RECENT_COMMAND: &str = "picker.recent";
/// Said when the list is asked for and no file names are kept.
const OFF_MESSAGE: &str =
    "Recent files are off: set enabled = true under [history.files] in config.toml";

/// The buffer noted last, so that a file moves to the front of the recent ones
/// when it is gone back to, and the disk is only asked then.
#[derive(Debug, Default)]
pub(crate) struct LastUsed(Option<(BufferId, Option<PathBuf>)>);

impl LastUsed {
    /// Records the file of the active buffer in `state` as just used.
    pub(crate) fn note(
        &mut self,
        editor: &EditorState,
        state: &mut PersistentState,
        history: &mut History,
    ) {
        let id = editor.active_buffer_id();
        let path = editor.active_buffer().path();
        if self
            .0
            .as_ref()
            .is_some_and(|(last, p)| *last == id && p.as_ref() == path)
        {
            return;
        }
        self.0 = Some((id, path.cloned()));
        if let Some(path) = path {
            let path = normalize_watch_path(path);
            history.used(path.clone());
            state.record_mru(path);
        }
    }
}

/// The files of `mru` that still exist, without the one being edited.
fn recent_files(mru: &[PathBuf], current: Option<&Path>) -> Vec<PathBuf> {
    let current = current.map(normalize_watch_path);
    mru.iter()
        .filter(|path| Some(*path) != current.as_ref() && path.is_file())
        .cloned()
        .collect()
}

/// Whether `id` is the list this module opens.
pub(crate) fn is_list_command(id: &str) -> bool {
    id == RECENT_COMMAND
}

/// Opens the recent files in the picker. Returns the message to show instead,
/// when `[history.files]` is off.
pub(crate) fn open_list(
    editor: &EditorState,
    services: &mut RuntimeServices,
    config: &RuviConfig,
) -> Option<&'static str> {
    if !config.history.files.enabled {
        return Some(OFF_MESSAGE);
    }
    let tab_root = services
        .externals
        .as_ref()
        .and_then(|ext| ext.active_tab_root(editor))
        .map(Path::to_path_buf);
    services.plugins.load(picker::PLUGIN_NAME);
    let picker = services.plugins.get_mut::<Picker>()?;
    picker.follow_tab_root(tab_root.as_deref());
    let current = editor.active_buffer().path().map(PathBuf::as_path);
    picker.open_recent(recent_files(&services.persistent_state.mru_files, current));
    None
}

#[cfg(test)]
#[path = "recent_tests.rs"]
mod tests;
