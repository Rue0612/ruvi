//! The `[completion]` and `[cmdline_completion]` tables of `config.toml`.

use serde::{Deserialize, Serialize};

/// Rows of the completion menu shown at once.
const DEFAULT_COMPLETION_ROWS: usize = 10;

/// Characters of a word typed before the completion menu opens by itself.
const DEFAULT_COMPLETION_MIN_CHARS: usize = 1;

/// Completion menu in Insert mode (`[completion]` in `config.toml`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CompletionConfig {
    /// Ask the language servers for completions while typing (`true`).
    pub enabled: bool,
    /// Rows of the menu shown at once (`10`).
    pub max_items: usize,
    /// Characters of a word typed before the menu opens by itself (`1`);
    /// `<C-space>` and `.` open it at any time.
    pub min_chars: usize,
    /// List the folder of a file path that is being typed (`true`).
    pub paths: bool,
    /// Show the signature of a call while its arguments are typed (`true`).
    pub signature: bool,
}

impl Default for CompletionConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_items: DEFAULT_COMPLETION_ROWS,
            min_chars: DEFAULT_COMPLETION_MIN_CHARS,
            paths: true,
            signature: true,
        }
    }
}

/// Ex command-line completion popup (`[cmdline_completion]` in `config.toml`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CmdlineCompletionConfig {
    /// Show the live completion popup on the `:` line (`true`).
    pub enabled: bool,
    /// Most candidates listed (`200`).
    pub max_items: usize,
    /// Rows of the popup shown at once (`10`).
    pub visible_rows: usize,
    /// Characters typed on the line before the popup opens (`0`).
    pub min_chars: usize,
}

impl Default for CmdlineCompletionConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_items: 200,
            visible_rows: 10,
            min_chars: 0,
        }
    }
}
