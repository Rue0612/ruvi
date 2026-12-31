//! Accepting an entry of the completion menu.
//!
//! Servers such as rust-analyzer give the import of a name only when asked
//! for that entry, and only for the text the list was made for. So the name
//! waits ([`Accepting`]) and goes in with its import, as one change. Until
//! then the event loop reads no keys ([`LspSync::is_accepting`]): they stay in
//! the terminal and come after the name (decision 0119).

use std::time::{Duration, Instant};

use ruvi_core::coords::{ByteIdx, CharIdx};
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::tx::{BufferVersion, ChangeSet, Edit, Transaction, TxOrigin};
use ruvi_modal::{ModalEngine, indent_step};
use ruvi_protocols::lsp::PositionEncoding;
use ruvi_protocols::lsp::completion::{Accept, accept};
use ruvi_protocols::lsp::lsp_types::{CompletionItem, CompletionItemTextEdit, Position, TextEdit};
use ruvi_protocols::lsp::position::byte_to_position;
use ruvi_protocols::lsp::resolve::{
    RESOLVE_TIMEOUT, ResolveReply, ResolveRequest, TOO_SLOW, is_unresolved,
};
use ruvi_protocols::lsp::sync::SyncCommand;

use super::menu::CompletionMenu;
use super::sync::LspSync;
use super::sync_paths::is_folder;

/// The accepted entry that waits for its import, if there is one.
#[derive(Debug, Default)]
pub(super) struct Accepting {
    waiting: Option<Waiting>,
    next_id: u64,
}

#[derive(Debug)]
struct Waiting {
    id: u64,
    item: CompletionItem,
    encoding: PositionEncoding,
    /// Where it was accepted; it goes nowhere else.
    place: Place,
    deadline: Instant,
    answer: Option<Result<Vec<TextEdit>, String>>,
}

type Place = (BufferId, BufferVersion, CharIdx);

fn place(editor: &EditorState) -> Place {
    let version = editor.active_buffer().version();
    (editor.active_buffer_id(), version, editor.cursor())
}

impl Accepting {
    /// Keeps the server's answer for [`LspSync::accept_tick`].
    pub(super) fn answer(&mut self, reply: ResolveReply) {
        if let Some(waiting) = self.waiting.as_mut().filter(|w| w.id == reply.id) {
            waiting.answer = Some(reply.edits);
        }
    }
}

impl LspSync {
    /// Accepts the selected entry and closes the menu. The entry goes in at
    /// the cursor now, or with its import once the server gives it.
    pub(super) fn accept_completion(
        &mut self,
        editor: &mut EditorState,
        modal: &mut ModalEngine,
    ) -> bool {
        let Some(menu) = self.completion.menu.take() else {
            return false;
        };
        editor.set_completion_menu(None);
        let Some(entry) = menu.selected() else {
            return true;
        };
        if !self.ask_import(editor, &menu, &entry.item) {
            self.insert_entry(editor, modal, &entry.item, menu.encoding);
            if is_folder(&menu) {
                // Its entries come next.
                self.completion.last_asked = None;
            }
        }
        true
    }

    /// Asks the server for the import of `item`. Returns whether there is
    /// something to wait for.
    fn ask_import(
        &mut self,
        editor: &EditorState,
        menu: &CompletionMenu,
        item: &CompletionItem,
    ) -> bool {
        let Some((server, made_for)) = menu.made_by.as_ref().filter(|_| is_unresolved(item)) else {
            return false;
        };
        for command in self.tracker.poll(editor) {
            self.handle.send(command);
        }
        let Some(doc) = self.tracker.docs.get(&menu.buffer) else {
            return false;
        };
        let place = place(editor);
        let (buffer, version, cursor) = place;
        let rope = editor.active_buffer().rope();
        self.accepting.next_id += 1;
        let id = self.accepting.next_id;
        self.handle
            .send(SyncCommand::Resolve(Box::new(ResolveRequest {
                id,
                path: doc.path.clone(),
                version,
                text: rope.clone(),
                byte: rope.char_to_byte(cursor.0.min(rope.len_chars())),
                server: server.clone(),
                item: item.clone(),
                outdated: menu.incomplete && *made_for != version,
            })));
        self.accepting.waiting = Some(Waiting {
            id,
            item: item.clone(),
            encoding: menu.encoding,
            place,
            deadline: Instant::now() + RESOLVE_TIMEOUT,
            answer: None,
        });
        // No menu opens meanwhile.
        self.completion.pending = None;
        self.completion.last_asked = Some((buffer, version));
        true
    }

