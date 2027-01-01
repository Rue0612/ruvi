//! Shared path normalization helpers for `ruvi-core` and downstream crates.

use std::borrow::Cow;
use std::path::{Component, Path, PathBuf};

/// Lexically normalizes `path` by removing `.` segments and clamping `..` at
/// root, prefix, or empty boundaries. Returns `"."` when the normalized path
/// would otherwise be empty.
#[must_use]
pub fn lexical_normalize(path: &Path) -> PathBuf {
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

/// Resolves relative paths against [`std::env::current_dir`], falling back to
/// `path.to_path_buf()` if reading the current directory fails.
pub(crate) fn resolve_against_cwd(path: &Path) -> PathBuf {
    if path.is_relative() {
        match std::env::current_dir() {
            Ok(cwd) => cwd.join(path),
            Err(_) => path.to_path_buf(),
        }
    } else {
        path.to_path_buf()
    }
}

/// Where `path` is after a rename of `old` to `new`; `None` when it is neither
/// `old` nor inside it.
#[must_use]
pub fn moved_path(path: &Path, old: &Path, new: &Path) -> Option<PathBuf> {
    let inside = path.strip_prefix(old).ok()?;
    // Joining nothing would end the path in a `/`.
    Some(if inside.as_os_str().is_empty() {
        new.to_path_buf()
    } else {
        new.join(inside)
    })
}

/// `path` as the user is told of it: short when it is under the working
/// directory.
#[must_use]
pub fn shown_from_cwd(path: &Path) -> &Path {
    std::env::current_dir()
        .ok()
        .and_then(|cwd| path.strip_prefix(cwd).ok())
        .filter(|short| !short.as_os_str().is_empty())
        .unwrap_or(path)
}

/// Strips Windows `\\?\` and `\\?\UNC\` verbatim path prefixes from a string path.
#[must_use]
pub fn strip_windows_verbatim_str(raw: &str) -> Cow<'_, str> {
    if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        Cow::Owned(format!(r"\\{unc}"))
    } else if let Some(stripped) = raw.strip_prefix(r"\\?\") {
        Cow::Borrowed(stripped)
    } else {
        Cow::Borrowed(raw)
    }
}

/// Strips Windows `\\?\` and `\\?\UNC\` verbatim prefixes from `path`,
/// returning `path.to_path_buf()` unchanged when no verbatim prefix matches.
#[cfg(windows)]
pub(crate) fn strip_windows_verbatim(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if raw.starts_with(r"\\?\") {
        PathBuf::from(strip_windows_verbatim_str(raw.as_ref()).as_ref())
    } else {
        path.to_path_buf()
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;
    use std::path::{Path, PathBuf};

    use super::{
        lexical_normalize, moved_path, resolve_against_cwd, shown_from_cwd,
        strip_windows_verbatim_str,
    };

    #[test]
    fn a_path_is_shown_short_only_under_the_working_directory() {
        let cwd = std::env::current_dir().expect("current_dir");
        assert_eq!(shown_from_cwd(&cwd.join("src/a.rs")), Path::new("src/a.rs"));
        for whole in [cwd.as_path(), Path::new("/"), Path::new("a.rs")] {
            assert_eq!(shown_from_cwd(whole), whole);
        }
    }

    #[test]
    fn what_is_in_a_renamed_folder_moves_along() {
        let moved = |path| moved_path(Path::new(path), Path::new("/w/src"), Path::new("/w/lib"));
        assert_eq!(moved("/w/src/a.rs"), Some("/w/lib/a.rs".into()));
        assert_eq!(moved("/w/src").unwrap().as_os_str(), "/w/lib");
        assert_eq!(moved("/w/src.rs"), None);
    }

    #[test]
    fn lexical_normalize_handles_dot_segments_and_normal_components() {
        assert_eq!(
            lexical_normalize(Path::new("a/./b/./c/.")),
            PathBuf::from("a/b/c")
        );
        assert_eq!(lexical_normalize(Path::new("./a/b")), PathBuf::from("a/b"));
        assert_eq!(
            lexical_normalize(Path::new("a/b/c")),
            PathBuf::from("a/b/c")
        );
        assert_eq!(
            lexical_normalize(Path::new("/a/./b/c")),
            PathBuf::from("/a/b/c")
        );
        assert_eq!(
            lexical_normalize(Path::new("a/b/../c")),
            PathBuf::from("a/c")
        );
    }

    #[test]
    fn lexical_normalize_clamps_parent_dir_and_falls_back_to_dot() {
        assert_eq!(lexical_normalize(Path::new("")), PathBuf::from("."));
        assert_eq!(lexical_normalize(Path::new(".")), PathBuf::from("."));
        assert_eq!(lexical_normalize(Path::new("./.")), PathBuf::from("."));
        assert_eq!(lexical_normalize(Path::new("..")), PathBuf::from("."));
        assert_eq!(lexical_normalize(Path::new("../..")), PathBuf::from("."));
        assert_eq!(lexical_normalize(Path::new("../a")), PathBuf::from("a"));
        assert_eq!(
            lexical_normalize(Path::new("a/../../b")),
            PathBuf::from("b")
        );
        assert_eq!(lexical_normalize(Path::new("/")), PathBuf::from("/"));
        assert_eq!(lexical_normalize(Path::new("/..")), PathBuf::from("/"));
        assert_eq!(lexical_normalize(Path::new("/../a")), PathBuf::from("/a"));
        assert_eq!(
            lexical_normalize(Path::new("/a/../../b")),
            PathBuf::from("/b")
        );
    }

    #[test]
    fn resolve_against_cwd_joins_relative_and_preserves_absolute() {
        let cwd = std::env::current_dir().expect("current_dir");
        let rel = Path::new("src/lib.rs");
        assert_eq!(resolve_against_cwd(rel), cwd.join(rel));

        let abs = cwd.join("Cargo.toml");
        assert_eq!(resolve_against_cwd(&abs), abs);
    }

    #[test]
    fn strip_windows_verbatim_str_strips_unc_and_drive_prefixes() {
        let unc = strip_windows_verbatim_str(r"\\?\UNC\server\share\dir\file.rs");
        assert!(matches!(unc, Cow::Owned(_)));
        assert_eq!(unc.as_ref(), r"\\server\share\dir\file.rs");

        let drive = strip_windows_verbatim_str(r"\\?\C:\Users\demo\file.rs");
        assert!(matches!(drive, Cow::Borrowed(_)));
        assert_eq!(drive.as_ref(), r"C:\Users\demo\file.rs");

        let plain_win = strip_windows_verbatim_str(r"C:\Users\demo\file.rs");
        assert!(matches!(plain_win, Cow::Borrowed(_)));
        assert_eq!(plain_win.as_ref(), r"C:\Users\demo\file.rs");

        let plain_unix = strip_windows_verbatim_str("/tmp/demo/file.rs");
        assert!(matches!(plain_unix, Cow::Borrowed(_)));
        assert_eq!(plain_unix.as_ref(), "/tmp/demo/file.rs");
    }
}
