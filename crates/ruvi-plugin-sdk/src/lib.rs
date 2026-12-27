//! Lightweight SDK for external Ruvi plugins.
//!
//! Provides Plugin API v1 wire types ([`protocol`]), `Content-Length` JSON-RPC
//! framing ([`framing`]), pure-`std` newline-delimited JSON-RPC framing and
//! envelope helpers ([`jsonrpc`]), a pure-`std` MCP JSON-RPC dispatcher
//! ([`mcp`]), and a JSON-RPC [`host::Host`] handle over standard blocking I/O
//! by default (requiring only `serde` and `serde_json`). Enable the optional
//! `tokio` feature for async framing and an async `tokio::host::Host`.

pub mod framing;
pub mod host;
pub mod jsonrpc;
pub mod mcp;
pub mod protocol;

#[cfg(feature = "tokio")]
pub mod tokio;
