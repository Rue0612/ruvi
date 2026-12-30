//! Navigation, rename and code-action requests handled by [`LspSync`].

use ruvi_core::coords::CharIdx;
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::tx::BufferVersion;
use ruvi_modal::{KeyPress, ModalEngine};
use ruvi_protocols::lsp::navigate::{NavKind, NavOutcome, NavReply, NavRequest};
use ruvi_protocols::lsp::refactor::{RefactorOp, RefactorOutcome, RefactorReply, RefactorRequest};
use ruvi_protocols::lsp::sync::SyncCommand;

use super::nav;
use super::refactor::{self, ActionMenu, MenuKey};
use super::sync::LspSync;

pub(super) const NO_SERVER: &str = "No language server for this buffer";

/// The question the user is waiting on, and where it was asked.
#[derive(Debug)]
pub(super) struct PendingNav {
    pub(super) id: u64,
    buffer: BufferId,
    cursor: CharIdx,
    version: BufferVersion,
}

/// What a rename or code action question was, to word the answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum RefactorKind {
    Rename(String),
    List,
    Run(String),
    /// Whole-file formatting; `save` is set when it runs just before a write.
    Format {
        save: bool,
    },
}

/// The rename or code action in flight, and where it was asked.
#[derive(Debug)]
pub(super) struct PendingRefactor {
    id: u64,
    buffer: BufferId,
    cursor: CharIdx,
    version: BufferVersion,
    byte: usize,
    kind: RefactorKind,
}

/// The code action list on the screen, and where it was asked.
#[derive(Debug)]
pub(super) struct OpenMenu {
    menu: ActionMenu,
    buffer: BufferId,
    cursor: CharIdx,
    version: BufferVersion,
    byte: usize,
}

impl LspSync {
    /// Asks the servers about the symbol under the cursor (`K`, `grd`, ...).
    /// The answer is shown by a later [`sync`](Self::sync); a message to show
    /// right away is returned.
    pub fn request(&mut self, editor: &mut EditorState, kind: NavKind) -> Option<String> {
        if kind == NavKind::SignatureHelp {
            return self.toggle_signature(editor);
        }
        let byte = editor
            .active_buffer()
            .rope()
            .char_to_byte(editor.cursor().0);
        match self.ask_nav(editor, kind, byte) {
            Some(pending) => {
                self.pending_nav = Some(pending);
                None
            }
            None => Some(NO_SERVER.to_owned()),
        }
    }

    /// Sends the question `kind` about `byte` of the active buffer. `None`
    /// when no server has the file.
    pub(super) fn ask_nav(
        &mut self,
        editor: &EditorState,
        kind: NavKind,
        byte: usize,
    ) -> Option<PendingNav> {
        for command in self.tracker.poll(editor) {
            self.handle.send(command);
        }
        let id = editor.active_buffer_id();
        let doc = self.tracker.docs.get(&id)?;
        let buf = editor.active_buffer();
        self.next_nav_id += 1;
        self.handle.send(SyncCommand::Nav(NavRequest {
            id: self.next_nav_id,
            kind,
            path: doc.path.clone(),
            version: buf.version(),
            text: buf.rope().clone(),
            byte,
        }));
        Some(PendingNav {
            id: self.next_nav_id,
            buffer: id,
            cursor: editor.cursor(),
            version: buf.version(),
        })
    }

    /// Shows an answer, unless the cursor or the text moved since the question.
    pub(super) fn finish_nav(&mut self, editor: &mut EditorState, reply: NavReply) -> bool {
        if reply.kind == NavKind::Uses {
            return self.finish_word_uses(editor, reply);
        }
        let Some(pending) = self.pending_nav.take_if(|p| p.id == reply.id) else {
            return self.finish_signature(editor, reply);
        };
        if pending.buffer != editor.active_buffer_id()
            || pending.cursor != editor.cursor()
            || pending.version != editor.active_buffer().version()
        {
            return false;
        }
        if let NavOutcome::Symbols(symbols) = reply.outcome {
            self.symbols.of_file = Some(symbols);
            return true;
        }
        self.message = nav::show(editor, reply.kind, reply.outcome);
        true
    }

    /// Renames the symbol under the cursor to `new_name`. A message to show
    /// right away is returned; the result arrives through [`sync`](Self::sync).
    pub fn rename(&mut self, editor: &EditorState, new_name: &str) -> Option<String> {
        let word = ruvi_modal::word_under_cursor(editor.active_buffer(), editor.cursor());
        if word.as_deref() == Some(new_name) {
            return Some("The name is the same".to_owned());
        }
        let rope = editor.active_buffer().rope();
        let byte = rope.char_to_byte(editor.cursor().0.min(rope.len_chars()));
        self.ask_refactor(
            editor,
            byte,
            RefactorKind::Rename(new_name.to_owned()),
            RefactorOp::Rename(new_name.to_owned()),
        )
    }

    /// Lists the code actions for the bytes `byte..end` of the active buffer.
    pub fn code_actions(
        &mut self,
        editor: &EditorState,
        byte: usize,
        end: usize,
    ) -> Option<String> {
        self.ask_refactor(
            editor,
            byte,
            RefactorKind::List,
            RefactorOp::ListActions { end },
        )
    }

