//! Completion while typing in Insert mode.
//!
//! [`LspSync::completion_tick`] decides, after each change, whether to ask the
//! servers (a word character typed, `.` or `::`), narrows an open menu to the
//! word being typed and closes it when the word ends. The servers are asked
//! one question at a time on the sync thread; an answer for text that has
//! since changed is dropped and the question asked again.
//!
//! Keys while the menu is open follow Rue's blink.cmp `super-tab` setup:
//! `<Tab>` or `<C-y>` accept, `<C-n>` / `<C-p>` / `<Down>` / `<Up>` move,
//! `<C-e>` hides the menu until the next typed character. `<C-space>` asks
//! at any time. The fields of an accepted snippet are in
//! [`snippet_fields`](super::snippet_fields).

use std::collections::HashSet;

use ruvi_core::coords::{ByteIdx, CharIdx};
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::tx::{BufferVersion, ChangeSet, Edit, Transaction, TxOrigin};
use ruvi_modal::{KeyCode, KeyPress, ModalEngine, indent_step};
use ruvi_protocols::lsp::PositionEncoding;
use ruvi_protocols::lsp::complete::{CompletionOutcome, CompletionReply, CompletionRequest};
use ruvi_protocols::lsp::completion::{Accept, accept};
use ruvi_protocols::lsp::lsp_types::{CompletionItem, CompletionItemTextEdit, Position};
use ruvi_protocols::lsp::position::byte_to_position;
use ruvi_protocols::lsp::sync::SyncCommand;

use super::menu::{CompletionMenu, word_before};
use super::sync::LspSync;
use super::sync_paths::{Listed, is_folder, path_before, path_name_start};
use crate::config::CompletionConfig;

/// The question in flight and where it was asked.
#[derive(Debug)]
struct PendingCompletion {
    id: u64,
    buffer: BufferId,
    cursor: CharIdx,
    version: BufferVersion,
}

/// Everything the completion menu needs between two ticks.
#[derive(Debug, Default)]
pub(super) struct CompletionState {
    pub(super) menu: Option<CompletionMenu>,
    pending: Option<PendingCompletion>,
    next_id: u64,
    /// The text last asked about; no new question until it changes.
    pub(super) last_asked: Option<(BufferId, BufferVersion)>,
    /// What the menu was last narrowed for.
    pub(super) shown_for: Option<(BufferVersion, CharIdx)>,
    /// Buffers no attached server completes for.
    unsupported: HashSet<BufferId>,
    /// Questions up to this one were asked before the servers changed.
    asked_before_change: u64,
    /// Whether completion is on and the editor is in Insert mode.
    active: bool,
    /// Rows of the menu shown at once.
    rows: usize,
}

impl CompletionState {
    /// Servers may have changed: ask again for buffers that had none, also
    /// when the answer to an earlier question is still on its way.
    pub(super) fn forget_unsupported(&mut self) {
        self.unsupported.clear();
        self.asked_before_change = self.next_id;
    }

    /// Whether no server completes for `buffer`.
    #[cfg(test)]
    pub(super) fn is_unsupported(&self, buffer: BufferId) -> bool {
        self.unsupported.contains(&buffer)
    }
}

/// The character that makes servers list members, when the text before the
/// cursor ends in one: `.`, `::` or `->`.
fn trigger_before(before: &[char]) -> Option<char> {
    match before {
        [.., '.'] => Some('.'),
        [.., ':', ':'] => Some(':'),
        [.., '-', '>'] => Some('>'),
        _ => None,
    }
}

/// Characters of the line before the cursor that decide the trigger.
const TRIGGER_LOOKBEHIND: usize = 2;

