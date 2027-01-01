//! Files, and questions about them, that wait for language servers to start.

use std::path::Path;
use std::sync::Arc;

use ropey::Rope;
use ruvi_core::tx::BufferVersion;

use super::LspClient;
use super::complete::CompletionRequest;
use super::library_files::LibraryFiles;
use super::lines::LinesRequest;
use super::manager::ServerKey;
use super::navigate::NavRequest;
use super::project_symbols::FindRequest;
use super::refactor::RefactorRequest;
use super::resolve::ResolveRequest;
use super::sync::{Notifier, SyncNotice};
use super::{complete, inlay, name_colors, navigate, project_symbols, resolve};

/// A question about a file, with where its answer goes.
pub(super) enum Question {
    Nav(NavRequest, Notifier),
    Completion(CompletionRequest, Notifier),
    InlayHints(LinesRequest, Notifier),
    Colors(LinesRequest, Notifier),
    Find(FindRequest, Notifier),
    Refactor(Box<RefactorRequest>, Notifier),
}

impl Question {
    pub(super) fn path(&self) -> &Path {
        match self {
            Self::Nav(request, _) => &request.path,
            Self::Completion(request, _) => &request.path,
            Self::InlayHints(request, _) | Self::Colors(request, _) => &request.path,
            Self::Find(request, _) => &request.path,
            Self::Refactor(request, _) => &request.path,
        }
    }

    pub(super) const fn is_completion(&self) -> bool {
        matches!(self, Self::Completion(..))
    }

    /// Whether `clients` can answer although other servers of the file are
    /// still starting. Completion is asked while typing, so any server that
    /// offers it will do. The rest wait: a jump or a rename from the wrong
    /// server is worse than a late one.
    pub(super) fn answerable_by(&self, clients: &[Arc<LspClient>]) -> bool {
        self.is_completion()
            && clients
                .iter()
                .any(|client| client.capabilities().completion_provider.is_some())
    }
}

/// The newest text of a file some of whose servers are still starting.
pub(super) struct PendingDoc {
    pub(super) language: String,
    pub(super) version: BufferVersion,
    pub(super) text: Rope,
    /// Servers that did not start yet. Empty after a reload, until the
    /// editor announces the file again.
    pub(super) servers: Vec<ServerKey>,
    pub(super) questions: Vec<Question>,
}

impl PendingDoc {
    /// Queues `question`. Only the newest completion question matters. Those
    /// about hints and colors add up, one for each range of lines that shows:
    /// a newer one replaces only the same range, or one about an older text.
    pub(super) fn queue(&mut self, question: Question) {
        if question.is_completion() {
            self.questions.retain(|q| !q.is_completion());
        } else {
            self.questions.retain(|q| match (q, &question) {
                (Question::InlayHints(old, _), Question::InlayHints(new, _))
                | (Question::Colors(old, _), Question::Colors(new, _)) => {
                    old.version == new.version && old.lines != new.lines
                }
                _ => true,
            });
        }
        self.questions.push(question);
    }
}

/// Asks `clients` for hover or a "go to" answer, in the background.
pub(super) fn spawn_nav(
    clients: Vec<Arc<LspClient>>,
    request: NavRequest,
    library: LibraryFiles,
    notices: &Notifier,
) {
    let notices = notices.clone();
    tokio::spawn(async move {
        let reply = navigate::run(clients, request, library).await;
        notices.send(SyncNotice::Nav(reply));
    });
}

/// Asks `clients` for completion, in the background.
pub(super) fn spawn_completion(
    clients: Vec<Arc<LspClient>>,
    request: CompletionRequest,
    notices: &Notifier,
) {
    let notices = notices.clone();
    tokio::spawn(async move {
        let reply = complete::run(clients, request).await;
        notices.send(SyncNotice::Completion(reply));
    });
}

/// Asks the entry's server among `clients` for its import, in the background.
pub(super) fn spawn_resolve(
    clients: Vec<Arc<LspClient>>,
    request: ResolveRequest,
    notices: &Notifier,
) {
    let notices = notices.clone();
    tokio::spawn(async move {
        let reply = resolve::run(clients, request).await;
        notices.send(SyncNotice::Resolved(reply));
    });
}

/// Searches the project's symbols with `clients`, in the background.
pub(super) fn spawn_find(clients: Vec<Arc<LspClient>>, request: FindRequest, notices: &Notifier) {
    let notices = notices.clone();
    tokio::spawn(async move {
        let reply = project_symbols::run(clients, request).await;
        notices.send(SyncNotice::Found(reply));
    });
}

/// Asks `clients` for inlay hints, in the background.
pub(super) fn spawn_inlay_hints(
    clients: Vec<Arc<LspClient>>,
    request: LinesRequest,
    notices: &Notifier,
) {
    let notices = notices.clone();
    tokio::spawn(async move {
        let reply = inlay::run(clients, request).await;
        notices.send(SyncNotice::InlayHints(reply));
    });
}

/// Asks `clients` what the names are, in the background.
pub(super) fn spawn_colors(
    clients: Vec<Arc<LspClient>>,
    request: LinesRequest,
    notices: &Notifier,
) {
    let notices = notices.clone();
    tokio::spawn(async move {
        let reply = name_colors::run(clients, request).await;
        notices.send(SyncNotice::Colors(reply));
    });
}
