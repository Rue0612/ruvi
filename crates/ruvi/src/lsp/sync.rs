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
//! What the servers report with `$/progress` goes to the shared progress
//! window ([`super::progress::ProgressOverlay`]).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::overlays::DialogSnapshot;
use ruvi_core::packages::servers::{ServerSpec, locate_server};
use ruvi_protocols::lsp::manager::{ServerDefinition, WorkspaceTrust};
use ruvi_protocols::lsp::progress::ProgressEvent;
use ruvi_protocols::lsp::sync::{
    DiagnosticsUpdate, LspStatus, Setup, SyncCommand, SyncHandle, SyncNotice, Waker,
};
use ruvi_protocols::lsp::{ServerCommand, lsp_types};

use super::diagnostics;
pub use super::doc_tracker::DocTracker;
use super::file_problems::FileProblems;
use super::libraries::{LIBRARIES_ARG, LibraryPrompt};
use super::path_rename::PendingPathRename;
use super::signature::SignatureState;
use super::snippet_fields::SnippetFields;
use super::sync_accept::Accepting;
use super::sync_actions::{OpenMenu, PendingNav, PendingRefactor};
use super::sync_completion::CompletionState;
use super::sync_symbols::SymbolAnswers;
use super::trust::{ServerGate, TrustAnswer, TrustPrompts};
use super::view_requests::Views;
use super::word_uses::WordState;
use crate::config::{ConfigError, TrustedRoots, XdgPaths};
use crate::path_completion::PathLister;
use crate::servers::load_catalog;

/// Shown once per folder that belongs to a plugin.
const OFF_LIMITS_MESSAGE: &str =
    "No language server here: plugins and agents write this folder without your review";

/// The tracker plus the thread that talks to the servers.
#[derive(Debug)]
pub struct LspSync {
    pub(super) tracker: DocTracker,
    pub(super) handle: SyncHandle,
    trusted: Arc<RwLock<TrustedRoots>>,
    pub(super) gate: Arc<ServerGate>,
    trusted_file: PathBuf,
    paths: XdgPaths,
    pub(super) prompts: TrustPrompts,
    /// Folders where Ruvi already said that no server runs.
    off_limits: BTreeSet<PathBuf>,
    /// Whether the current prompt is on the screen.
    shown: bool,
    /// Diagnostics that arrived while typing in Insert mode: the newest per
    /// file and server, shown when Insert mode ends (`update_in_insert = false`).
    pending_diagnostics: Vec<DiagnosticsUpdate>,
    /// What the file tree marks.
    pub(crate) files: FileProblems,
    /// The rename in the file tree that waits for the servers.
    pub(super) path_rename: PendingPathRename,
    /// The hover / go-to question in flight (a new one replaces it).
    pub(super) pending_nav: Option<PendingNav>,
    pub(super) next_nav_id: u64,
    /// The rename or code action question in flight.
    pub(super) pending_refactor: Option<PendingRefactor>,
    pub(super) next_refactor_id: u64,
    /// The code action list being shown.
    pub(super) menu: Option<OpenMenu>,
    /// The completion menu and its question in flight.
    pub(super) completion: CompletionState,
    /// The entry that was accepted and waits for its import.
    pub(super) accepting: Accepting,
    /// The signature of the call being typed.
    pub(super) signature: SignatureState,
    /// Folders of the paths being typed.
    pub(super) folders: PathLister,
    /// The snippets being filled in.
    pub(super) snippets: SnippetFields,
    /// What was asked about the lines on the screen.
    pub(super) views: Views,
    /// The uses of what is under the cursor.
    pub(super) word: WordState,
    /// Symbols for the picker to list.
    pub(super) symbols: SymbolAnswers,
    /// A message for the command line, taken by [`take_message`](Self::take_message).
    pub(super) message: Option<String>,
    /// `$/progress` notifications received since the last [`drain_progress`](Self::drain_progress).
    pending_progress: Vec<ProgressEvent>,
}

