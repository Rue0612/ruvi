#![forbid(unsafe_code)]
//! External protocol codecs and integrations for Ruvi.
//!
//! Provides the foundation for future LSP, DAP, Unix socket RPC, MCP, and
//! external tool discovery modules built atop [`ruvi_core`].

/// Returns the crate version string for `ruvi-protocols`.
#[must_use]
pub const fn protocols_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
