//! Project root detection and `.editorconfig` resolution (`T2.5`).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::buffer::{Buffer, LineEnding};
use crate::editor::WindowOptions;
use crate::editorconfig::{Settings, is_root};
use crate::editorconfig_glob::Target;
pub use crate::path_util::shown_from_cwd;
use crate::path_util::{lexical_normalize, resolve_against_cwd};
use crate::sandbox::read_small;

const EDITORCONFIG_FILE: &str = ".editorconfig";
/// The most that the ones around a file may have together.
const MAX_EDITORCONFIG_BYTES: u64 = 256 * 1024;
/// The most characters of these files times those of the path: the most of the
/// files for a path of 256.
const MAX_EDITORCONFIG_WORK: usize = 64 * 1024 * 1024;
/// The most a `.git` file may have. It holds one path.
const MAX_GIT_FILE_BYTES: u64 = 8 * 1024;

/// Errors returned by project and `.editorconfig` resolution helpers.
#[derive(Debug, Error)]
pub enum ProjectError {
    /// Underlying I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    /// A section of an `.editorconfig` has a line that is nothing.
    #[error("editorconfig error: {}:{line}: invalid line", path.display())]
    EditorConfig {
        /// The `.editorconfig`.
        path: PathBuf,
        /// The number of the line, from 1.
        line: usize,
    },
}

/// Indentation character preference resolved from `.editorconfig`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndentStyle {
    /// Indent with spaces (`indent_style = space`).
    Spaces,
    /// Indent with hard tabs (`indent_style = tab`).
    Tabs,
}

/// Character encoding resolved from `.editorconfig`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorCharset {
    /// UTF-8 without BOM (`utf-8`).
    Utf8,
    /// UTF-8 with BOM (`utf-8-bom`).
    Utf8Bom,
    /// ISO-8859-1 (`latin1`).
    Latin1,
    /// UTF-16 Big Endian (`utf-16be`).
    Utf16Be,
    /// UTF-16 Little Endian (`utf-16le`).
    Utf16Le,
}

/// Normalized `.editorconfig` properties applicable to a single file path.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EditorConfigOptions {
    /// `indent_style` (`space` or `tab`).
    pub indent_style: Option<IndentStyle>,
    /// Resolved `indent_size` clamped to `1..=64`.
    pub indent_size: Option<u8>,
    /// Resolved `tab_width` clamped to `1..=64`.
    pub tab_width: Option<u8>,
    /// `end_of_line` (`lf` or `crlf`).
    pub end_of_line: Option<LineEnding>,
    /// `charset` (`utf-8`, `utf-8-bom`, `latin1`, `utf-16be`, `utf-16le`).
    pub charset: Option<EditorCharset>,
    /// `trim_trailing_whitespace`.
    pub trim_trailing_whitespace: Option<bool>,
    /// `insert_final_newline`.
    pub insert_final_newline: Option<bool>,
}

/// Detects the project root directory starting from `start`.
///
/// Walks ancestor directories in priority order:
/// 1. Nearest ancestor containing `.git` (directory or worktree gitfile).
/// 2. Nearest ancestor containing `Cargo.toml`.
/// 3. Nearest ancestor containing `.editorconfig`.
/// 4. Fallback to the resolved starting directory itself (or `"."`).
#[must_use]
pub fn detect_project_root(start: &Path) -> PathBuf {
    let base = resolve_start_dir(start);

    if let Some(root) = find_nearest_ancestor(&base, |dir| {
        let dot_git = dir.join(".git");
        dot_git.is_dir() || dot_git.is_file()
    }) {
        return root;
    }

    if let Some(root) = find_nearest_ancestor(&base, |dir| dir.join("Cargo.toml").is_file()) {
        return root;
    }

    if let Some(root) = find_nearest_ancestor(&base, |dir| dir.join(EDITORCONFIG_FILE).is_file()) {
        return root;
    }

    base
}

/// Whether `dir` is the home directory `home` or holds it (`/home`, `/`).
///
/// Such a directory is never one project: it holds the user's keys, dotfiles
/// and every other project.
#[must_use]
pub fn holds_home(dir: &Path, home: &Path) -> bool {
    let real = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    real(home).starts_with(real(dir))
}

