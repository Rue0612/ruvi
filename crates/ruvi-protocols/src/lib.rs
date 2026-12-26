#![forbid(unsafe_code)]
//! External protocol codecs and integrations for Ruvi.
//!
//! Provides the foundation for LSP, DAP, Unix socket RPC, MCP, and external
//! tool discovery modules built atop [`ruvi_core`]. Everything here runs at
//! the I/O edge on `tokio`; the editing core stays synchronous.
//!
//! - [`codec`]: the shared `Content-Length` byte framing used by LSP stdio,
//!   DAP over TCP and the JSON-RPC control socket.
//! - [`jsonrpc`]: JSON-RPC 2.0 message types carried inside those frames.
//! - [`lsp`]: the built-in language server client.
//! - [`plugin`]: the external plugin protocol (`:help plugin-api`).

pub mod codec;
pub mod jsonrpc;
pub mod lsp;
pub mod plugin;
pub mod plugin_host;
#[cfg(unix)]
pub mod site_filter;

/// Returns the crate version string for `ruvi-protocols`.
#[must_use]
pub const fn protocols_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
