//! What the servers change when a file or folder is renamed in the file tree.

use ruvi_core::editor::EditorState;
use ruvi_protocols::lsp::refactor::{EditPlan, RefactorOutcome};
use ruvi_protocols::lsp::sync::SyncCommand;
use ruvi_protocols::lsp::will_rename::PathRename;

use super::sync::LspSync;

/// The rename that waits for the servers.
#[derive(Debug, Default)]
pub(super) enum PendingPathRename {
    #[default]
    None,
    Asked(PathRename),
    Answered(PathRename, RefactorOutcome),
}

impl LspSync {
    /// Asks the servers that run where `rename` is. `false` when there is
    /// none, so nothing will answer.
    ///
    /// # Errors
    /// A message when another rename still waits for its answer.
    pub(crate) fn ask_path_rename(
        &mut self,
        editor: &EditorState,
        rename: &PathRename,
    ) -> Result<bool, String> {
        if let PendingPathRename::Asked(other) = &self.path_rename {
            let name = other.old.file_name().unwrap_or(other.old.as_os_str());
            return Err(format!("Still renaming {}", name.display()));
        }
        let running = self.handle.status().running;
        if !running
            .iter()
            .any(|(key, _)| rename.old.starts_with(&key.root))
        {
            return Ok(false);
        }
        // Their answer is about the text they have.
        for command in self.tracker.poll(editor) {
            self.handle.send(command);
        }
        self.handle.send(SyncCommand::WillRename(rename.clone()));
        self.path_rename = PendingPathRename::Asked(rename.clone());
        Ok(true)
    }

    /// Takes the answer to the rename that waits for it.
    pub(super) fn path_rename_answered(&mut self, rename: PathRename, outcome: RefactorOutcome) {
        if matches!(&self.path_rename, PendingPathRename::Asked(asked) if *asked == rename) {
            self.path_rename = PendingPathRename::Answered(rename, outcome);
        }
    }

    /// The rename that the servers answered, once.
    pub(crate) fn take_path_rename(&mut self) -> Option<(PathRename, RefactorOutcome)> {
        match std::mem::take(&mut self.path_rename) {
            PendingPathRename::Answered(rename, outcome) => Some((rename, outcome)),
            waiting => {
                self.path_rename = waiting;
                None
            }
        }
    }

    /// Makes the edits of the servers, after `rename` happened. Returns what
    /// to tell the user.
    pub(crate) fn apply_path_rename(
        &self,
        editor: &mut EditorState,
        rename: &PathRename,
        outcome: RefactorOutcome,
    ) -> Option<String> {
        let name = rename.new.file_name().unwrap_or(rename.new.as_os_str());
        let done = format!("Renamed to {}", name.display());
        let why = match outcome {
            RefactorOutcome::Edit(plan) => {
                match self.apply_edits(editor, &moved_plan(plan, rename)) {
                    Ok(applied) => return Some(applied.summary(&done)),
                    Err(why) => why,
                }
            }
            RefactorOutcome::Failed(why) => why,
            _ => return None,
        };
        Some(format!(
            "{done}, but the code that names it is as before: {why}"
        ))
    }
}

/// `plan` for the paths after `rename`: the servers know those before it.
fn moved_plan(mut plan: EditPlan, rename: &PathRename) -> EditPlan {
    for file in &mut plan.files {
        if let Some(path) = rename.moved(&file.path) {
            file.path = path;
        }
    }
    plan.versions = std::mem::take(&mut plan.versions)
        .into_iter()
        .map(|(path, version)| (rename.moved(&path).unwrap_or(path), version))
        .collect();
    plan
}
