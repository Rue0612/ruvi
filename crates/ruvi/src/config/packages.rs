//! What Ruvi keeps installed (`[treesitter]` and `[servers]`) and how the
//! `:packages` screen opens (`[packages]`).

use serde::{Deserialize, Serialize};

/// Tree-sitter grammar package settings (`[treesitter]` in `config.toml`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TreesitterConfig {
    /// Grammars installed automatically when missing (`["rust"]`).
    pub ensure_installed: Vec<String>,
    /// Grammars to keep turned off, and not to report as missing (`[]`).
    pub disabled: Vec<String>,
}

impl Default for TreesitterConfig {
    fn default() -> Self {
        Self {
            ensure_installed: vec!["rust".to_owned()],
            disabled: Vec::new(),
        }
    }
}

/// Language servers Ruvi keeps installed (`[servers]` in `config.toml`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ServersConfig {
    /// Servers installed automatically when missing and not found in `$PATH` (`["rust_analyzer", "taplo"]`).
    pub ensure_installed: Vec<String>,
}

impl Default for ServersConfig {
    fn default() -> Self {
        Self {
            ensure_installed: vec!["rust_analyzer".to_owned(), "taplo".to_owned()],
        }
    }
}

/// The `:packages` screen (`[packages]` in `config.toml`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PackagesConfig {
    /// The screen opens with the details of the selected row (`true`).
    pub details: bool,
}

impl Default for PackagesConfig {
    fn default() -> Self {
        Self { details: true }
    }
}
