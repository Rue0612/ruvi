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

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::overlays::{DialogSnapshot, ProgressSnapshot};
use ruvi_core::packages::servers::{ServerSpec, locate_server};
use ruvi_protocols::lsp::manager::{ServerDefinition, WorkspaceTrust};
use ruvi_protocols::lsp::sync::{
    DiagnosticsUpdate, Setup, SyncCommand, SyncHandle, SyncNotice, Waker,
};
use ruvi_protocols::lsp::{ServerCommand, lsp_types};

use super::diagnostics;
pub use super::doc_tracker::DocTracker;
use super::progress::ProgressTracker;
use super::sync_actions::{OpenMenu, PendingNav, PendingRefactor};
use super::sync_completion::CompletionState;
use super::trust::{ServerGate, TrustAnswer, TrustPrompts};
use crate::config::{LspProgressConfig, TrustedRoots, XdgPaths};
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
    trusted_file: PathBuf,
    paths: XdgPaths,
    prompts: TrustPrompts,
    /// Folders where Ruvi already said that no server runs.
    off_limits: BTreeSet<PathBuf>,
    /// Whether the current prompt is on the screen.
    shown: bool,
    /// Diagnostics that arrived while typing in Insert mode: the newest per
    /// file and server, shown when Insert mode ends (`update_in_insert = false`).
    pending_diagnostics: Vec<DiagnosticsUpdate>,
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
    /// A message for the command line, taken by [`take_message`](Self::take_message).
    pub(super) message: Option<String>,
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
            let trust: Arc<dyn WorkspaceTrust> = Arc::new(ServerGate {
                roots: shared,
                plugin_data: paths.plugin_data_root(),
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
            off_limits: BTreeSet::new(),
            shown: false,
            pending_diagnostics: Vec::new(),
            pending_nav: None,
            next_nav_id: 0,
            pending_refactor: None,
            next_refactor_id: 0,
            menu: None,
            completion: CompletionState::default(),
            message: None,
            progress: progress.enabled.then(|| {
                ProgressTracker::new(Duration::from_millis(progress.linger_ms), Instant::now())
            }),
            shown_progress: None,
        })
    }

    /// A tracker over an already running sync thread (tests build the
    /// thread with fake servers).
    #[cfg(test)]
    pub(super) fn for_tests(handle: SyncHandle) -> Self {
        Self {
            tracker: DocTracker::default(),
            handle,
            trusted: Arc::new(RwLock::new(TrustedRoots::default())),
            trusted_file: PathBuf::new(),
            paths: XdgPaths::from_dirs(PathBuf::new(), PathBuf::new(), PathBuf::new()),
            prompts: TrustPrompts::default(),
            off_limits: BTreeSet::new(),
            shown: false,
            pending_diagnostics: Vec::new(),
            pending_nav: None,
            next_nav_id: 0,
            pending_refactor: None,
            next_refactor_id: 0,
            menu: None,
            completion: CompletionState::default(),
            message: None,
            progress: None,
            shown_progress: None,
        }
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
                SyncNotice::OffLimits { root } => {
                    if self.off_limits.insert(root) {
                        self.message = Some(OFF_LIMITS_MESSAGE.to_owned());
                    }
                }
                SyncNotice::Diagnostics(update) => {
                    self.pending_diagnostics
                        .retain(|old| old.path != update.path || old.server != update.server);
                    self.pending_diagnostics.push(update);
                }
                SyncNotice::Nav(reply) => changed |= self.finish_nav(editor, reply),
                SyncNotice::Refactor(reply) => changed |= self.finish_refactor(editor, reply),
                SyncNotice::Completion(reply) => changed |= self.finish_completion(editor, reply),
                SyncNotice::Reloaded => {
                    self.tracker.forget_all();
                    self.completion.forget_unsupported();
                }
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

    /// Answers the trust dialog with the choice at `choice`. `None` when no
    /// trust question is open; otherwise the status message to show.
    pub fn answer_trust(&mut self, choice: usize) -> Option<String> {
        let answer = self.prompts.answer(choice)?;
        self.shown = false;
        Some(match answer {
            TrustAnswer::No => "Language servers stay off for that folder this session".to_owned(),
            TrustAnswer::Yes(root) => self.trust(&root),
        })
    }

    pub(super) fn trust(&mut self, root: &Path) -> String {
        let mut saved = Ok(());
        if let Ok(mut roots) = self.trusted.write() {
            roots.trust(root);
            saved = roots.save_to_path(&self.trusted_file);
        }
        self.tracker.forget_under(root);
        self.completion.forget_unsupported();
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
#[path = "sync_tests.rs"]
mod tests;