/// The git repository `dir` belongs to: its nearest folder with a `.git` of
/// any kind (a directory, or the file of a worktree or submodule).
#[must_use]
pub fn repository_root(dir: &Path) -> Option<PathBuf> {
    find_nearest_ancestor(dir, |dir| dir.join(".git").symlink_metadata().is_ok())
}

fn resolve_start_dir(start: &Path) -> PathBuf {
    let candidate = if start.is_dir() {
        start.to_path_buf()
    } else {
        match start.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
            _ => std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
        }
    };

    lexical_normalize(&resolve_against_cwd(&candidate))
}

fn find_nearest_ancestor<F>(start_dir: &Path, predicate: F) -> Option<PathBuf>
where
    F: Fn(&Path) -> bool,
{
    start_dir
        .ancestors()
        .find(|dir| predicate(dir))
        .map(Path::to_path_buf)
}

/// Resolves the actual Git metadata directory for `root`.
///
/// Supports both standard `.git/` directories and `.git` worktree/submodule
/// files containing `gitdir: <path>`, resolving relative targets against `root`.
#[must_use]
pub fn find_git_dir(root: &Path) -> Option<PathBuf> {
    let dot_git = root.join(".git");
    if dot_git.is_dir() {
        return Some(dot_git);
    }
    if !dot_git.is_file() {
        return None;
    }

    let content = read_small(&dot_git, MAX_GIT_FILE_BYTES).ok()?;
    let content = std::str::from_utf8(&content).ok()?;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(target) = trimmed.strip_prefix("gitdir:") {
            let target = target.trim();
            if target.is_empty() {
                return None;
            }
            let target_path = Path::new(target);
            let resolved = if target_path.is_relative() {
                root.join(target_path)
            } else {
                target_path.to_path_buf()
            };
            return Some(lexical_normalize(&resolved));
        }
        break;
    }
    None
}

/// The `.editorconfig` files around `file`, a full path, each with its path
/// and the file's from its folder, the nearest first. One that can't be read or
/// isn't one counts as none. When they are too long together, the nearest
/// count.
fn editorconfigs_around(file: &Path) -> Vec<(Target, PathBuf, String)> {
    let mut found = Vec::new();
    let mut bytes = MAX_EDITORCONFIG_BYTES;
    let mut work = MAX_EDITORCONFIG_WORK;
    for dir in file.ancestors().skip(1) {
        let path = dir.join(EDITORCONFIG_FILE);
        let text = match read_small(&path, bytes) {
            Ok(text) => text,
            Err(err) if err.kind() == io::ErrorKind::FileTooLarge => break,
            Err(_) => continue,
        };
        bytes = bytes.saturating_sub(text.len() as u64);
        let Ok(text) = String::from_utf8(text) else {
            continue;
        };
        let Some(root) = is_root(&text) else {
            continue;
        };
        let target = Target::new(file.strip_prefix(dir).unwrap_or(file));
        let Some(left) = work.checked_sub(text.len().saturating_mul(target.len())) else {
            break;
        };
        work = left;
        found.push((target, path, text));
        if root {
            break;
        }
    }
    found
}

/// Resolves `.editorconfig` properties applicable to `file_path`.
pub fn resolve_editorconfig(file_path: &Path) -> Result<EditorConfigOptions, ProjectError> {
    let abs_path = if file_path.is_relative() {
        lexical_normalize(&std::env::current_dir()?.join(file_path))
    } else {
        lexical_normalize(file_path)
    };

    let found = editorconfigs_around(&abs_path);
    let mut settings = Settings::default();
    // The nearest one counts last.
    for (target, path, text) in found.iter().rev() {
        settings
            .add(text, target)
            .map_err(|line| ProjectError::EditorConfig {
                path: path.clone(),
                line,
            })?;
    }
    Ok(options(&settings))
}

