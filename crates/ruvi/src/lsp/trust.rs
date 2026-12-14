//! Workspace trust prompt queue for language servers.

use std::collections::{BTreeSet, VecDeque};
use std::path::PathBuf;

use ruvi_core::overlays::{DialogChoice, DialogSnapshot};

/// Index of "Trust" in the trust dialog.
pub(super) const TRUST_CHOICE: usize = 0;
/// Index of "Not now" in the trust dialog; cancelling picks it.
pub(super) const NOT_NOW_CHOICE: usize = 1;

/// A question about trusting one workspace root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct TrustPrompt {
    pub(super) server: String,
    pub(super) root: PathBuf,
}

impl TrustPrompt {
    pub(super) fn dialog(&self) -> DialogSnapshot {
        DialogSnapshot::new(
            "Trust this folder?",
            vec![
                format!(
                    "The language server {} wants to start in {}.",
                    self.server,
                    self.root.display()
                ),
                "It can run code from this folder (build scripts, macros). \
                 Only trust projects you know."
                    .to_owned(),
            ],
            vec![
                DialogChoice::new("Trust", Some('y')),
                DialogChoice::new("Not now", Some('n')),
            ],
            NOT_NOW_CHOICE,
        )
    }
}

/// The user's answer to a [`TrustPrompt`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum TrustAnswer {
    Yes(PathBuf),
    No,
}

/// Roots waiting for an answer. Each root is asked about once per session.
#[derive(Debug, Default)]
pub(super) struct TrustPrompts {
    asked: BTreeSet<PathBuf>,
    pub(super) queue: VecDeque<TrustPrompt>,
}

impl TrustPrompts {
    pub(super) fn push(&mut self, server: String, root: PathBuf) {
        if self.asked.insert(root.clone()) {
            self.queue.push_back(TrustPrompt { server, root });
        }
    }

    pub(super) fn current(&self) -> Option<&TrustPrompt> {
        self.queue.front()
    }

    /// Takes the answer to the current prompt (an index into its
    /// dialog's choices). `None` when there is no prompt.
    pub(super) fn answer(&mut self, choice: usize) -> Option<TrustAnswer> {
        let prompt = self.queue.pop_front()?;
        Some(if choice == TRUST_CHOICE {
            TrustAnswer::Yes(prompt.root)
        } else {
            TrustAnswer::No
        })
    }
}
