//! The `[git_signs]` table of `config.toml`.

use ruvi_core::git_signs::{GitSignChars, GitSignStyle};
use serde::{Deserialize, Serialize};

/// Git signs (`[git_signs]` in `config.toml`), like gitsigns.nvim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GitSignsConfig {
    /// Mark the lines that differ from the Git index (`true`).
    pub enabled: bool,
    /// A character in the sign column (`true`).
    pub signs: bool,
    /// Color the numbers of changed lines (`true`).
    pub number: bool,
    /// Color the background of changed lines (`false`).
    pub line: bool,
    /// Color the background of their numbers and signs (`false`).
    pub backline: bool,
    /// Say who last changed the cursor's line, at its end (`false`).
    pub blame_line: bool,
    /// Mark the files that differ from Git in the file tree (`true`).
    pub file_tree: bool,
    /// The characters of the signs (`[git_signs.chars]`).
    pub chars: GitSignCharsConfig,
}

impl Default for GitSignsConfig {
    fn default() -> Self {
        let style = GitSignStyle::default();
        Self {
            enabled: true,
            signs: style.signs,
            number: style.number,
            line: style.line,
            backline: style.backline,
            blame_line: false,
            file_tree: true,
            chars: GitSignCharsConfig::default(),
        }
    }
}

/// The characters of the signs: one cell each, or empty for none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GitSignCharsConfig {
    /// A new line (`+`).
    pub add: String,
    /// A changed line (`~`).
    pub change: String,
    /// Lines deleted below (`_`).
    pub delete: String,
    /// Lines deleted above the first line (`‾`).
    pub topdelete: String,
    /// A changed line, with more lines deleted than added (`~`).
    pub changedelete: String,
    /// A line of an untracked file (`┆`).
    pub untracked: String,
}

impl Default for GitSignCharsConfig {
    fn default() -> Self {
        let chars = GitSignChars::default();
        let text = |c: Option<char>| c.map(String::from).unwrap_or_default();
        Self {
            add: text(chars.add),
            change: text(chars.change),
            delete: text(chars.delete),
            topdelete: text(chars.top_delete),
            changedelete: text(chars.change_delete),
            untracked: text(chars.untracked),
        }
    }
}

impl GitSignsConfig {
    /// How the editor draws a changed line.
    #[must_use]
    pub fn style(&self) -> GitSignStyle {
        let default = GitSignChars::default();
        let chars = &self.chars;
        GitSignStyle {
            signs: self.signs,
            number: self.number,
            line: self.line,
            backline: self.backline,
            chars: GitSignChars {
                add: GitSignChars::parse(&chars.add, default.add),
                change: GitSignChars::parse(&chars.change, default.change),
                delete: GitSignChars::parse(&chars.delete, default.delete),
                top_delete: GitSignChars::parse(&chars.topdelete, default.top_delete),
                change_delete: GitSignChars::parse(&chars.changedelete, default.change_delete),
                untracked: GitSignChars::parse(&chars.untracked, default.untracked),
            },
        }
    }
}
