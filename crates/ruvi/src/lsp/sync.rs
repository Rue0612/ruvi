//! Tells language servers which files are open and what changed in them.
//!
//! [`DocTracker`] compares the editor's buffers with what the servers last
//! heard and plans the `didOpen` / `didChange` / `didSave` / `didClose`
//! events ([`SyncCommand`]). [`LspSync`] sends them to the background sync
//! thread, which owns the servers; the editor never waits for one. The
//! thread starts after the first frame and builds its server list (catalog
//! and `$PATH` probing) off the main thread, so cold start is unchanged.
//!
//! A server only starts in a trusted root. When the sync thread meets an
//! untrusted one, [`TrustPrompts`] asks the user once per root, in a
//! centered dialog; a yes is saved to `trusted_roots.toml` and the open
//! files of that root are announced again so their servers start.
//!
//! What the servers report with `$/progress` goes to the progress window
//! ([`ProgressTracker`]).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use ruvi_core::buffer::Buffer;
use ruvi_core::coords::CharIdx;
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::overlays::{DialogChoice, DialogSnapshot, ProgressSnapshot};
use ruvi_core::packages::servers::{ServerSpec, locate_server};
use ruvi_core::statusline::guess_filetype;
use ruvi_core::tx::BufferVersion;
use ruvi_modal::{KeyCode, KeyPress};
use ruvi_protocols::lsp::manager::{ServerDefinition, WorkspaceTrust};
use ruvi_protocols::lsp::navigate::{NavKind, NavReply, NavRequest};
use ruvi_protocols::lsp::refactor::{RefactorOp, RefactorOutcome, RefactorReply, RefactorRequest};
use ruvi_protocols::lsp::sync::{
    DiagnosticsUpdate, DocUpdate, Setup, SyncCommand, SyncHandle, SyncNotice, Waker,
};
use ruvi_protocols::lsp::{ServerCommand, lsp_types};

use super::diagnostics;
use super::nav;
use super::progress::ProgressTracker;
use super::refactor::{self, ActionMenu, MenuKey};
use crate::config::{LspProgressConfig, TrustedRoots, XdgPaths};
use crate::servers::load_catalog;

/// What the servers last heard about one buffer.
#[derive(Debug)]
struct Doc {
    path: PathBuf,
    language: String,
    /// Buffer version the servers have.
    version: BufferVersion,
}

/// Plans the events that bring the servers up to date with the buffers.
#[derive(Debug, Default)]
pub struct DocTracker {
    docs: BTreeMap<BufferId, Doc>,
}

impl DocTracker {
    /// Events for everything that changed since the last call.
    pub fn poll(&mut self, editor: &EditorState) -> Vec<SyncCommand> {
        let mut out = Vec::new();

        let gone: Vec<BufferId> = self
            .docs
            .keys()
            .copied()
            .filter(|id| editor.buffer(*id).is_none_or(|b| b.path().is_none()))
            .collect();
        for id in gone {
            if let Some(doc) = self.docs.remove(&id) {
                out.push(SyncCommand::Close { path: doc.path });
            }
        }

        for id in editor.buffer_ids() {
            let Some(buf) = editor.buffer(id) else {
                continue;
            };
            let Some(path) = buf.path() else { continue };
            let language = language_of(buf, path);
            let version = buf.version();
            match self.docs.get_mut(&id) {
                Some(doc) if doc.path == *path && doc.language == language => {
                    if doc.version != version {
                        out.push(SyncCommand::Change {
                            path: path.clone(),
                            version,
                            update: update_since(buf, doc.version),
                        });
                        doc.version = version;
                    }
                }
                known => {
                    if let Some(doc) = known {
                        // Renamed (`:saveas`) or a new filetype: reopen.
                        out.push(SyncCommand::Close {
                            path: doc.path.clone(),
                        });
                    }
                    let Some(language) = language_nonempty(language) else {
                        self.docs.remove(&id);
                        continue;
                    };
                    out.push(SyncCommand::Open {
                        path: path.clone(),
                        language: language.clone(),
                        version,
                        text: buf.rope().clone(),
                    });
                    self.docs.insert(
                        id,
                        Doc {
                            path: path.clone(),
                            language,
                            version,
                        },
                    );
                }
            }
        }
        out
    }

    /// Forgets every file, so the next [`poll`](Self::poll) announces them
    /// all again (the installed servers changed).
    pub fn forget_all(&mut self) {
        self.docs.clear();
    }

