//! What is remembered between sessions: reading it at startup, erasing what
//! `[history]` turns off and writing the rest on quit (decision 0049).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use ruvi_core::editor::EditorState;
use ruvi_core::persistence::{
    BREAKPOINTS_EXTENSION, Keep, PersistencePaths, PersistentState, Stored, UNDO_EXTENSION,
    load_breakpoints, prune_files, save_breakpoints, unix_now_secs,
};

use crate::config::history::{HistoryConfig, is_readable};

/// The saved histories of one run. It reads, writes and erases nothing until
/// it knows what `config.toml` says.
#[derive(Debug, Default)]
pub(crate) struct History {
    known: bool,
    keep: Keep,
    paths: Option<PersistencePaths>,
    /// What the disk held when last read or written.
    disk: Stored,
    /// Files opened or saved in this run.
    used: BTreeSet<PathBuf>,
    /// The project whose breakpoints are kept.
    project: PathBuf,
}

impl History {
    /// Reads the histories that are on, and erases the others and what expired.
    pub(crate) fn start(
        config: &HistoryConfig,
        config_file: Option<&Path>,
        paths: Option<PersistencePaths>,
    ) -> Self {
        let mut history = Self {
            paths,
            ..Self::default()
        };
        history.apply(config, config_file);
        history
    }

    /// The entries that were on disk, to start the session with.
    pub(crate) fn loaded(&self) -> PersistentState {
        self.disk.state.clone()
    }

    /// Gives `editor` the breakpoints saved for `project`.
    pub(crate) fn restore_breakpoints(&mut self, project: &Path, editor: &mut EditorState) {
        project.clone_into(&mut self.project);
        let Some(paths) = self.breakpoint_paths() else {
            return;
        };
        match load_breakpoints(paths, project) {
            Ok(files) => editor.add_saved_breakpoints(files),
            Err(err) => log::warn!("saved breakpoints not read: {err}"),
        }
    }

    /// Writes the breakpoints of `editor`, if they are kept.
    pub(crate) fn save_breakpoints(&self, editor: &EditorState) {
        if let Some(paths) = self.breakpoint_paths()
            && let Err(err) = save_breakpoints(paths, &self.project, &editor.breakpoints())
        {
            log::warn!("breakpoints not saved: {err}");
        }
    }

    fn breakpoint_paths(&self) -> Option<&PersistencePaths> {
        let on = self.known && self.keep.breakpoints.is_some();
        self.paths.as_ref().filter(|_| on)
    }

    /// Takes the settings of a reloaded `config.toml`, and forgets in `state`
    /// the histories it turns off, so that turning them on again does not
    /// bring them back.
    pub(crate) fn configure(
        &mut self,
        config: &HistoryConfig,
        config_file: Option<&Path>,
        state: &mut PersistentState,
    ) {
        self.apply(config, config_file);
        if !self.known {
            return;
        }
        let keep = &self.keep;
        if keep.commands.is_none() {
            state.command_history.clear();
        }
        if keep.search.is_none() {
            state.search_history.clear();
        }
        if keep.files.is_none() {
            state.mru_files.clear();
        }
        if keep.marks.is_none() {
            state.global_marks.clear();
        }
        if keep.cursors.is_none() {
            state.last_cursors.clear();
        }
    }

    /// Notes that the file at `path` was opened or saved.
    pub(crate) fn used(&mut self, path: PathBuf) {
        self.used.insert(path);
    }

    /// Writes what `[history]` keeps of `state`.
    pub(crate) fn save(&mut self, state: &PersistentState) {
        self.write(Some(state));
    }

    fn apply(&mut self, config: &HistoryConfig, config_file: Option<&Path>) {
        if !config_file.is_none_or(is_readable) {
            return;
        }
        self.known = true;
        self.keep = config.keep();
        if let Some(paths) = &self.paths {
            self.disk = Stored::read(paths);
        }
        self.write(None);
    }

    /// Writes `state`, or with none only trims what is already on disk.
    fn write(&mut self, state: Option<&PersistentState>) {
        let Some(paths) = self.paths.as_ref().filter(|_| self.known) else {
            return;
        };
        let state = state.unwrap_or(&self.disk.state);
        let next = self
            .disk
            .keeping(state, &self.used, &self.keep, unix_now_secs());
        if let Err(err) = next.write(paths, &self.disk) {
            log::warn!("history not written: {err}");
        }
        for (dir, extension, keep) in [
            (&paths.undo_dir, UNDO_EXTENSION, self.keep.undo),
            (
                &paths.breakpoints_dir,
                BREAKPOINTS_EXTENSION,
                self.keep.breakpoints,
            ),
        ] {
            if let Err(err) = prune_files(dir, extension, keep, SystemTime::now()) {
                log::warn!("what expired in {} not erased: {err}", dir.display());
            }
        }
        self.disk = next;
    }
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
