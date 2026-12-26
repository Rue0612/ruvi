//! The `[git_signs]` table of `config.toml`.

use serde::{Deserialize, Serialize};

/// Git signs in the sign column (`[git_signs]` in `config.toml`), like
/// gitsigns.nvim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GitSignsConfig {
    /// Mark the lines that differ from the Git index (`true`).
    pub enabled: bool,
}

impl Default for GitSignsConfig {
    fn default() -> Self {
        Self { enabled: true }
    }
}
