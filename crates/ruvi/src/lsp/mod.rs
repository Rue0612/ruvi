//! The editor side of the language server client.
//!
//! [`sync`] owns the background thread that talks to the servers and tells
//! them which files are open and what changed. The other modules turn what
//! the servers answer into editor changes: [`diagnostics`] for published
//! diagnostics, [`file_problems`] for the marks of the file tree, [`path_rename`] for its renames, [`nav`] for hover and the "go to" keys, [`refactor`] and
//! [`rename_box`] for rename and code actions, [`menu`] and [`sync_completion`] for the
//! completion menu, [`sync_paths`] for file paths in it, [`snippet_fields`] for the fields of an accepted snippet,
//! [`signature`] for the signature of the call being typed, and [`progress`] for the work progress window.
//! [`hints`] and `name_colors` ask about the lines on the screen that `view_requests` picks.
//! The protocol itself lives in [`ruvi_protocols::lsp`].

pub mod diagnostics;
mod doc_links;
mod doc_tracker;
mod file_problems;
pub mod format;
pub mod hints;
mod libraries;
pub mod menu;
mod name_colors;
pub mod nav;
mod path_rename;
pub mod progress;
pub mod refactor;
pub(crate) mod rename_box;
mod signature;
mod snippet_fields;
pub mod sync;
mod sync_accept;
mod sync_actions;
mod sync_completion;
#[cfg(test)]
mod sync_completion_tests;
mod sync_paths;
mod sync_symbols;
pub(crate) mod trust;
mod view_requests;
mod word_uses;
