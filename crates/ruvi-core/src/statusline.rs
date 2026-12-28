//! Statusline settings and the data that the renderer shows in each window's statusline.
//!
//! The host fills [`StatuslineSettings`] (style, icons, git branch) on the
//! [`crate::editor::EditorState`], and every render snapshot carries a copy.

use std::path::{Path, PathBuf};

use crate::sandbox::read_small;

/// How the per-window statusline is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum StatuslineStyle {
    /// Mode badge, file name and `row:col` on one bar.
    #[default]
    Classic,
    /// Modern layout, like Neovim's `mini.statusline`: mode | git, diff, diagnostics, LSP | file
    /// name | fill | file info | search count and `LINE:COL`, colored per mode.
    Modern,
}

/// Statusline settings set by the host and copied into each render snapshot.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatuslineSettings {
    /// Layout style.
    pub style: StatuslineStyle,
    /// Use Nerd Font icons (`have_nerd_font`); text labels otherwise.
    pub icons: bool,
    /// Current branch (or short commit when detached) of the project repository.
    pub git_head: Option<String>,
    /// Work tree root of that repository: only files inside it show the branch.
    pub git_root: Option<PathBuf>,
    /// Working directory, used to show file names relative to it.
    pub cwd: Option<PathBuf>,
    /// How many things wait for the user in the plugins' chats; the active
    /// window's statusline shows it.
    pub pending: usize,
}

/// Reads the branch name from `git_dir/HEAD`, or the first 7 hex digits of the
/// commit when `HEAD` is detached.
#[must_use]
pub fn read_git_head(git_dir: &Path) -> Option<String> {
    /// Longer than the longest name of a branch.
    const MAX_BYTES: u64 = 8 * 1024;
    let head = read_small(&git_dir.join("HEAD"), MAX_BYTES).ok()?;
    let head = std::str::from_utf8(&head).ok()?.trim();
    if let Some(reference) = head.strip_prefix("ref:") {
        let reference = reference.trim();
        let name = reference.strip_prefix("refs/heads/").unwrap_or(reference);
        return (!name.is_empty()).then(|| name.to_owned());
    }
    (head.len() >= 7 && head.chars().all(|c| c.is_ascii_hexdigit())).then(|| head[..7].to_owned())
}

/// Guesses a file type name from a path's file name or extension, like
/// Neovim's filetype detection for common files.
#[must_use]
pub fn guess_filetype(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    let by_name = match name.as_str() {
        "makefile" | "gnumakefile" => Some("make"),
        "dockerfile" => Some("dockerfile"),
        "justfile" => Some("just"),
        "cargo.lock" => Some("toml"),
        ".gitignore" => Some("gitignore"),
        ".gitattributes" => Some("gitattributes"),
        ".editorconfig" => Some("editorconfig"),
        _ => None,
    };
    if let Some(ft) = by_name {
        return Some(ft.to_owned());
    }
    let ext = name
        .rsplit_once('.')
        .and_then(|(stem, ext)| (!stem.is_empty()).then_some(ext))?;
    let ft = match ext {
        "rs" => "rust",
        "md" | "markdown" => "markdown",
        "py" | "pyi" => "python",
        "js" | "mjs" | "cjs" => "javascript",
        "jsx" => "javascriptreact",
        "ts" | "mts" | "cts" => "typescript",
        "tsx" => "typescriptreact",
        "sh" | "bash" => "sh",
        "yml" | "yaml" => "yaml",
        "txt" => "text",
        "h" => "c",
        "cc" | "cxx" | "hpp" | "hh" => "cpp",
        "htm" => "html",
        other => other,
    };
    Some(ft.to_owned())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn git_head_reads_branch_and_detached_commit() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("HEAD"), "ref: refs/heads/feature/x\n").unwrap();
        assert_eq!(read_git_head(dir.path()).as_deref(), Some("feature/x"));
        fs::write(
            dir.path().join("HEAD"),
            "0123456789abcdef0123456789abcdef01234567\n",
        )
        .unwrap();
        assert_eq!(read_git_head(dir.path()).as_deref(), Some("0123456"));
        fs::write(dir.path().join("HEAD"), "garbage\n").unwrap();
        assert_eq!(read_git_head(dir.path()), None);
        assert_eq!(read_git_head(&dir.path().join("missing")), None);
    }

    #[test]
    fn filetype_guess_uses_name_then_extension() {
        let ft = |p: &str| guess_filetype(Path::new(p));
        assert_eq!(ft("src/main.rs").as_deref(), Some("rust"));
        assert_eq!(ft("README.md").as_deref(), Some("markdown"));
        assert_eq!(ft("Makefile").as_deref(), Some("make"));
        assert_eq!(ft("notes.txt").as_deref(), Some("text"));
        assert_eq!(ft("data.csv").as_deref(), Some("csv"));
        assert_eq!(ft(".bashrc"), None);
        assert_eq!(ft("LICENSE"), None);
    }
}
