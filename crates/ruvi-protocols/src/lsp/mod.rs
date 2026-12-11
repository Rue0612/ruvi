//! Built-in LSP client (T4.1).
//!
//! - [`connection`]: JSON-RPC request routing, `$/cancelRequest` on drop.
//! - [`client`]: spawning a server, `initialize`, typed requests,
//!   document versions with stale-result dropping, shutdown.
//! - [`manager`]: which servers run for a file, workspace roots, the
//!   Workspace Trust gate, routine server requests.
//! - [`encoding`]: `positionEncoding` negotiation and column conversion.
//! - [`uri`]: `file://` URIs for local paths.
//!
//! `lsp_types` is re-exported so callers use the same version.

pub mod client;
pub mod connection;
pub mod encoding;
pub mod manager;
pub mod uri;

#[cfg(test)]
mod tests;

pub use client::{ClientOptions, LspClient, ServerCommand, StartError};
pub use connection::{Connection, Incoming, RequestError};
pub use encoding::PositionEncoding;
pub use lsp_types;
pub use manager::{AttachOutcome, LspManager, ServerDefinition, ServerKey, WorkspaceTrust};