    /// How long the accepted entry may still wait for its import. `None` when
    /// none waits.
    #[must_use]
    pub fn accept_wait(&self, now: Instant) -> Option<Duration> {
        let waiting = self.accepting.waiting.as_ref()?;
        Some(waiting.deadline.saturating_duration_since(now))
    }

    /// Whether an accepted entry waits for its import.
    #[must_use]
    pub const fn is_accepting(&self) -> bool {
        self.accepting.waiting.is_some()
    }

    /// Puts the waiting entry in the text once its import is known or the
    /// server took too long. Returns whether the screen needs a redraw.
    pub fn accept_tick(
        &mut self,
        editor: &mut EditorState,
        modal: &mut ModalEngine,
        now: Instant,
    ) -> bool {
        let ready = |w: &mut Waiting| w.answer.is_some() || w.deadline <= now;
        let Some(waiting) = self.accepting.waiting.take_if(ready) else {
            return false;
        };
        if waiting.place != place(editor) {
            self.message = Some("Completion not applied: the text changed".to_owned());
            return true;
        }
        let mut item = waiting.item;
        let answer = waiting.answer.unwrap_or_else(|| Err(TOO_SLOW.to_owned()));
        match answer {
            Ok(edits) => item.additional_text_edits = Some(edits),
            Err(why) => {
                self.message = Some(format!("Completed without looking for an import: {why}"));
            }
        }
        self.insert_entry(editor, modal, &item, waiting.encoding);
        true
    }

    /// Puts `item` in the text at the cursor.
    fn insert_entry(
        &mut self,
        editor: &mut EditorState,
        modal: &mut ModalEngine,
        item: &CompletionItem,
        encoding: PositionEncoding,
    ) {
        match apply_entry(editor, item, encoding) {
            Ok(accepted) => {
                if !accepted.stops.is_empty() {
                    self.snippets.start(editor, modal, &accepted);
                }
                // The new text is not a question until the user types again.
                self.completion.last_asked =
                    Some((editor.active_buffer_id(), editor.active_buffer().version()));
            }
            Err(why) => self.message = Some(format!("Completion not applied: {why}")),
        }
    }
}

/// The item with its text edit ending at the cursor: the server made it for
/// the text at the time it was asked, and the user may have typed since.
fn retarget(mut item: CompletionItem, end: Position) -> CompletionItem {
    match item.text_edit.as_mut() {
        Some(CompletionItemTextEdit::TextEdit(edit)) => edit.range.end = end,
        Some(CompletionItemTextEdit::InsertReplaceEdit(edit)) => edit.insert.end = end,
        None => {}
    }
    item
}

fn apply_entry(
    editor: &mut EditorState,
    item: &CompletionItem,
    encoding: PositionEncoding,
) -> Result<Accept, String> {
    let cursor = editor.cursor();
    let rope = editor.active_buffer().rope().clone();
    let cursor_byte = rope.char_to_byte(cursor.0.min(rope.len_chars()));
    let end = byte_to_position(&rope, cursor_byte, encoding);
    let item = retarget(item.clone(), end);
    let mut plan = accept(&item, &rope, cursor_byte, &indent_step(editor), encoding)
        .map_err(|e| e.to_string())?;
    let edits = std::mem::take(&mut plan.edits)
        .into_iter()
        .map(|e| Edit::new(ByteIdx(e.range.start), ByteIdx(e.range.end), e.new_text))
        .collect();
    let changes = ChangeSet::from_edits(edits, &rope).map_err(|e| e.to_string())?;
    let tx = Transaction::new(changes, Some(cursor), None, None, TxOrigin::User);
    editor.commit_active(tx).map_err(|e| e.to_string())?;
    let rope = editor.active_buffer().rope();
    let byte = plan.inserted.end.min(rope.len_bytes());
    editor.set_cursor(CharIdx(rope.byte_to_char(byte)));
    Ok(plan)
}

#[cfg(test)]
#[path = "sync_accept_tests.rs"]
mod tests;
