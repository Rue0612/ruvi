//! Whether a project's own language servers may answer in the library files
//! that `gd` opens (decision 0136).

use std::path::{Path, PathBuf};

use ruvi_core::editor::EditorState;
use ruvi_core::overlays::{DialogChoice, DialogKind, DialogSnapshot};
use ruvi_protocols::lsp::WorkspaceTrust;
use ruvi_protocols::lsp::refactor::EditPlan;

use super::refactor::{Applied, apply_plan};
use super::sync::LspSync;
use super::trust::NOT_NOW_CHOICE;

/// What `:trust` takes to ask about the libraries again.
pub(super) const LIBRARIES_ARG: &str = "libraries";
const NO_PROJECT: &str = "No language server runs in this project";

/// The question, asked once per project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct LibraryPrompt {
    /// The project's folder.
    pub(super) root: PathBuf,
    /// The server and the library file it led to. `None` when the user asked
    /// for the question.
    pub(super) opened: Option<(String, PathBuf)>,
}

impl LibraryPrompt {
    pub(super) fn dialog(&self) -> DialogSnapshot {
        let project = self.root.display();
        let (title, text) = if let Some((server, file)) = &self.opened {
            (
                format!("Let {server} read libraries?"),
                format!(
                    "{} is outside this project. The {server} already running for {project} \
                     can answer there too.",
                    file.file_name().unwrap_or(file.as_os_str()).display()
                ),
            )
        } else {
            (
                "Let language servers read libraries?".to_owned(),
                format!(
                    "The ones already running for {project} can answer in the library files \
                     that they lead you to."
                ),
            )
        };
        DialogSnapshot::new(
            title,
            vec![
                text,
                "Nothing new starts. Ruvi keeps your answer for this project.".to_owned(),
            ],
            vec![
                DialogChoice::approve("Allow for this project"),
                DialogChoice::new("Don't allow", Some('n')),
            ],
            NOT_NOW_CHOICE,
        )
        .of_kind(DialogKind::Caution)
    }
}

impl LspSync {
    /// `:trust libraries`: asks again about the project of the active file, or
    /// of the current folder when a library file is active.
    pub(super) fn ask_libraries(&mut self, editor: &EditorState) -> String {
        let file = editor.active_buffer().path();
        let file = file.and_then(|path| std::path::absolute(path).ok());
        let folder = std::env::current_dir().ok();
        let running = self.handle.status().running;
        let root_of = |path: &Path| {
            let roots = running.iter().map(|(key, _)| &key.root);
            let around = roots.filter(|root| path.starts_with(root) && self.gate.is_trusted(root));
            around.max_by_key(|root| root.components().count()).cloned()
        };
        let mut places = [file, folder].into_iter().flatten();
        let Some(root) = places.find_map(|path| root_of(&path)) else {
            return NO_PROJECT.to_owned();
        };
        self.prompts.ask_libraries_again(root);
        String::new()
    }

    /// Saves the answer and tells the servers about the open files again.
    pub(super) fn set_libraries(&mut self, root: &Path, allowed: bool) -> String {
        let saved = self.change_trust(|roots| roots.set_libraries(root, allowed));
        self.tracker.forget_all();
        let answer = if allowed {
            "Language servers read the libraries of this project"
        } else {
            "Language servers stay out of the libraries of this project"
        };
        match saved {
            Ok(()) => format!("{answer} (:trust {LIBRARIES_ARG} asks again)"),
            Err(err) => format!("{answer}, for this session only: {err}"),
        }
    }

    /// Applies the edits of a server. Nothing changes when one of the files is
    /// outside the folders the user trusts, such as a library's.
    pub(super) fn apply_edits(
        &self,
        editor: &mut EditorState,
        plan: &EditPlan,
    ) -> Result<Applied, String> {
        let mut files = plan.files.iter();
        if let Some(file) = files.find(|file| !self.gate.may_edit(&file.path)) {
            let path = file.path.display();
            return Err(format!("{path} is outside the folders you trust"));
        }
        apply_plan(editor, plan)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use ruvi_protocols::lsp::PositionEncoding;
    use ruvi_protocols::lsp::lsp_types::{Position, Range, TextEdit};
    use ruvi_protocols::lsp::refactor::FileEdits;
    use ruvi_protocols::lsp::sync::SyncHandle;

    use super::*;

    fn sync_in(dir: &Path) -> LspSync {
        let handle = SyncHandle::spawn(Box::new(|| (Vec::new(), Arc::new(|_: &Path| true) as _)));
        let mut sync = LspSync::for_tests(handle.unwrap());
        sync.save_trust_in(&dir.join("trusted_roots.toml"));
        sync
    }

    #[test]
    fn edits_apply_only_when_all_their_files_are_trusted() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        std::fs::create_dir(&project).unwrap();
        let (own, library) = (project.join("main.rs"), dir.path().join("lib.rs"));
        for file in [&own, &library] {
            std::fs::write(file, "a\n").unwrap();
        }
        let mut sync = sync_in(dir.path());
        sync.trust(&project);
        let edit = |path: &Path| FileEdits {
            path: path.to_path_buf(),
            edits: vec![TextEdit::new(
                Range::new(Position::new(0, 0), Position::new(0, 1)),
                "b".to_owned(),
            )],
        };
        let plan = |files| EditPlan {
            files,
            encoding: PositionEncoding::Utf8,
            versions: BTreeMap::new(),
        };
        let mut editor = EditorState::new();
        editor.open_file(&own).unwrap();
        let text = |editor: &EditorState| editor.active_buffer().rope().to_string();

        let both = plan(vec![edit(&own), edit(&library)]);
        let why = sync.apply_edits(&mut editor, &both).unwrap_err();
        assert!(why.contains("lib.rs is outside"), "{why}");
        assert_eq!(text(&editor), "a\n");
        sync.apply_edits(&mut editor, &plan(vec![edit(&own)]))
            .unwrap();
        assert_eq!(text(&editor), "b\n");
        sync.shutdown();
    }

    #[test]
    fn a_no_is_preselected_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let mut sync = sync_in(dir.path());
        sync.trust(dir.path());
        let prompt = LibraryPrompt {
            root: dir.path().to_path_buf(),
            opened: Some(("ra".to_owned(), PathBuf::from("/libs/lib.rs"))),
        };
        sync.prompts.push_libraries(prompt.clone());
        sync.prompts.push_libraries(prompt);
        let dialog = sync.take_prompt().unwrap();
        assert_eq!(dialog.selected, NOT_NOW_CHOICE);
        assert!(
            sync.answer_trust(NOT_NOW_CHOICE)
                .unwrap()
                .contains("stay out")
        );
        assert_eq!(sync.gate.reads_libraries(dir.path()), Some(false));
        assert!(sync.take_prompt().is_none(), "asked twice");
        sync.prompts.ask_libraries_again(dir.path().to_path_buf());
        assert!(sync.take_prompt().is_some());
        sync.shutdown();
    }
}
