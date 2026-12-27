//! Lightweight SDK for external Ruvi plugins.
//!
//! Provides Plugin API v1 wire types ([`protocol`]), `Content-Length` JSON-RPC
//! framing ([`framing`]), and a JSON-RPC [`host::Host`] handle over standard
//! blocking I/O by default (requiring only `serde` and `serde_json`). Enable
//! the optional `tokio` feature for async framing and an async
//! `tokio::host::Host`, or the optional `unix-socket` feature on Unix targets
//! for hardened local Unix socket helpers (`unix_socket`).

pub mod framing;
pub mod host;
pub mod protocol;

#[cfg(feature = "tokio")]
pub mod tokio;

#[cfg(all(unix, feature = "unix-socket"))]
pub mod unix_socket;
