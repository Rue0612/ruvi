//! The editor side of the language server client.
//!
//! [`sync`] owns the background thread that talks to the servers and tells
//! them which files are open and what changed. The other modules turn what
//! the servers answer into editor changes: [`diagnostics`] for published
//! diagnostics, [`nav`] for hover and the "go to" keys, [`refactor`] for
//! rename and code actions, and [`progress`] for the work progress window.
//! The protocol itself lives in [`ruvi_protocols::lsp`].

pub mod diagnostics;
mod doc_tracker;
pub mod format;
pub mod nav;
pub mod progress;
pub mod refactor;
pub mod sync;
mod sync_actions;
pub(crate) mod trust;
