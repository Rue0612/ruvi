//! `[indent_guides]`: the guides on indent levels and the current scope.

use serde::{Deserialize, Serialize};

/// Indent guides (`[indent_guides]` in `config.toml`), like indent-blankline.nvim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct IndentGuidesConfig {
    /// Draw `▎` guides on indent levels (`true`).
    pub enabled: bool,
    /// Highlight the tree-sitter scope around the cursor (`true`).
    pub scope: bool,
}

impl Default for IndentGuidesConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            scope: true,
        }
    }
}
