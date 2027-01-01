//! Theme discovery (`XdgPaths::themes_dir()` + built-in themes) and
//! comment-preserving persistence of `theme = "<name>"` in `config.toml`.

use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use toml_edit::{DocumentMut, value};

use super::{BUILTIN_THEMES, validate_theme_name};
use crate::config::version::CURRENT_CONFIG_VERSION;

/// Most directory entries inspected when listing custom theme files.
const MAX_THEME_ENTRIES: usize = 512;

/// One available theme returned by [`discover_themes`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeEntry {
    /// Theme identifier passed to `:colorscheme` or `theme = "<name>"`.
    pub name: String,
    /// `true` when backed by a `<name>.toml` file in `themes_dir`.
    pub custom: bool,
    /// Short human-readable description shown in completion and the theme picker.
    pub description: &'static str,
}

/// Lists the four built-in themes and all `*.toml` stems in `themes_dir`.
///
/// Built-in themes appear first in canonical order. User files whose stem
/// matches a built-in theme name override that entry in place instead of
/// producing a duplicate; remaining custom themes follow in alphabetical order.
#[must_use]
pub fn discover_themes(themes_dir: Option<&Path>) -> Vec<ThemeEntry> {
    let mut entries: Vec<ThemeEntry> = BUILTIN_THEMES
        .iter()
        .map(|&(name, description)| ThemeEntry {
            name: name.to_owned(),
            custom: false,
            description,
        })
        .collect();

    let Some(dir) = themes_dir else {
        return entries;
    };
    let Ok(read_dir) = fs::read_dir(dir) else {
        return entries;
    };

    let mut custom_stems = Vec::new();
    for entry in read_dir.flatten().take(MAX_THEME_ENTRIES) {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("toml") {
            continue;
        }
        let is_file = entry.file_type().is_ok_and(|t| t.is_file())
            || (entry.file_type().is_ok_and(|t| t.is_symlink()) && path.is_file());
        if !is_file {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if validate_theme_name(stem).is_err() {
            continue;
        }
        custom_stems.push(stem.to_owned());
    }
    custom_stems.sort_by(|a, b| (a.to_ascii_lowercase(), a).cmp(&(b.to_ascii_lowercase(), b)));
    custom_stems.dedup();

    for stem in custom_stems {
        if let Some(existing) = entries.iter_mut().find(|e| e.name == stem) {
            existing.custom = true;
            existing.description = "Custom (overrides built-in)";
        } else {
            entries.push(ThemeEntry {
                name: stem,
                custom: true,
                description: "Custom theme",
            });
        }
    }
    entries
}

/// Persists `theme = "<theme_name>"` in `config_path` while preserving existing
/// comments, formatting, and keys.
///
/// Creates `config_path` (and parent directories) only when the file does not
/// exist yet, including `config_version` so subsequent loads do not trigger a
/// legacy config migration.
pub fn save_theme_to_config(config_path: &Path, theme_name: &str) -> Result<(), String> {
    if !config_path.exists() {
        let mut doc = DocumentMut::new();
        doc["config_version"] = value(i64::from(CURRENT_CONFIG_VERSION));
        doc["theme"] = value(theme_name);
        let text = doc.to_string();
        return ruvi_core::persistence::write_private_atomic(config_path, text.as_bytes())
            .map_err(|err| one_line_error(&err.to_string()));
    }

    let raw = fs::read_to_string(config_path).map_err(|err| one_line_error(&err.to_string()))?;
    let mut doc = raw
        .parse::<DocumentMut>()
        .map_err(|err| one_line_error(&err.to_string()))?;
    doc["theme"] = value(theme_name);
    let updated = doc.to_string();
    replace_existing(config_path, &updated).map_err(|err| one_line_error(&err.to_string()))
}

/// Atomically replaces an existing file at `path`, preserving symlinks and permissions.
fn replace_existing(path: &Path, text: &str) -> io::Result<()> {
    static WRITES: AtomicU32 = AtomicU32::new(0);
    let real = path.canonicalize()?;
    let write = WRITES.fetch_add(1, Ordering::Relaxed);
    let mut name = real.as_os_str().to_owned();
    name.push(format!(".{}-{write}.new", std::process::id()));
    let tmp = PathBuf::from(name);
    let replaced = File::create_new(&tmp)
        .and_then(|mut file| {
            file.set_permissions(fs::metadata(&real)?.permissions())?;
            file.write_all(text.as_bytes())?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&tmp, &real));
    if replaced.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    replaced
}

fn one_line_error(raw: &str) -> String {
    raw.lines().next().unwrap_or("unknown error").to_owned()
}

#[cfg(test)]
#[path = "theme_list_tests.rs"]
mod tests;
