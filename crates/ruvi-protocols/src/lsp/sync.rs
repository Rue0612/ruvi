//! Keeps language servers' copies of open files in step with the editor
//! (`didOpen`, `didChange`, `didSave`, `didClose`).
//!
//! The editor thread never waits on a server: it sends [`SyncCommand`]s to a
//! background thread ([`SyncHandle`]) that owns the [`LspManager`] and a small
//! tokio runtime. The runtime and the thread start on the first command, so
//! an editor session without language servers pays for neither.
//!
//! A change arrives as a [`DocUpdate`]: the recorded edits since the last
//! version the servers saw ([`DocUpdate::Incremental`], converted here with
//! each server's own position encoding), or the whole text
//! ([`DocUpdate::Full`]) when the buffer's history no longer reaches back
//! that far, or when a server only accepts full syncs.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;
use tokio::sync::mpsc as async_mpsc;

use super::connection::Incoming;
use super::manager::{LspManager, ServerDefinition, ServerEvent, ServerKey, WorkspaceTrust};
use super::progress;
#[cfg(test)]
pub(super) use super::sync_docs::Documents;
#[cfg(not(test))]
use super::sync_docs::Documents;
use super::sync_pending::{Question, spawn_resolve};

/// How long [`SyncHandle::shutdown`] waits for servers to exit.
pub const SHUTDOWN_WAIT: Duration = Duration::from_secs(2);

pub use super::sync_status::LspStatus;
pub use super::sync_types::{
    ClosedFileProblems, DiagnosticsUpdate, DocUpdate, SyncCommand, SyncNotice, content_changes,
};

/// Sends [`SyncCommand`]s to the sync thread.
#[derive(Debug)]
pub struct SyncHandle {
    tx: async_mpsc::UnboundedSender<Msg>,
    notices: Receiver<SyncNotice>,
    status: Arc<Mutex<LspStatus>>,
    thread: Option<JoinHandle<()>>,
}

/// Queues [`SyncCommand`]s from any thread (see [`SyncHandle::sender`]).
#[derive(Clone, Debug)]
pub struct SyncSender(async_mpsc::UnboundedSender<Msg>);

impl SyncSender {
    /// Queues `command`. Never blocks.
    pub fn send(&self, command: SyncCommand) {
        let _ = self.0.send(Msg::Doc(command));
    }
}

#[derive(Debug)]
enum Msg {
    Doc(SyncCommand),
    Shutdown,
}

/// Called after each [`SyncNotice`] is queued, so an editor that sleeps
/// until its next event wakes up to read it. Must not block.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// Queues notices for the editor and wakes it.
#[derive(Clone)]
pub(super) struct Notifier {
    tx: Sender<SyncNotice>,
    wake: Waker,
}

impl Notifier {
    pub(super) fn send(&self, notice: SyncNotice) {
        if self.tx.send(notice).is_ok() {
            (self.wake)();
        }
    }
}

/// Builds what the sync thread needs; runs on that thread, so reading
/// catalogs and probing for server programs never delays the editor.
pub type Setup = Box<dyn FnOnce() -> (Vec<ServerDefinition>, Arc<dyn WorkspaceTrust>) + Send>;

impl SyncHandle {
    /// Starts the sync thread. It builds its server list with `setup`
    /// before it handles the first command.
    ///
    /// Returns `None` when the thread cannot be created.
    #[must_use]
    pub fn spawn(setup: Setup) -> Option<Self> {
        Self::spawn_with_waker(setup, Arc::new(|| {}))
    }

    /// Like [`spawn`](Self::spawn), calling `wake` after every notice.
    #[must_use]
    pub fn spawn_with_waker(setup: Setup, wake: Waker) -> Option<Self> {
        let (tx, rx) = async_mpsc::unbounded_channel();
        let (notice_tx, notices) = mpsc::channel();
        let notifier = Notifier {
            tx: notice_tx,
            wake,
        };
        let status: Arc<Mutex<LspStatus>> = Arc::default();
        let shown = Arc::clone(&status);
        let thread = std::thread::Builder::new()
            .name("ruvi-lsp".to_owned())
            .spawn(move || run(rx, &notifier, &shown, setup))
            .ok()?;
        Some(Self {
            tx,
            notices,
            status,
            thread: Some(thread),
        })
    }