impl LspSync {
    /// Keeps the completion menu in step with the text: asks the servers
    /// when a word is being typed, narrows or closes the menu, and hides it
    /// outside Insert mode (`typing` is `false`). Returns whether the screen
    /// needs a redraw.
    pub fn completion_tick(
        &mut self,
        editor: &mut EditorState,
        config: &CompletionConfig,
        typing: bool,
    ) -> bool {
        self.completion.rows = config.max_items.max(1);
        self.completion.active = typing && config.enabled;
        if !self.completion.active {
            self.completion.pending = None;
            return self.close_completion(editor);
        }
        let buffer = editor.active_buffer_id();
        let version = editor.active_buffer().version();
        let cursor = editor.cursor();
        let path = config.paths.then(|| path_before(editor)).flatten();
        let of_folder = self.completion.menu.as_ref();
        let of_folder = of_folder.is_some_and(CompletionMenu::is_of_folder);
        let (start, word) = match &path {
            Some(path) if of_folder => (path_name_start(cursor, path), path.name.clone()),
            _ => word_before(editor.active_buffer(), cursor),
        };
        let mut changed = false;
        if let Some(menu) = self.completion.menu.as_mut() {
            let ended = of_folder && path.is_none();
            if ended || menu.buffer != buffer || menu.anchor != start {
                changed |= self.close_completion(editor);
            } else if self.completion.shown_for != Some((version, cursor)) {
                menu.filter(&word);
                self.completion.shown_for = Some((version, cursor));
                if menu.is_empty() {
                    changed |= self.close_completion(editor);
                } else {
                    changed = true;
                    self.show_completion(editor);
                }
            }
        }
        let wanted = self.completion.last_asked != Some((buffer, version));
        match &path {
            Some(path) if wanted && self.completion.menu.is_none() => {
                match self.list_folder(editor, path) {
                    Listed::Shown => return true,
                    Listed::Waiting => return changed,
                    Listed::Nothing => {}
                }
            }
            Some(_) => {}
            None => self.folders.forget(),
        }
        if self.completion.pending.is_some()
            || !wanted
            || self.completion.unsupported.contains(&buffer)
        {
            return changed;
        }
        if self.completion.menu.as_ref().is_some_and(|m| m.incomplete) {
            self.ask_completion(editor, None);
        } else if self.completion.menu.is_none() {
            let before = chars_before(editor, cursor);
            let trigger = trigger_before(&before);
            if trigger.is_some() || word.chars().count() >= config.min_chars.max(1) {
                self.ask_completion(editor, trigger);
            }
        }
        changed
    }

    /// Sends a completion question for the cursor.
    fn ask_completion(&mut self, editor: &EditorState, trigger: Option<char>) {
        for command in self.tracker.poll(editor) {
            self.handle.send(command);
        }
        let buffer = editor.active_buffer_id();
        let Some(doc) = self.tracker.docs.get(&buffer) else {
            return;
        };
        let buf = editor.active_buffer();
        let rope = buf.rope();
        let cursor = editor.cursor();
        self.completion.next_id += 1;
        let id = self.completion.next_id;
        self.completion.pending = Some(PendingCompletion {
            id,
            buffer,
            cursor,
            version: buf.version(),
        });
        self.completion.last_asked = Some((buffer, buf.version()));
        self.handle.send(SyncCommand::Completion(CompletionRequest {
            id,
            path: doc.path.clone(),
            version: buf.version(),
            text: rope.clone(),
            byte: rope.char_to_byte(cursor.0.min(rope.len_chars())),
            trigger,
        }));
    }

    /// Opens the menu from a server's answer, unless the text moved on.
    pub(super) fn finish_completion(
        &mut self,
        editor: &mut EditorState,
        reply: CompletionReply,
    ) -> bool {
        let state = &mut self.completion;
        let Some(pending) = state.pending.take_if(|p| p.id == reply.id) else {
            return false;
        };
        let CompletionOutcome::Items {
            entries,
            incomplete,
            encoding,
        } = reply.outcome
        else {
            if reply.outcome == CompletionOutcome::Unsupported {
                if pending.id > state.asked_before_change {
                    state.unsupported.insert(pending.buffer);
                } else {
                    state.last_asked = None;
                }
            }
            return false;
        };
        let current = pending.buffer == editor.active_buffer_id()
            && pending.version == editor.active_buffer().version()
            && pending.cursor == editor.cursor();
        if !state.active || !current {
            // The text moved while the server worked: ask again for the new one.
            state.last_asked = None;
            return false;
        }
        let (start, word) = word_before(editor.active_buffer(), pending.cursor);
        let mut menu = CompletionMenu::new(entries, encoding, incomplete, start, pending.buffer);
        menu.filter(&word);
        state.shown_for = Some((pending.version, pending.cursor));
        if menu.is_empty() {
            return self.close_completion(editor);
        }
        state.menu = Some(menu);
        self.show_completion(editor);
        true
    }