    /// Forgets the files under `root`, so the next [`poll`](Self::poll)
    /// announces them again (their servers could not start before).
    pub fn forget_under(&mut self, root: &Path) {
        self.docs.retain(|_, doc| !doc.path.starts_with(root));
    }

    /// Events for a buffer that was just written: pending changes, then `didSave`.
    pub fn saved(&mut self, editor: &EditorState, id: BufferId) -> Vec<SyncCommand> {
        let mut out = self.poll(editor);
        if let (Some(doc), Some(buf)) = (self.docs.get(&id), editor.buffer(id)) {
            out.push(SyncCommand::Save {
                path: doc.path.clone(),
                text: buf.rope().clone(),
            });
        }
        out
    }
}

fn language_of(buf: &Buffer, path: &Path) -> String {
    buf.filetype()
        .map(str::to_owned)
        .or_else(|| guess_filetype(path))
        .unwrap_or_default()
}

fn language_nonempty(language: String) -> Option<String> {
    (!language.is_empty()).then_some(language)
}

/// The edits since `from`, or the whole text when the history does not reach back.
fn update_since(buf: &Buffer, from: BufferVersion) -> DocUpdate {
    buf.changes_since(from).map_or_else(
        || DocUpdate::Full(buf.rope().clone()),
        |changes| DocUpdate::Incremental(changes.cloned().collect()),
    )
}

/// A question about trusting one workspace root.
#[derive(Clone, Debug, PartialEq, Eq)]
struct TrustPrompt {
    server: String,
    root: PathBuf,
}

impl TrustPrompt {
    fn dialog(&self) -> DialogSnapshot {
        DialogSnapshot {
            title: "Trust this folder?".to_owned(),
            body: vec![
                format!(
                    "The language server {} wants to start in {}.",
                    self.server,
                    self.root.display()
                ),
                "It can run code from this folder (build scripts, macros). \
                 Only trust projects you know."
                    .to_owned(),
            ],
            choices: vec![
                DialogChoice {
                    key: "y".to_owned(),
                    label: "Trust".to_owned(),
                },
                DialogChoice {
                    key: "n / Esc".to_owned(),
                    label: "Not now".to_owned(),
                },
            ],
        }
    }
}

/// The user's answer to a [`TrustPrompt`].
#[derive(Clone, Debug, PartialEq, Eq)]
enum TrustAnswer {
    Yes(PathBuf),
    No,
}

/// Roots waiting for an answer. Each root is asked about once per session.
#[derive(Debug, Default)]
struct TrustPrompts {
    asked: BTreeSet<PathBuf>,
    queue: VecDeque<TrustPrompt>,
}

impl TrustPrompts {
    fn push(&mut self, server: String, root: PathBuf) {
        if self.asked.insert(root.clone()) {
            self.queue.push_back(TrustPrompt { server, root });
        }
    }

    fn current(&self) -> Option<&TrustPrompt> {
        self.queue.front()
    }

    /// Reads one key. `None` when there is no prompt. Keys other than
    /// yes / no keep the prompt open and are swallowed.
    fn key(&mut self, key: KeyPress) -> Option<Option<TrustAnswer>> {
        let prompt = self.queue.front()?;
        let plain = !key.modifiers.ctrl && !key.modifiers.alt;
        let answer = match key.code {
            KeyCode::Char('y' | 'Y') if plain => TrustAnswer::Yes(prompt.root.clone()),
            KeyCode::Char('n' | 'N') if plain => TrustAnswer::No,
            KeyCode::Esc => TrustAnswer::No,
            KeyCode::Char('c') if key.modifiers.ctrl => TrustAnswer::No,
            _ => return Some(None),
        };
        self.queue.pop_front();
        Some(Some(answer))
    }
}

/// The question the user is waiting on, and where it was asked.
#[derive(Debug)]
struct PendingNav {
    id: u64,
    buffer: BufferId,
    cursor: CharIdx,
    version: BufferVersion,
}

/// What a rename or code action question was, to word the answer.
#[derive(Clone, Debug, PartialEq, Eq)]
enum RefactorKind {
    Rename(String),
    List,
    Run(String),
}

/// The rename or code action in flight, and where it was asked.
#[derive(Debug)]
struct PendingRefactor {
    id: u64,
    buffer: BufferId,
    cursor: CharIdx,
    version: BufferVersion,
    byte: usize,
    kind: RefactorKind,
}

