//! Built-in LSP client (T4.1).
//!
//! - [`capabilities`]: static and dynamically registered server features.
//! - [`connection`]: JSON-RPC request routing, `$/cancelRequest` on drop.
//! - [`client`]: spawning a server, `initialize`, typed requests,
//!   document versions with stale-result dropping, shutdown.
//! - [`mailbox`]: server messages queued so the newest replaces stale ones.
//! - [`manager`]: which servers run for a file, workspace roots, the
//!   Workspace Trust gate, routine server requests.
//! - [`sync`]: didOpen/didChange/didSave/didClose from the editor, on a background thread.
//! - [`navigate`]: hover and go to definition / references requests.
//! - [`progress`]: work done progress (`$/progress`) for the progress window.
//! - [`refactor`]: rename and code actions, as edit plans for the editor.
//! - [`position`]: LSP positions to rope byte offsets and back.
//! - [`edits`]: `TextEdit` application, format-on-save.
//! - [`diagnostics`]: published diagnostics per file and server.
//! - [`hover`]: hover contents as Markdown.
//! - [`inlay`]: inlay hints of a file.
//! - [`name_colors`]: what each name is, for its color (semantic tokens).
//! - [`lines`]: questions about a range of lines.
//! - [`complete`]: the completion request sent while typing.
//! - [`completion`]: menu entries, accepting items.
//! - [`resolve`]: the import of an accepted entry.
//! - [`snippet`]: a snippet's text and the places the cursor goes through.
//! - [`symbols`]: what a file defines, for the `gO` list.
//! - [`project_symbols`]: searching what a project defines, for the `gW` list.
//! - [`encoding`]: `positionEncoding` negotiation and column conversion.
//! - [`uri`]: `file://` URIs for local paths.
//!
//! `lsp_types` is re-exported so callers use the same version.

pub mod capabilities;
pub mod client;
mod client_capabilities;
pub mod complete;
pub mod completion;
pub mod connection;
pub mod diagnostics;
pub mod edits;
pub mod encoding;
mod fanout;
pub mod format;
pub mod hover;
pub mod inlay;
mod library_files;
pub mod lines;
pub mod mailbox;
pub mod manager;
mod manager_roots;
pub mod name_colors;
pub mod navigate;
mod places;
pub mod position;
pub mod progress;
pub mod project_symbols;
pub mod refactor;
pub mod resolve;
pub mod signature;
pub mod snippet;
pub mod symbols;
pub mod sync;
mod sync_docs;
mod sync_pending;
mod sync_status;
mod sync_types;
pub mod uri;
mod uses;
pub mod will_rename;

#[cfg(test)]
mod complete_tests;
#[cfg(test)]
mod fanout_tests;
#[cfg(test)]
mod frame_sharing_tests;
#[cfg(test)]
mod library_files_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod trust_tests;

pub use client::{ClientOptions, LspClient, ServerCommand, StartError};
pub use connection::{Connection, Incoming, RequestError};
pub use encoding::PositionEncoding;
pub use lsp_types;
pub use mailbox::IncomingReceiver;
pub use manager::{
    LspManager, ServerDefinition, ServerEvent, ServerEvents, ServerKey, WorkspaceTrust,
};