impl LspSync {
    /// Starts the sync thread. `None` when it cannot start. `wake` is
    /// called (from that thread) whenever a server has news for the editor.
    /// Files show with `icons` in the completion menu, or without.
    #[must_use]
    pub fn start(paths: XdgPaths, trusted: TrustedRoots, icons: bool, wake: Waker) -> Option<Self> {
        let lister = PathLister::new(icons, Arc::clone(&wake));
        let trusted = Arc::new(RwLock::new(trusted));
        let trusted_file = paths.trusted_roots_file();
        let gate = Arc::new(ServerGate {
            roots: Arc::clone(&trusted),
            plugin_data: paths.plugin_data_root(),
        });
        let shared_gate = Arc::clone(&gate);
        let reload_paths = paths.clone();
        let setup: Setup =
            Box::new(move || (definitions(&paths), shared_gate as Arc<dyn WorkspaceTrust>));
        Some(Self {
            tracker: DocTracker::default(),
            handle: SyncHandle::spawn_with_waker(setup, wake)?,
            trusted,
            gate,
            trusted_file,
            paths: reload_paths,
            prompts: TrustPrompts::default(),
            off_limits: BTreeSet::new(),
            shown: false,
            pending_diagnostics: Vec::new(),
            files: FileProblems::default(),
            path_rename: PendingPathRename::default(),
            pending_nav: None,
            next_nav_id: 0,
            pending_refactor: None,
            next_refactor_id: 0,
            menu: None,
            completion: CompletionState::default(),
            accepting: Accepting::default(),
            signature: SignatureState::default(),
            folders: lister,
            snippets: SnippetFields::default(),
            views: Views::default(),
            word: WordState::default(),
            symbols: SymbolAnswers::default(),
            message: None,
            pending_progress: Vec::new(),
        })
    }

    /// A tracker over an already running sync thread (tests build the
    /// thread with fake servers).
    #[cfg(test)]
    pub(crate) fn for_tests(handle: SyncHandle) -> Self {
        let trusted = Arc::new(RwLock::new(TrustedRoots::default()));
        let gate = Arc::new(ServerGate {
            roots: Arc::clone(&trusted),
            plugin_data: PathBuf::from("/ruvi-test-no-plugins"),
        });
        Self {
            tracker: DocTracker::default(),
            handle,
            trusted,
            gate,
            trusted_file: PathBuf::new(),
            paths: XdgPaths::from_dirs(PathBuf::new(), PathBuf::new(), PathBuf::new()),
            prompts: TrustPrompts::default(),
            off_limits: BTreeSet::new(),
            shown: false,
            pending_diagnostics: Vec::new(),
            files: FileProblems::default(),
            path_rename: PendingPathRename::default(),
            pending_nav: None,
            next_nav_id: 0,
            pending_refactor: None,
            next_refactor_id: 0,
            menu: None,
            completion: CompletionState::default(),
            accepting: Accepting::default(),
            signature: SignatureState::default(),
            folders: PathLister::new(false, Arc::new(|| {})),
            snippets: SnippetFields::default(),
            views: Views::default(),
            word: WordState::default(),
            symbols: SymbolAnswers::default(),
            message: None,
            pending_progress: Vec::new(),
        }
    }