    pub(super) fn ask_refactor(
        &mut self,
        editor: &EditorState,
        byte: usize,
        kind: RefactorKind,
        op: RefactorOp,
    ) -> Option<String> {
        for command in self.tracker.poll(editor) {
            self.handle.send(command);
        }
        let id = editor.active_buffer_id();
        let Some(doc) = self.tracker.docs.get(&id) else {
            return Some(NO_SERVER.to_owned());
        };
        let buf = editor.active_buffer();
        self.next_refactor_id += 1;
        self.pending_refactor = Some(PendingRefactor {
            id: self.next_refactor_id,
            buffer: id,
            cursor: editor.cursor(),
            version: buf.version(),
            byte,
            kind,
        });
        self.handle
            .send(SyncCommand::Refactor(Box::new(RefactorRequest {
                id: self.next_refactor_id,
                path: doc.path.clone(),
                version: buf.version(),
                text: buf.rope().clone(),
                byte,
                op,
                diagnostics: Vec::new(),
                versions: std::collections::HashMap::new(),
            })));
        None
    }

    /// Shows or applies the answer to a rename or code action question.
    pub(super) fn finish_refactor(
        &mut self,
        editor: &mut EditorState,
        reply: RefactorReply,
    ) -> bool {
        let Some(pending) = self.pending_refactor.take_if(|p| p.id == reply.id) else {
            return false;
        };
        let moved = pending.buffer != editor.active_buffer_id()
            || pending.cursor != editor.cursor()
            || pending.version != editor.active_buffer().version();
        self.message = match reply.outcome {
            // The menu belongs to the place it was asked at.
            RefactorOutcome::Actions(_) if moved => return false,
            RefactorOutcome::Actions(items) => {
                let menu = ActionMenu::new(items);
                editor.open_menu_float("Code actions", menu.lines(), menu.selected);
                self.menu = Some(OpenMenu {
                    menu,
                    buffer: pending.buffer,
                    cursor: pending.cursor,
                    version: pending.version,
                    byte: pending.byte,
                });
                None
            }
            // Edits carry the versions they were made for, so moving the
            // cursor while the server worked does not matter.
            RefactorOutcome::Edit(plan) => Some(match refactor::apply_plan(editor, &plan) {
                Ok(done) => done.summary(&match &pending.kind {
                    RefactorKind::Rename(name) => format!("Renamed to {name}"),
                    RefactorKind::Run(title) => title.clone(),
                    RefactorKind::List => "Applied".to_owned(),
                    RefactorKind::Format { .. } => "Formatted".to_owned(),
                }),
                Err(why) => format!("Not applied: {why}"),
            }),
            RefactorOutcome::Done(title) => Some(format!("Ran: {title}")),
            RefactorOutcome::Nothing => Some(match pending.kind {
                RefactorKind::Rename(_) => "Nothing to rename here".to_owned(),
                RefactorKind::List => "No code actions here".to_owned(),
                RefactorKind::Run(_) => "The action changed nothing".to_owned(),
                RefactorKind::Format { save: true } => return true,
                RefactorKind::Format { save: false } => "Already formatted".to_owned(),
            }),
            // Saving a file no server formats is not worth a message.
            RefactorOutcome::Unsupported
                if pending.kind == (RefactorKind::Format { save: true }) =>
            {
                return true;
            }
            RefactorOutcome::Unsupported => {
                Some("No language server gives that for this buffer".to_owned())
            }
            RefactorOutcome::Failed(why) => Some(format!("Language server: {why}")),
        };
        true
    }

    /// Whether the refactor request `id` is still waiting for a server reply.
    #[must_use]
    pub fn is_refactor_pending(&self, id: u64) -> bool {
        self.pending_refactor.as_ref().is_some_and(|p| p.id == id)
    }

    /// Cancels the pending refactor request `id` if it is still in flight so
    /// any late server reply is ignored. Returns `true` when it was cancelled.
    pub fn cancel_refactor(&mut self, id: u64) -> bool {
        self.pending_refactor.take_if(|p| p.id == id).is_some()
    }

    /// Keeps the fields of the snippets being filled up to date with the text.
    /// Returns whether the screen needs a redraw.
    pub fn update_snippets(&mut self, editor: &mut EditorState, modal: &ModalEngine) -> bool {
        self.snippets.update(editor, modal)
    }

    /// Whether the code action list is on the screen.
    #[must_use]
    pub const fn menu_open(&self) -> bool {
        self.menu.is_some()
    }

    /// Feeds a key to the code action list, the completion menu or the fields
    /// of a snippet. `None` when the key is not for them; otherwise whether
    /// the screen needs a redraw.
    pub fn menu_key(
        &mut self,
        editor: &mut EditorState,
        modal: &mut ModalEngine,
        key: KeyPress,
    ) -> Option<bool> {
        let Some(open) = self.menu.as_mut() else {
            let fields_changed = self.snippets.update(editor, modal);
            return self
                .completion_key(editor, modal, key)
                .or_else(|| self.snippets.key(editor, modal, key))
                .map(|redraw| redraw || fields_changed);
        };
        let still_here = open.buffer == editor.active_buffer_id()
            && open.cursor == editor.cursor()
            && open.version == editor.active_buffer().version();
        let action = if still_here {
            open.menu.key(key)
        } else {
            MenuKey::Close
        };
        match action {
            MenuKey::Stay => {}
            MenuKey::Moved => {
                editor.open_menu_float("Code actions", open.menu.lines(), open.menu.selected);
            }
            MenuKey::Close => {
                self.menu = None;
                editor.close_cursor_float();
            }
            MenuKey::Pick(index) => {
                let open = self.menu.take()?;
                editor.close_cursor_float();
                let item = open.menu.item(index)?.clone();
                let kind = RefactorKind::Run(item.title.clone());
                self.message = self.ask_refactor(
                    editor,
                    open.byte,
                    kind,
                    RefactorOp::RunAction(Box::new(item)),
                );
            }
        }
        Some(true)
    }
}