/// What `settings` mean. A value that Ruvi doesn't know, such as `unset`,
/// counts as none.
fn options(settings: &Settings) -> EditorConfigOptions {
    let lower = |value: Option<&str>| value.map(str::to_lowercase);
    let width = |value: &str| value.parse().ok().and_then(clamp_width);
    let flag = |value: Option<&str>| lower(value).and_then(|v| v.parse().ok());

    let indent_style = match lower(settings.indent_style).as_deref() {
        Some("space") => Some(IndentStyle::Spaces),
        Some("tab") => Some(IndentStyle::Tabs),
        _ => None,
    };
    let explicit_tab_width = lower(settings.tab_width).as_deref().and_then(width);
    let (indent_size, tab_width) = match lower(settings.indent_size).as_deref() {
        Some("tab") => (explicit_tab_width, explicit_tab_width),
        // A size of 0 is a size, of no width.
        Some(size) if size.parse::<usize>().is_ok() => {
            let size = width(size);
            (size, explicit_tab_width.or(size))
        }
        _ => (explicit_tab_width, explicit_tab_width),
    };
    let end_of_line = match lower(settings.end_of_line).as_deref() {
        Some("lf") => Some(LineEnding::Lf),
        Some("crlf") => Some(LineEnding::CrLf),
        _ => None,
    };
    let charset = match lower(settings.charset).as_deref() {
        Some("utf-8") => Some(EditorCharset::Utf8),
        Some("utf-8-bom") => Some(EditorCharset::Utf8Bom),
        Some("latin1") => Some(EditorCharset::Latin1),
        Some("utf-16be") => Some(EditorCharset::Utf16Be),
        Some("utf-16le") => Some(EditorCharset::Utf16Le),
        _ => None,
    };

    EditorConfigOptions {
        indent_style,
        indent_size,
        tab_width,
        end_of_line,
        charset,
        trim_trailing_whitespace: flag(settings.trim_trailing_whitespace),
        insert_final_newline: flag(settings.insert_final_newline),
    }
}

/// Applies resolved [`EditorConfigOptions`] to `win_opts` and `buf`.
///
/// Updates buffer-local formatting options (`expandtab`, `shiftwidth`, `tab_width`,
/// `trim_trailing_whitespace`, `insert_final_newline`), clamps width settings to `1..=64`,
/// updates `win_opts.tabstop`, and applies `end_of_line` / `charset` (`Utf8` / `Utf8Bom`)
/// safely when `buf` is clean (`!buf.is_dirty()`).
pub fn apply_editorconfig(
    ec: &EditorConfigOptions,
    win_opts: &mut WindowOptions,
    buf: &mut Buffer,
) {
    if let Some(tw) = ec.tab_width {
        let clamped = tw.clamp(1, 64);
        win_opts.tabstop = clamped;
        buf.options_mut().tab_width = Some(clamped);
    }

    if let Some(style) = ec.indent_style {
        buf.options_mut().expandtab = style == IndentStyle::Spaces;
    }

    if let Some(sz) = ec.indent_size {
        buf.options_mut().shiftwidth = sz.clamp(1, 64);
    } else if let Some(tw) = ec.tab_width {
        buf.options_mut().shiftwidth = tw.clamp(1, 64);
    } else if ec.indent_style == Some(IndentStyle::Tabs) {
        buf.options_mut().shiftwidth = win_opts.tabstop.clamp(1, 64);
    }

    if let Some(trim) = ec.trim_trailing_whitespace {
        buf.options_mut().trim_trailing_whitespace = trim;
    }

    if let Some(final_nl) = ec.insert_final_newline {
        buf.options_mut().insert_final_newline = final_nl;
    }

    if !buf.is_dirty() {
        if let Some(eol) = ec.end_of_line {
            buf.set_line_ending(eol);
        }
        if let Some(cs) = ec.charset {
            match cs {
                EditorCharset::Utf8Bom => buf.set_has_bom(true),
                EditorCharset::Utf8 => buf.set_has_bom(false),
                EditorCharset::Latin1 | EditorCharset::Utf16Be | EditorCharset::Utf16Le => {}
            }
        }
    }
}

fn clamp_width(raw: usize) -> Option<u8> {
    if raw == 0 {
        None
    } else {
        u8::try_from(raw.min(64)).ok()
    }
}
