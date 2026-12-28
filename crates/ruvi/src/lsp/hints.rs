//! Asks the servers for the inlay hints of open files and hands the answers
//! to the editor (`inlay_hints`, `<leader>uh`).

use std::collections::BTreeMap;

use compact_str::CompactString;
use ruvi_core::coords::ByteIdx;
use ruvi_core::display_map::InlaySpan;
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::tx::BufferVersion;
use ruvi_protocols::lsp::inlay::{InlayReply, InlayRequest};
use ruvi_protocols::lsp::progress::{ProgressEvent, ProgressKind};
use ruvi_protocols::lsp::sync::SyncCommand;

use super::sync::LspSync;

/// The command `<leader>uh` runs.
pub const TOGGLE_COMMAND: &str = "lsp.inlay_hints_toggle";

/// The buffer version each file was last asked about.
#[derive(Debug, Default)]
pub(super) struct HintRequests {
    asked: BTreeMap<BufferId, BufferVersion>,
}

impl HintRequests {
    /// Asks again about every file (its servers changed or finished loading).
    pub(super) fn forget(&mut self) {
        self.asked.clear();
    }

    pub(super) fn on_progress(&mut self, event: &ProgressEvent) {
        // Servers answer with little or nothing while they index.
        if matches!(event.kind, ProgressKind::End { .. }) {
            self.forget();
        }
    }
}

impl LspSync {
    /// Asks about files whose text changed, and takes the hints off the ones
    /// that no longer show them. Returns whether the screen changed.
    pub(super) fn request_inlay_hints(&mut self, editor: &mut EditorState, typing: bool) -> bool {
        let mut changed = false;
        let ids: Vec<BufferId> = editor.buffer_ids().collect();
        for id in ids {
            let Some(buf) = editor.buffer(id) else {
                continue;
            };
            let version = buf.version();
            if !editor.inlay_hints_wanted(id) {
                self.hints.asked.remove(&id);
                if !buf.inlays().spans().is_empty() {
                    changed |= editor.set_inlay_hints(id, version, Vec::new());
                }
                continue;
            }
            // Like diagnostics, hints wait until Insert mode ends.
            if typing || self.hints.asked.get(&id) == Some(&version) {
                continue;
            }
            let Some(doc) = self.tracker.docs.get(&id) else {
                continue;
            };
            self.handle.send(SyncCommand::InlayHints(InlayRequest {
                path: doc.path.clone(),
                version,
                text: buf.rope().clone(),
            }));
            self.hints.asked.insert(id, version);
        }
        changed
    }

    /// Puts an answer on its buffer.
    pub(super) fn finish_inlay_hints(
        &mut self,
        editor: &mut EditorState,
        reply: InlayReply,
    ) -> bool {
        let Some(hints) = reply.hints else {
            return false;
        };
        let Some((&id, _)) = self
            .tracker
            .docs
            .iter()
            .find(|(_, doc)| doc.path == reply.path)
        else {
            return false;
        };
        if !editor.inlay_hints_wanted(id) {
            return false;
        }
        let spans = hints
            .into_iter()
            .map(|hint| InlaySpan {
                pos: ByteIdx(hint.byte),
                text: CompactString::from(hint.text),
            })
            .collect();
        editor.set_inlay_hints(id, reply.version, spans)
    }
}