/// The code action list on the screen, and where it was asked.
#[derive(Debug)]
struct OpenMenu {
    menu: ActionMenu,
    buffer: BufferId,
    cursor: CharIdx,
    version: BufferVersion,
    byte: usize,
}

/// The tracker plus the thread that talks to the servers.
#[derive(Debug)]
pub struct LspSync {
    tracker: DocTracker,
    handle: SyncHandle,
    trusted: Arc<RwLock<TrustedRoots>>,
    trusted_file: PathBuf,
    paths: XdgPaths,
    prompts: TrustPrompts,
    /// Whether the current prompt is on the screen.
    shown: bool,
    /// Diagnostics that arrived while typing in Insert mode: the newest per
    /// file and server, shown when Insert mode ends (`update_in_insert = false`).
    pending_diagnostics: Vec<DiagnosticsUpdate>,
    /// The hover / go-to question in flight (a new one replaces it).
    pending_nav: Option<PendingNav>,
    next_nav_id: u64,
    /// The rename or code action question in flight.
    pending_refactor: Option<PendingRefactor>,
    next_refactor_id: u64,
    /// The code action list being shown.
    menu: Option<OpenMenu>,
    /// A message for the command line, taken by [`take_message`](Self::take_message).
    message: Option<String>,
    /// The progress window; `None` when `[lsp_progress] enabled = false`.
    progress: Option<ProgressTracker>,
    /// The progress window last given to the editor.
    shown_progress: Option<ProgressSnapshot>,
}

impl LspSync {
    /// Starts the sync thread. `None` when it cannot start. `wake` is
    /// called (from that thread) whenever a server has news for the editor.
    #[must_use]
    pub fn start(
        paths: XdgPaths,
        trusted: TrustedRoots,
        progress: &LspProgressConfig,
        wake: Waker,
    ) -> Option<Self> {
        let trusted = Arc::new(RwLock::new(trusted));
        let trusted_file = paths.trusted_roots_file();
        let shared = Arc::clone(&trusted);
        let reload_paths = paths.clone();
        let setup: Setup = Box::new(move || {
            let trust: Arc<dyn WorkspaceTrust> = Arc::new(move |root: &Path| {
                shared.read().is_ok_and(|roots| roots.is_trusted(root))
            });
            (definitions(&paths), trust)
        });
        Some(Self {
            tracker: DocTracker::default(),
            handle: SyncHandle::spawn_with_waker(setup, wake)?,
            trusted,
            trusted_file,
            paths: reload_paths,
            prompts: TrustPrompts::default(),
            shown: false,
            pending_diagnostics: Vec::new(),
            pending_nav: None,
            next_nav_id: 0,
            pending_refactor: None,
            next_refactor_id: 0,
            menu: None,
            message: None,
            progress: progress.enabled.then(|| {
                ProgressTracker::new(Duration::from_millis(progress.linger_ms), Instant::now())
            }),
            shown_progress: None,
        })
    }

    /// Sends what changed in the buffers since the last call, collects the
    /// roots that need a trust decision and shows the diagnostics servers
    /// published. While `typing` (Insert mode) new diagnostics wait.
    pub fn sync(&mut self, editor: &mut EditorState, typing: bool) -> bool {
        let mut changed = false;
        for command in self.tracker.poll(editor) {
            self.handle.send(command);
        }
        while let Some(notice) = self.handle.try_notice() {
            match notice {
                SyncNotice::Untrusted { server, root } => self.prompts.push(server, root),
                SyncNotice::Diagnostics(update) => {
                    self.pending_diagnostics
                        .retain(|old| old.path != update.path || old.server != update.server);
                    self.pending_diagnostics.push(update);
                }
                SyncNotice::Nav(reply) => changed |= self.finish_nav(editor, reply),
                SyncNotice::Refactor(reply) => changed |= self.finish_refactor(editor, reply),
                SyncNotice::Reloaded => self.tracker.forget_all(),
                SyncNotice::Progress(event) => {
                    if let Some(progress) = self.progress.as_mut() {
                        progress.apply(event, Instant::now());
                    }
                }
            }
        }
        if !typing {
            for update in std::mem::take(&mut self.pending_diagnostics) {
                diagnostics::apply(editor, &update);
            }
        }
        editor.rebase_diagnostics();
        changed
    }

    /// A server was installed, updated, removed or rolled back: reads the
    /// catalog again (off the editor thread), restarts the servers that
    /// changed and attaches the open files to the new ones, without
    /// reopening anything. Untrusted roots still wait for the user's answer.
    pub fn servers_changed(&self) {
        let sender = self.handle.sender();
        let paths = self.paths.clone();
        let _ = std::thread::Builder::new()
            .name("ruvi-lsp-reload".to_owned())
            .spawn(move || sender.send(SyncCommand::Reload(definitions(&paths))));
    }

