//! Path normalization shared by the watcher and the editor.

use std::path::{Component, Path, PathBuf};

/// Normalizes a filesystem path for consistent matching between `EditorState` and `notify`.
///
/// Resolves relative paths against `std::env::current_dir()`, canonicalizes the longest
/// existing ancestor, appends lexically normalized tail components (`.`, `..`), and on
/// Windows strips `\\?\` verbatim prefixes.
#[must_use]
pub fn normalize_watch_path(path: &Path) -> PathBuf {
    let abs = if path.is_relative() {
        match std::env::current_dir() {
            Ok(cwd) => cwd.join(path),
            Err(_) => path.to_path_buf(),
        }
    } else {
        path.to_path_buf()
    };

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

fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => out.push(p.as_os_str()),
            Component::RootDir => out.push(Component::RootDir.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !matches!(
                    out.components().next_back(),
                    Some(Component::RootDir | Component::Prefix(_)) | None
                ) {
                    out.pop();
                }
            }
            Component::Normal(part) => out.push(part),
        }
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}

#[cfg(windows)]
fn strip_windows_verbatim(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{unc}"))
    } else if let Some(stripped) = raw.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        path.to_path_buf()
    }
}
