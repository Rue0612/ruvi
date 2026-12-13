//! The editor side of the language server client.
//!
//! [`sync`] owns the background thread that talks to the servers and tells
//! them which files are open and what changed. The other modules turn what
//! the servers answer into editor changes: [`diagnostics`] for published
//! diagnostics, [`nav`] for hover and the "go to" keys, and [`refactor`] for
//! rename and code actions. The protocol itself lives in
//! [`ruvi_protocols::lsp`].

pub mod diagnostics;
pub mod nav;
pub mod refactor;
pub mod sync;