    #[cfg(test)]
    pub(crate) fn save_trust_in(&mut self, file: &Path) {
        self.trusted_file = file.to_path_buf();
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
                SyncNotice::Libraries { server, root, file } => {
                    let opened = Some((server, file));
                    self.prompts.push_libraries(LibraryPrompt { root, opened });
                }
                SyncNotice::OffLimits { root } => {
                    if self.off_limits.insert(root) {
                        self.message = Some(OFF_LIMITS_MESSAGE.to_owned());
                    }
                }
                SyncNotice::Stopped { server } => {
                    self.files.forget_server(Some(&server));
                    self.message = Some(format!(
                        "{server} stopped by itself (:lsprestart starts it again)"
                    ));
                }
                SyncNotice::Diagnostics(update) => {
                    self.pending_diagnostics
                        .retain(|old| old.path != update.path || old.server != update.server);
                    self.pending_diagnostics.push(update);
                }
                SyncNotice::ClosedFile(news) => changed |= self.files.record(news),
                SyncNotice::Nav(reply) => changed |= self.finish_nav(editor, reply),
                SyncNotice::Refactor(reply) => changed |= self.finish_refactor(editor, reply),
                SyncNotice::WillRename(rename, out) => self.path_rename_answered(rename, out),
                SyncNotice::Completion(reply) => changed |= self.finish_completion(editor, reply),
                SyncNotice::Found(reply) => self.symbols.of_project = Some(reply),
                SyncNotice::Resolved(reply) => {
                    self.accepting.answer(reply);
                }
                SyncNotice::InlayHints(reply) => {
                    changed |= self.finish_inlay_hints(editor, reply);
                }
                SyncNotice::Colors(reply) => changed |= self.finish_colors(editor, reply),
                SyncNotice::Reloaded => {
                    self.tracker.forget_all();
                    self.files.forget_server(None);
                    self.completion.forget_unsupported();
                    self.views.forget();
                    self.word = WordState::default();
                }
                SyncNotice::Progress(event) => {
                    self.views.on_progress(&event);
                    self.pending_progress.push(event);
                }
            }
        }
        changed |= self.request_inlay_hints(editor, typing, Instant::now());
        if !typing {
            for update in std::mem::take(&mut self.pending_diagnostics) {
                self.files.open_file(&update);
                diagnostics::apply(editor, &update);
            }
        }
        editor.rebase_diagnostics();
        changed
    }

    /// Time until hints or colors are due for lines that were scrolled to, or
    /// again after a server's work, or `None` when none are.
    #[must_use]
    pub fn next_view_wait(&self, typing: bool, now: Instant) -> Option<Duration> {
        self.views.next_wait(typing, now)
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

    /// Drains `$/progress` events received since the last call.
    pub fn drain_progress(&mut self) -> Vec<ProgressEvent> {
        std::mem::take(&mut self.pending_progress)
    }

    /// Answers the trust dialog with the choice at `choice`. `None` when no
    /// trust question is open; otherwise the status message to show.
    pub fn answer_trust(&mut self, choice: usize) -> Option<String> {
        let answer = self.prompts.answer(choice)?;
        self.shown = false;
        Some(match answer {
            TrustAnswer::No => {
                "Language servers stay off for that folder this session (run :trust to enable)"
                    .to_owned()
            }
            TrustAnswer::Yes(root) => self.trust(&root),
            TrustAnswer::Libraries { root, allowed } => self.set_libraries(&root, allowed),
        })
    }

    /// Trusts the active buffer's workspace root or an explicit folder
    /// (`:trust [path]`), or asks about the libraries again (`:trust libraries`).
    ///
    /// Refuses paths inside the plugin data directory (`ServerGate::is_off_limits`)
    /// and returns the existing off-limits notice.
    pub fn trust_path(&mut self, editor: &EditorState, arg: Option<&str>) -> String {
        if arg == Some(LIBRARIES_ARG) {
            return self.ask_libraries(editor);
        }
        let (raw_path, root) = match self.resolve_trust_target(editor, arg) {
            Ok(pair) => pair,
            Err(msg) => return msg,
        };
        if self.gate.is_off_limits(&raw_path) || self.gate.is_off_limits(&root) {
            return OFF_LIMITS_MESSAGE.to_owned();
        }
        self.prompts.forget(&root);
        self.trust(&root)
    }

    fn resolve_trust_target(
        &self,
        editor: &EditorState,
        arg: Option<&str>,
    ) -> Result<(PathBuf, PathBuf), String> {
        if let Some(arg) = arg {
            let expanded = expand_tilde(arg);
            let abs = std::path::absolute(&expanded)
                .map_err(|err| format!("Cannot resolve path {arg}: {err}"))?;
            let root = if abs.is_file() {
                abs.parent().unwrap_or(&abs).to_path_buf()
            } else {
                abs.clone()
            };
            // Trust is kept for good: a typo must not cover whatever gets
            // that name later.
            if !root.is_dir() {
                return Err(format!("No such folder: {}", root.display()));
            }
            return Ok((abs, root));
        }
        if let Some(buf_path) = editor.active_buffer().path() {
            let abs = std::path::absolute(buf_path).unwrap_or_else(|_| buf_path.clone());
            let root = self
                .prompts
                .matching_root(&abs)
                .unwrap_or_else(|| ruvi_core::project::detect_project_root(&abs));
            return Ok((abs, root));
        }
        let cwd = std::env::current_dir()
            .map_err(|err| format!("Cannot determine workspace folder: {err}"))?;
        let root = ruvi_core::project::detect_project_root(&cwd);
        Ok((cwd, root))
    }

    /// Current snapshot of language servers for `:lspinfo`. Never blocks.
    #[must_use]
    pub fn status(&self) -> LspStatus {
        let mut snapshot = self.handle.status();
        snapshot
            .untrusted
            .retain(|key| !self.gate.is_trusted(&key.root));
        snapshot
    }

    /// Stops running language servers (all or matching `server`), clears their
    /// failed-start records, and forgets tracked documents so open buffers
    /// re-attach on the next sync tick. Never blocks.
    pub fn restart(&mut self, server: Option<&str>) -> String {
        if let Some(name) = server {
            let st = self.handle.status();
            let known = st.configured.is_empty()
                || st.configured.iter().any(|(n, _)| n == name)
                || st.running.iter().any(|(k, _)| k.name == name)
                || st.failed.iter().any(|(k, _)| k.name == name);
            if !known {
                return format!("Unknown language server: {name}");
            }
        }
        self.handle
            .send(SyncCommand::Restart(server.map(str::to_owned)));
        self.tracker.forget_all();
        self.files.forget_server(server);
        self.completion.forget_unsupported();
        self.views.forget();
        match server {
            Some(name) => format!("Restarting language server {name}"),
            None => "Restarting language servers".to_owned(),
        }
    }

    pub(crate) fn trust(&mut self, root: &Path) -> String {
        let saved = self.change_trust(|roots| roots.trust(root));
        self.tracker.forget_under(root);
        self.completion.forget_unsupported();
        self.views.forget();
        match saved {
            Ok(()) => format!("Trusted {}", root.display()),
            Err(err) => format!("Trusted {} for this session only: {err}", root.display()),
        }
    }

    /// Changes what the user trusts, and saves it.
    pub(super) fn change_trust(
        &self,
        change: impl FnOnce(&mut TrustedRoots),
    ) -> Result<(), ConfigError> {
        let Ok(mut roots) = self.trusted.write() else {
            return Ok(());
        };
        change(&mut roots);
        roots.save_to_path(&self.trusted_file).inspect_err(|err| {
            log::warn!(target: "ruvi::lsp", "cannot save trusted_roots.toml: {err}");
        })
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

fn table_to_json(table: &toml::Table) -> Option<lsp_types::LspAny> {
    serde_json::to_value(table).ok()
}

fn expand_tilde(path: &str) -> PathBuf {
    if path == "~"
        && let Ok(home) = etcetera::home_dir()
    {
        return home;
    }
    if let Some(rest) = path.strip_prefix("~/")
        && let Ok(home) = etcetera::home_dir()
    {
        return home.join(rest);
    }
    PathBuf::from(path)
}

#[cfg(test)]
#[path = "sync_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "sync_symbols_tests.rs"]
mod symbols_tests;