    pub(super) fn show_completion(&self, editor: &mut EditorState) {
        let float = self
            .completion
            .menu
            .as_ref()
            .map(|menu| menu.snapshot(self.completion.rows));
        editor.set_completion_menu(float);
    }

    /// Hides the menu. Returns whether there was one.
    fn close_completion(&mut self, editor: &mut EditorState) -> bool {
        let was_open = self.completion.menu.take().is_some();
        if was_open {
            editor.set_completion_menu(None);
        }
        was_open
    }

    /// Feeds a key to the completion menu. `None` when the key is not for it
    /// (no menu, or a key it does not use); otherwise whether the screen needs
    /// a redraw.
    pub(super) fn completion_key(
        &mut self,
        editor: &mut EditorState,
        modal: &mut ModalEngine,
        key: KeyPress,
    ) -> Option<bool> {
        if !self.completion.active {
            return None;
        }
        let KeyPress { code, modifiers } = key;
        if modifiers.ctrl && matches!(code, KeyCode::Char(' ' | '@')) {
            if self.completion.menu.is_none() {
                self.completion.last_asked = None;
                self.ask_completion(editor, None);
                if path_before(editor).is_some() {
                    // The next tick lists the folder first.
                    self.completion.last_asked = None;
                }
            }
            return Some(false);
        }
        let menu = self.completion.menu.as_mut()?;
        let plain = !modifiers.ctrl && !modifiers.alt && !modifiers.shift;
        match code {
            KeyCode::Tab if plain => return Some(self.accept_completion(editor, modal)),
            KeyCode::Char('y') if modifiers.ctrl => {
                return Some(self.accept_completion(editor, modal));
            }
            KeyCode::Down if plain => menu.step(1),
            KeyCode::Char('n') if modifiers.ctrl => menu.step(1),
            KeyCode::Up if plain => menu.step(-1),
            KeyCode::Char('p') if modifiers.ctrl => menu.step(-1),
            KeyCode::Char('e') if modifiers.ctrl => {
                // Hidden until the text changes again.
                self.completion.last_asked =
                    Some((editor.active_buffer_id(), editor.active_buffer().version()));
                self.close_completion(editor);
                return Some(true);
            }
            _ => return None,
        }
        self.show_completion(editor);
        Some(true)
    }

    /// Applies the selected entry at the cursor and closes the menu.
    fn accept_completion(&mut self, editor: &mut EditorState, modal: &mut ModalEngine) -> bool {
        let Some(menu) = self.completion.menu.take() else {
            return false;
        };
        editor.set_completion_menu(None);
        let Some(entry) = menu.selected() else {
            return true;
        };
        match apply_entry(editor, &entry.item, menu.encoding) {
            Ok(accepted) => {
                if !accepted.stops.is_empty() {
                    self.snippets.start(editor, modal, &accepted);
                }
                // The new text is not a question until the user types again,
                // except a folder, whose entries come next.
                self.completion.last_asked = (!is_folder(&menu))
                    .then(|| (editor.active_buffer_id(), editor.active_buffer().version()));
            }
            Err(why) => self.message = Some(format!("Completion not applied: {why}")),
        }
        true
    }
}

fn chars_before(editor: &EditorState, cursor: CharIdx) -> Vec<char> {
    let rope = editor.active_buffer().rope();
    let end = cursor.0.min(rope.len_chars());
    let start = end.saturating_sub(TRIGGER_LOOKBEHIND);
    rope.slice(start..end).chars().collect()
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
