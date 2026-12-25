//! Files, and questions about them, that wait for language servers to start.

use std::path::Path;
use std::sync::Arc;

use ropey::Rope;
use ruvi_core::tx::BufferVersion;

use super::LspClient;
use super::complete::CompletionRequest;
use super::manager::ServerKey;
use super::navigate::NavRequest;
use super::refactor::RefactorRequest;
use super::sync::Notifier;

/// A question about a file, with where its answer goes.
pub(super) enum Question {
    Nav(NavRequest, Notifier),
    Completion(CompletionRequest, Notifier),
    Refactor(Box<RefactorRequest>, Notifier),
}

impl Question {
    pub(super) fn path(&self) -> &Path {
        match self {
            Self::Nav(request, _) => &request.path,
            Self::Completion(request, _) => &request.path,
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
    /// Queues `question`. Only the newest completion question matters.
    pub(super) fn queue(&mut self, question: Question) {
        if question.is_completion() {
            self.questions.retain(|q| !q.is_completion());
        }
        self.questions.push(question);
    }
}
