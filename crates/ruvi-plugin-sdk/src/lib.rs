//! Lightweight SDK for external Ruvi plugins.
//!
//! Provides `Content-Length` JSON-RPC framing and a JSON-RPC [`host::Host`]
//! handle over standard blocking I/O by default (requiring only `serde` and
//! `serde_json`). Enable the optional `tokio` feature for async framing and an
//! async `tokio::host::Host`.

pub mod framing;
pub mod host;

#[cfg(feature = "tokio")]
pub mod tokio;
