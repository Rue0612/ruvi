//! `[lsp.progress]`: the window that shows what language servers are busy with.

use serde::{Deserialize, Serialize};

/// Language server progress window (`[lsp_progress]` in `config.toml`),
/// like fidget.nvim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LspProgressConfig {
    /// Show what language servers are busy with in the bottom-right corner (`true`).
    pub enabled: bool,
    /// How long finished work stays in the window, in milliseconds (`3000`).
    pub linger_ms: u64,
}

impl Default for LspProgressConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            linger_ms: 3000,
        }
    }
}
