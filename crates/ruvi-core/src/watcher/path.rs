//! Path normalization shared by the watcher and the editor.

use std::path::{Path, PathBuf};

#[cfg(windows)]
use crate::path_util::strip_windows_verbatim;
use crate::path_util::{lexical_normalize, resolve_against_cwd};

/// Normalizes a filesystem path for consistent matching between `EditorState` and `notify`.
///
/// Resolves relative paths against `std::env::current_dir()`, canonicalizes the longest
/// existing ancestor, appends lexically normalized tail components (`.`, `..`), and on
/// Windows strips `\\?\` verbatim prefixes.
#[must_use]
pub fn normalize_watch_path(path: &Path) -> PathBuf {
    let abs = resolve_against_cwd(path);

    let lexical = lexical_normalize(&abs);

    let mut canonical_base: Option<PathBuf> = None;
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let mut cur = lexical.as_path();

    loop {
        if let Ok(canon) = std::fs::canonicalize(cur) {
            canonical_base = Some(canon);
            break;
        }
        match cur.file_name() {
            Some(name) => {
                tail.push(name.to_os_string());
                match cur.parent() {
                    Some(parent) => cur = parent,
                    None => break,
                }
            }
            None => break,
        }
    }

    let resolved = match canonical_base {
        Some(mut base) => {
            for comp in tail.into_iter().rev() {
                base.push(comp);
            }
            base
        }
        None => lexical,
    };

    #[cfg(windows)]
    let resolved = strip_windows_verbatim(&resolved);

    resolved
}