    /// The servers' state for `:lspinfo`. Never waits for a server.
    #[must_use]
    pub fn status(&self) -> LspStatus {
        self.status
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The next notice for the user, if one is waiting. Never blocks.
    #[must_use]
    pub fn try_notice(&self) -> Option<SyncNotice> {
        self.notices.try_recv().ok()
    }

    /// Queues `command`. Never blocks.
    pub fn send(&self, command: SyncCommand) {
        let _ = self.tx.send(Msg::Doc(command));
    }

    /// A handle that can queue commands from another thread.
    #[must_use]
    pub fn sender(&self) -> SyncSender {
        SyncSender(self.tx.clone())
    }

    /// Stops the servers and the thread, waiting at most [`SHUTDOWN_WAIT`]
    /// (the servers are killed when the process exits).
    pub fn shutdown(mut self) {
        let _ = self.tx.send(Msg::Shutdown);
        let Some(thread) = self.thread.take() else {
            return;
        };
        let deadline = std::time::Instant::now() + SHUTDOWN_WAIT;
        while !thread.is_finished() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        if thread.is_finished() {
            let _ = thread.join();
        }
    }
}

fn run(
    mut rx: async_mpsc::UnboundedReceiver<Msg>,
    notices: &Notifier,
    status: &Mutex<LspStatus>,
    setup: Setup,
) {
    let publish = |docs: &Documents| {
        *status.lock().unwrap_or_else(PoisonError::into_inner) = docs.status();
    };
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        log::warn!(target: "ruvi::lsp", "cannot start the async runtime");
        return;
    };
    runtime.block_on(async move {
        let (definitions, trust) = setup();
        let (manager, mut events) = LspManager::new(definitions, trust);
        let (start_tx, mut start_rx) = async_mpsc::unbounded_channel();
        let mut docs = Documents::with_start_sender(manager, start_tx);
        publish(&docs);
        loop {
            tokio::select! {
                msg = rx.recv() => match msg {
                    Some(Msg::Doc(SyncCommand::Nav(request))) => {
                        docs.ask(Question::Nav(request, notices.clone()));
                    }
                    Some(Msg::Doc(SyncCommand::InlayHints(request))) => {
                        docs.ask(Question::InlayHints(request, notices.clone()));
                    }
                    Some(Msg::Doc(SyncCommand::Colors(request))) => {
                        docs.ask(Question::Colors(request, notices.clone()));
                    }
                    Some(Msg::Doc(SyncCommand::Completion(request))) => {
                        docs.ask(Question::Completion(request, notices.clone()));
                    }
                    Some(Msg::Doc(SyncCommand::Find(request))) => {
                        docs.ask(Question::Find(request, notices.clone()));
                    }
                    Some(Msg::Doc(SyncCommand::Resolve(request))) => {
                        spawn_resolve(docs.attached_clients(&request.path), *request, notices);
                    }
                    Some(Msg::Doc(SyncCommand::Refactor(request))) => {
                        docs.ask(Question::Refactor(request, notices.clone()));
                    }
                    Some(Msg::Doc(SyncCommand::WillRename(rename))) => {
                        docs.will_rename(rename, notices);
                    }
                    Some(Msg::Doc(SyncCommand::Reload(definitions))) => {
                        docs.reload(definitions).await;
                        publish(&docs);
                        notices.send(SyncNotice::Reloaded);
                    }
                    Some(Msg::Doc(SyncCommand::Restart(name))) => {
                        docs.restart(name.as_deref()).await;
                        publish(&docs);
                    }
                    Some(Msg::Doc(command)) => {
                        let moves_files =
                            matches!(command, SyncCommand::Open { .. } | SyncCommand::Close { .. });
                        docs.handle(command).await;
                        if moves_files {
                            publish(&docs);
                        }
                        for key in docs.untrusted.drain(..) {
                            notices.send(SyncNotice::Untrusted {
                                server: key.name,
                                root: key.root,
                            });
                        }
                        for (key, file) in docs.library_questions.drain(..) {
                            notices.send(SyncNotice::Libraries {
                                server: key.name,
                                root: key.root,
                                file,
                            });
                        }
                        for key in docs.off_limits.drain(..) {
                            notices.send(SyncNotice::OffLimits { root: key.root });
                        }
                    }
                    Some(Msg::Shutdown) | None => break,
                },
                Some(finished) = start_rx.recv() => {
                    docs.finish_start(finished);
                    publish(&docs);
                }
                Some((key, event)) = events.recv() => match event {
                    ServerEvent::Message(message) => on_message(&mut docs, notices, &key, message),
                    ServerEvent::Ended => {
                        if docs.server_ended(&key) {
                            publish(&docs);
                            notices.send(SyncNotice::Stopped { server: key.name });
                        }
                    }
                },
            }
        }
        docs.manager.stop_all().await;
    });
}

/// Passes on what the server `key` sent.
fn on_message(docs: &mut Documents, notices: &Notifier, key: &ServerKey, message: Incoming) {
    match message {
        Incoming::Notification(note) if note.method == "textDocument/publishDiagnostics" => {
            if let Some(notice) = docs.published(key, note.params) {
                notices.send(notice);
            }
        }
        Incoming::Notification(note) if note.method == "$/progress" => {
            if let Some(event) = progress::parse(&key.name, note.params) {
                notices.send(SyncNotice::Progress(event));
            }
        }
        Incoming::Request(req) => {
            log::debug!(target: "ruvi::lsp", "{}: unhandled request {}", key.name, req.method);
        }
        Incoming::Notification(_) => {}
    }
}

#[cfg(test)]
#[path = "sync_tests.rs"]
pub(super) mod tests;

#[cfg(test)]
#[path = "sync_startup_tests.rs"]
mod startup_tests;

#[cfg(test)]
#[path = "sync_pending_tests.rs"]
mod pending_tests;

#[cfg(test)]
#[path = "sync_lifecycle_tests.rs"]
mod lifecycle_tests;

#[cfg(test)]
#[path = "sync_closed_files_tests.rs"]
pub(super) mod closed_files_tests;
