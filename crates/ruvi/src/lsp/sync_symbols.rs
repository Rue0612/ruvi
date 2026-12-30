//! The symbols of the active file (`gO`) and of the project (`gW`), which the
//! picker lists.

use ruvi_core::editor::EditorState;
use ruvi_protocols::lsp::project_symbols::{FindReply, FindRequest};
use ruvi_protocols::lsp::symbols::Symbol;
use ruvi_protocols::lsp::sync::SyncCommand;

use super::sync::LspSync;
use super::sync_actions::NO_SERVER;

/// Answers that wait for the picker.
#[derive(Debug, Default)]
pub(super) struct SymbolAnswers {
    pub(super) of_file: Option<Vec<Symbol>>,
    pub(super) of_project: Option<FindReply>,
}

impl LspSync {
    /// The symbols a server just gave for the active buffer, once.
    pub fn take_symbols(&mut self) -> Option<Vec<Symbol>> {
        self.symbols.of_file.take()
    }

    /// Why no server could search the project from the active buffer.
    pub fn cannot_find_symbols(&mut self, editor: &EditorState) -> Option<&'static str> {
        for command in self.tracker.poll(editor) {
            self.handle.send(command);
        }
        let known = self.tracker.docs.contains_key(&editor.active_buffer_id());
        (!known).then_some(NO_SERVER)
    }

    /// Searches `query` in the project of the active buffer. The answer comes
    /// with [`take_found_symbols`](Self::take_found_symbols).
    pub fn find_symbols(&mut self, editor: &EditorState, query: String) {
        let Some(doc) = self.tracker.docs.get(&editor.active_buffer_id()) else {
            self.symbols.of_project = Some(FindReply {
                query,
                found: Err(NO_SERVER.to_owned()),
            });
            return;
        };
        self.handle.send(SyncCommand::Find(FindRequest {
            path: doc.path.clone(),
            text: editor.active_buffer().rope().clone(),
            query,
        }));
    }

    /// The answer to the last [`find_symbols`](Self::find_symbols), once.
    pub fn take_found_symbols(&mut self) -> Option<FindReply> {
        self.symbols.of_project.take()
    }
}