    /// Asks the servers about the symbol under the cursor (`K`, `grd`, ...).
    /// The answer is shown by a later [`sync`](Self::sync); a message to show
    /// right away is returned.
    pub fn request(&mut self, editor: &EditorState, kind: NavKind) -> Option<String> {
        for command in self.tracker.poll(editor) {
            self.handle.send(command);
        }
        let id = editor.active_buffer_id();
        let Some(doc) = self.tracker.docs.get(&id) else {
            return Some("No language server for this buffer".to_owned());
        };
        let buf = editor.active_buffer();
        let rope = buf.rope();
        let cursor = editor.cursor();
        self.next_nav_id += 1;
        self.pending_nav = Some(PendingNav {
            id: self.next_nav_id,
            buffer: id,
            cursor,
            version: buf.version(),
        });
        self.handle.send(SyncCommand::Nav(NavRequest {
            id: self.next_nav_id,
            kind,
            path: doc.path.clone(),
            version: buf.version(),
            text: rope.clone(),
            byte: rope.char_to_byte(cursor.0.min(rope.len_chars())),
        }));
        None
    }

    /// Shows an answer, unless the cursor or the text moved since the question.
    fn finish_nav(&mut self, editor: &mut EditorState, reply: NavReply) -> bool {
        let Some(pending) = self.pending_nav.take_if(|p| p.id == reply.id) else {
            return false;
        };
        if pending.buffer != editor.active_buffer_id()
            || pending.cursor != editor.cursor()
            || pending.version != editor.active_buffer().version()
        {
            return false;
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

    fn ask_refactor(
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
            return Some("No language server for this buffer".to_owned());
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
    fn finish_refactor(&mut self, editor: &mut EditorState, reply: RefactorReply) -> bool {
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
                editor.open_text_float("Code actions", menu.lines());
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
                }),
                Err(why) => format!("Not applied: {why}"),
            }),
            RefactorOutcome::Done(title) => Some(format!("Ran: {title}")),
            RefactorOutcome::Nothing => Some(match pending.kind {
                RefactorKind::Rename(_) => "Nothing to rename here".to_owned(),
                RefactorKind::List => "No code actions here".to_owned(),
                RefactorKind::Run(_) => "The action changed nothing".to_owned(),
            }),
            RefactorOutcome::Unsupported => {
                Some("No language server gives that for this buffer".to_owned())
            }
            RefactorOutcome::Failed(why) => Some(format!("Language server: {why}")),
        };
        true
    }

    /// Whether the code action list is on the screen.
    #[must_use]
    pub const fn menu_open(&self) -> bool {
        self.menu.is_some()
    }

    /// Feeds a key to the code action list. `None` when there is no list
    /// (the key is not for us); otherwise whether the screen needs a redraw.
    pub fn menu_key(&mut self, editor: &mut EditorState, key: KeyPress) -> Option<bool> {
        let open = self.menu.as_mut()?;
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
            MenuKey::Moved => editor.open_text_float("Code actions", open.menu.lines()),
            MenuKey::Close => {
                self.menu = None;
                editor.prune_cursor_float(false);
            }
            MenuKey::Pick(index) => {
                let open = self.menu.take()?;
                editor.prune_cursor_float(false);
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

    /// A message for the command line, once.
    pub fn take_message(&mut self) -> Option<String> {
        self.message.take()
    }

    /// The trust dialog to show now, once; `None` when nothing is new.
    /// The caller shows it only when no other prompt is on the screen.
    pub fn take_prompt(&mut self) -> Option<DialogSnapshot> {
        if self.shown {
            return None;
        }
        let dialog = self.prompts.current()?.dialog();
        self.shown = true;
        Some(dialog)
    }

    /// Brings the progress window up to date: drops finished work that has
    /// lingered and advances the spinner. Returns whether it changed.
    pub fn update_progress(&mut self, editor: &mut EditorState, now: Instant) -> bool {
        let Some(progress) = self.progress.as_mut() else {
            return false;
        };
        progress.expire(now);
        let snapshot = progress.snapshot(now);
        if snapshot == self.shown_progress {
            return false;
        }
        editor.set_progress(snapshot.clone());
        self.shown_progress = snapshot;
        true
    }

    /// When the progress window next changes by itself (spinner frame or
    /// finished work leaving); `None` when it is empty.
    #[must_use]
    pub fn progress_deadline(&self, now: Instant) -> Option<Instant> {
        self.progress.as_ref()?.next_change(now)
    }

    /// Feeds a key to the trust prompt. `None` when there is no prompt (the
    /// key is not for us); otherwise the status message to show once the
    /// prompt is answered, or an empty string while it stays open.
    pub fn trust_key(&mut self, key: KeyPress) -> Option<String> {
        let answer = self.prompts.key(key)?;
        let Some(answer) = answer else {
            return Some(String::new());
        };
        self.shown = false;
        Some(match answer {
            TrustAnswer::No => "Language servers stay off for that folder this session".to_owned(),
            TrustAnswer::Yes(root) => self.trust(&root),
        })
    }

    fn trust(&mut self, root: &Path) -> String {
        let mut saved = Ok(());
        if let Ok(mut roots) = self.trusted.write() {
            roots.trust(root);
            saved = roots.save_to_path(&self.trusted_file);
        }
        self.tracker.forget_under(root);
        match saved {
            Ok(()) => format!("Trusted {}", root.display()),
            Err(err) => {
                tracing::warn!(target: "ruvi::lsp", "cannot save trusted_roots.toml: {err}");
                format!("Trusted {} for this session only: {err}", root.display())
            }
        }
    }

    /// Sends pending changes and `didSave` for a buffer that was written.
    pub fn saved(&mut self, editor: &EditorState, id: BufferId) {
        for command in self.tracker.saved(editor, id) {
            self.handle.send(command);
        }
    }

    /// Stops the servers (waits briefly for them to exit).
    pub fn shutdown(self) {
        self.handle.shutdown();
    }
}

/// Server definitions for every catalog server that is installed.
fn definitions(paths: &XdgPaths) -> Vec<ServerDefinition> {
    let catalog = load_catalog(paths, &mut std::io::sink());
    let servers_dir = paths.servers_dir();
    catalog
        .iter()
        .filter_map(|spec| definition(spec, &servers_dir))
        .collect()
}

fn definition(spec: &ServerSpec, servers_dir: &Path) -> Option<ServerDefinition> {
    let location = locate_server(spec, servers_dir, &[])?;
    Some(ServerDefinition {
        name: spec.name.clone(),
        command: ServerCommand {
            program: location.path().to_path_buf(),
            args: spec.args().to_vec(),
        },
        languages: spec.languages.clone(),
        root_markers: spec.root_markers.clone(),
        initialization_options: spec.init_options.as_ref().and_then(table_to_json),
        settings: spec.settings.as_ref().and_then(table_to_json),
    })
}

fn table_to_json(table: &toml::Table) -> Option<lsp_types::LSPAny> {
    serde_json::to_value(table).ok()
}

#[cfg(test)]
mod tests {
    use ruvi_core::coords::ByteIdx;
    use ruvi_core::editor::{EditorState, MemoryClipboard};
    use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};

    use super::*;

    fn editor() -> EditorState {
        EditorState::with_options(Default::default(), Box::new(MemoryClipboard::new()))
    }

    fn type_text(editor: &mut EditorState, id: BufferId, at: usize, text: &str) {
        let buf = editor.buffer_mut(id).unwrap();
        let changes =
            ChangeSet::from_edits(vec![Edit::new(ByteIdx(at), ByteIdx(at), text)], buf.rope())
                .unwrap();
        buf.commit(Transaction::new(changes, None, None, None, TxOrigin::User))
            .unwrap();
    }

    #[test]
    fn open_change_save_and_close_follow_the_buffers() {
        let mut ed = editor();
        let mut tracker = DocTracker::default();
        let path = PathBuf::from("/work/a.rs");
        let id = ed.open_text("fn a() {}\n", Some(path.clone()));

        let cmds = tracker.poll(&ed);
        assert!(
            matches!(&cmds[..], [SyncCommand::Open { path: p, language, .. }] if *p == path && language == "rust"),
            "{cmds:?}"
        );
        assert!(tracker.poll(&ed).is_empty(), "nothing changed");

        type_text(&mut ed, id, 0, "// hi\n");
        type_text(&mut ed, id, 0, "// ho\n");
        let cmds = tracker.poll(&ed);
        assert!(
            matches!(&cmds[..], [SyncCommand::Change { update: DocUpdate::Incremental(c), .. }] if c.len() == 2),
            "two edits in one burst become one didChange: {cmds:?}"
        );

        let cmds = tracker.saved(&ed, id);
        assert!(matches!(&cmds[..], [SyncCommand::Save { .. }]), "{cmds:?}");

        ed.buffer_mut(id)
            .unwrap()
            .set_path(Some(PathBuf::from("/work/b.rs")));
        let cmds = tracker.poll(&ed);
        assert!(
            matches!(&cmds[..], [SyncCommand::Close { path: old }, SyncCommand::Open { path: new, .. }]
                if old == &path && new == &PathBuf::from("/work/b.rs")),
            "{cmds:?}"
        );

        ed.buffer_mut(id).unwrap().set_path(None);
        assert!(matches!(
            &tracker.poll(&ed)[..],
            [SyncCommand::Close { .. }]
        ));
    }

    fn press(c: char) -> KeyPress {
        KeyPress::char(c)
    }

    #[test]
    fn each_root_is_asked_once_and_only_y_trusts() {
        let mut prompts = TrustPrompts::default();
        assert!(
            prompts.key(press('y')).is_none(),
            "no prompt, key is not ours"
        );
        prompts.push("taplo".into(), PathBuf::from("/work"));
        prompts.push("lua_ls".into(), PathBuf::from("/work"));
        prompts.push("taplo".into(), PathBuf::from("/other"));
        assert_eq!(prompts.queue.len(), 2, "same root is asked once");
        let dialog = prompts.current().unwrap().dialog();
        assert!(dialog.body[0].contains("taplo"), "{:?}", dialog.body);
        assert!(dialog.body[0].contains("/work"), "{:?}", dialog.body);
        let keys: Vec<_> = dialog.choices.iter().map(|c| c.key.as_str()).collect();
        assert_eq!(keys, ["y", "n / Esc"], "the dialog names the keys it reads");

        assert_eq!(
            prompts.key(press('x')),
            Some(None),
            "other keys keep it open"
        );
        assert_eq!(
            prompts.key(press('y')),
            Some(Some(TrustAnswer::Yes(PathBuf::from("/work"))))
        );
        assert_eq!(
            prompts.key(KeyPress::new(KeyCode::Esc, Default::default())),
            Some(Some(TrustAnswer::No))
        );
        prompts.push("taplo".into(), PathBuf::from("/work"));
        assert!(
            prompts.current().is_none(),
            "a declined root is not asked again"
        );
    }

    #[test]
    fn forgetting_everything_announces_all_files_again() {
        let mut ed = editor();
        ed.open_text("fn a() {}\n", Some(PathBuf::from("/w/a.rs")));
        let mut tracker = DocTracker::default();
        assert_eq!(tracker.poll(&ed).len(), 1);
        assert!(tracker.poll(&ed).is_empty());
        tracker.forget_all();
        assert!(matches!(
            tracker.poll(&ed).as_slice(),
            [SyncCommand::Open { .. }]
        ));
    }

    #[test]
    fn forgetting_a_root_announces_its_files_again() {
        let mut ed = editor();
        let mut tracker = DocTracker::default();
        ed.open_text("a", Some(PathBuf::from("/work/a.lua")));
        ed.open_text("b", Some(PathBuf::from("/other/b.lua")));
        assert_eq!(tracker.poll(&ed).len(), 2);
        tracker.forget_under(Path::new("/work"));
        let cmds = tracker.poll(&ed);
        assert!(
            matches!(&cmds[..], [SyncCommand::Open { path, .. }] if path == &PathBuf::from("/work/a.lua")),
            "{cmds:?}"
        );
    }

    #[test]
    fn a_long_burst_falls_back_to_the_full_text() {
        let mut ed = editor();
        let mut tracker = DocTracker::default();
        let id = ed.open_text("x\n", Some(PathBuf::from("/work/a.lua")));
        tracker.poll(&ed);
        for _ in 0..70 {
            type_text(&mut ed, id, 0, "y");
        }
        let cmds = tracker.poll(&ed);
        assert!(
            matches!(&cmds[..], [SyncCommand::Change { update: DocUpdate::Full(t), .. }] if t.len_chars() == 72),
            "{cmds:?}"
        );
    }

    #[test]
    fn files_without_a_filetype_are_not_synced() {
        let mut ed = editor();
        let mut tracker = DocTracker::default();
        ed.open_text("data", Some(PathBuf::from("/work/LICENSE")));
        ed.open_text("scratch", None);
        assert!(tracker.poll(&ed).is_empty());
    }
}
