//! Project root detection and `.editorconfig` resolution (`T2.5`).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use ec4rs::PropertiesSource as _;
use ec4rs::property as ec_prop;
use thiserror::Error;

use crate::buffer::{Buffer, LineEnding};
use crate::editor::WindowOptions;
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
const BOM: char = '\u{feff}';
/// The most a `.git` file may have. It holds one path.
const MAX_GIT_FILE_BYTES: u64 = 8 * 1024;

/// Errors returned by project and `.editorconfig` resolution helpers.
#[derive(Debug, Error)]
pub enum ProjectError {
    /// Underlying I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    /// `.editorconfig` parsing or traversal error.
    #[error("editorconfig error: {0}")]
    EditorConfig(#[from] ec4rs::Error),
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

/// The pattern of a section when `line` starts one, as `ec4rs` reads it.
fn section_pattern(line: &str) -> Option<&str> {
    const COMMENT: [char; 2] = [';', '#'];
    let line = line.trim_start();
    let end = line.rfind(']')?;
    let line = match line.rfind(COMMENT) {
        Some(comment) if comment > end => &line[..comment],
        _ => line,
    };
    let pattern = line.trim_end().strip_prefix('[')?.strip_suffix(']')?;
    (!pattern.is_empty()).then_some(pattern)
}

/// Adds what the `.editorconfig` with `text` says about `target`. `ec4rs`
/// reads the settings, but not the patterns: some keep it busy for ever.
fn apply_sections(
    text: &str,
    target: &Target,
    props: &mut ec4rs::Properties,
) -> Result<(), (usize, ec4rs::ParseError)> {
    let mut applies = Vec::new();
    // `ec4rs` takes a second BOM away, but only in the first line.
    let mut settings = String::from("\n");
    let text = text.strip_prefix(BOM).unwrap_or(text);
    for line in text.split_inclusive('\n') {
        if let Some(pattern) = section_pattern(line) {
            applies.push(target.matches(pattern));
            settings.push_str("[*]\n");
        } else {
            settings.push_str(line);
        }
    }
    let mut parser = ec4rs::ConfigParser::new(settings.as_bytes()).map_err(|err| (0, err))?;
    for applies in applies {
        let section = parser.read_section();
        let section = section.map_err(|err| (parser.line_no() - 1, err))?;
        if applies {
            // It can't fail.
            let _ = section.apply_to(&mut *props, "any");
        }
    }
    Ok(())
}

/// What the `.editorconfig` files around `file`, a full path, say about it.
/// One that can't be read or isn't one counts as none. When they are too long
/// together, the nearest count.
fn editorconfig_properties(file: &Path) -> Result<ec4rs::Properties, ec4rs::Error> {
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
        let Ok(parser) = ec4rs::ConfigParser::new(io::Cursor::new(&text)) else {
            continue;
        };
        let is_root = parser.is_root;
        let target = Target::new(file.strip_prefix(dir).unwrap_or(file));
        let Some(left) = work.checked_sub(text.len().saturating_mul(target.len())) else {
            break;
        };
        work = left;
        found.push((target, path, text));
        if is_root {
            break;
        }
    }
    let mut props = ec4rs::Properties::new();
    // The nearest one counts last.
    for (target, path, text) in found.into_iter().rev() {
        apply_sections(&text, &target, &mut props)
            .map_err(|(line, err)| ec4rs::Error::InFile(path, line, err))?;
    }
    Ok(props)
}

/// Resolves `.editorconfig` properties applicable to `file_path` via `ec4rs`.
pub fn resolve_editorconfig(file_path: &Path) -> Result<EditorConfigOptions, ProjectError> {
    let abs_path = if file_path.is_relative() {
        lexical_normalize(&std::env::current_dir()?.join(file_path))
    } else {
        lexical_normalize(file_path)
    };

    let props = editorconfig_properties(&abs_path)?;

    let indent_style = props
        .get_raw::<ec_prop::IndentStyle>()
        .filter_unset()
        .parse::<ec_prop::IndentStyle>()
        .ok()
        .map(|style| match style {
            ec_prop::IndentStyle::Spaces => IndentStyle::Spaces,
            ec_prop::IndentStyle::Tabs => IndentStyle::Tabs,
        });

    let explicit_tab_width = props
        .get_raw::<ec_prop::TabWidth>()
        .filter_unset()
        .parse::<ec_prop::TabWidth>()
        .ok()
        .and_then(|tw| match tw {
            ec_prop::TabWidth::Value(n) => clamp_width(n),
        });

    let parsed_indent_size = props
        .get_raw::<ec_prop::IndentSize>()
        .filter_unset()
        .parse::<ec_prop::IndentSize>()
        .ok();

    let (indent_size, tab_width) = match parsed_indent_size {
        Some(ec_prop::IndentSize::Value(n)) => {
            let sz = clamp_width(n);
            (sz, explicit_tab_width.or(sz))
        }
        Some(ec_prop::IndentSize::UseTabWidth) => (explicit_tab_width, explicit_tab_width),
        None => (explicit_tab_width, explicit_tab_width),
    };

    let end_of_line = props
        .get_raw::<ec_prop::EndOfLine>()
        .filter_unset()
        .parse::<ec_prop::EndOfLine>()
        .ok()
        .and_then(|eol| match eol {
            ec_prop::EndOfLine::Lf => Some(LineEnding::Lf),
            ec_prop::EndOfLine::CrLf => Some(LineEnding::CrLf),
            ec_prop::EndOfLine::Cr => None,
        });

    let charset = props
        .get_raw::<ec_prop::Charset>()
        .filter_unset()
        .parse::<ec_prop::Charset>()
        .ok()
        .map(|cs| match cs {
            ec_prop::Charset::Utf8 => EditorCharset::Utf8,
            ec_prop::Charset::Utf8Bom => EditorCharset::Utf8Bom,
            ec_prop::Charset::Latin1 => EditorCharset::Latin1,
            ec_prop::Charset::Utf16Be => EditorCharset::Utf16Be,
            ec_prop::Charset::Utf16Le => EditorCharset::Utf16Le,
        });

    let trim_trailing_whitespace = props
        .get_raw::<ec_prop::TrimTrailingWs>()
        .filter_unset()
        .parse::<ec_prop::TrimTrailingWs>()
        .ok()
        .map(|ec_prop::TrimTrailingWs::Value(v)| v);

    let insert_final_newline = props
        .get_raw::<ec_prop::FinalNewline>()
        .filter_unset()
        .parse::<ec_prop::FinalNewline>()
        .ok()
        .map(|ec_prop::FinalNewline::Value(v)| v);

    Ok(EditorConfigOptions {
        indent_style,
        indent_size,
        tab_width,
        end_of_line,
        charset,
        trim_trailing_whitespace,
        insert_final_newline,
    })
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
