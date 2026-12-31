//! Shared path normalization and program lookup helpers for `ruvi-core` and
//! downstream crates.

use std::borrow::Cow;
use std::ffi::OsStr;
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

/// Whether `path` refers to an executable regular file (any execute bit set on
/// Unix; any regular file on non-Unix platforms).
#[must_use]
#[cfg(unix)]
pub fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    const ANY_EXECUTE_BITS: u32 = 0o111;
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & ANY_EXECUTE_BITS != 0)
}

/// Whether `path` refers to an executable regular file (any execute bit set on
/// Unix; any regular file on non-Unix platforms).
#[must_use]
#[cfg(not(unix))]
pub fn is_executable(path: &Path) -> bool {
    path.is_file()
}

/// Finds `program` in absolute directories from `extra_paths` (searched first)
/// and then `path_var`.
///
/// Relative directories in `extra_paths` or `path_var` (including empty
/// `$PATH` entries) are ignored so an untrusted working directory cannot
/// shadow system programs. A `program` containing a path separator (more than
/// one path component) is returned as-is if it is an existing file. Returns
/// `None` for an empty `program`.
#[must_use]
pub fn find_program_in_path(
    program: &str,
    extra_paths: &[PathBuf],
    path_var: Option<&OsStr>,
) -> Option<PathBuf> {
    if program.is_empty() {
        return None;
    }
    let as_path = Path::new(program);
    if as_path.components().count() > 1 {
        return as_path.is_file().then(|| as_path.to_path_buf());
    }
    let path_dirs = path_var.map(std::env::split_paths).into_iter().flatten();
    let dirs = extra_paths
        .iter()
        .cloned()
        .chain(path_dirs)
        // A relative one could come from the project.
        .filter(|dir| dir.is_absolute());
    let exts: &[&str] = if cfg!(windows) {
        &["", ".exe", ".cmd", ".bat"]
    } else {
        &[""]
    };
    for dir in dirs {
        for ext in exts {
            let candidate = if ext.is_empty() {
                dir.join(program)
            } else {
                dir.join(format!("{program}{ext}"))
            };
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;
    use std::ffi::OsStr;
    use std::path::{Path, PathBuf};

    use super::{
        find_program_in_path, is_executable, lexical_normalize, resolve_against_cwd,
        shown_from_cwd, strip_windows_verbatim_str,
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

    #[cfg(unix)]
    fn make_executable(path: &Path) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
            .expect("set_permissions");
    }

    #[test]
    fn is_executable_distinguishes_files_dirs_and_permissions() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(!is_executable(dir.path()));
        assert!(!is_executable(&dir.path().join("missing")));

        let file = dir.path().join("tool");
        std::fs::write(&file, b"#!/bin/sh\n").expect("write");
        #[cfg(unix)]
        {
            assert!(!is_executable(&file));
            make_executable(&file);
        }
        assert!(is_executable(&file));
    }

    #[test]
    fn find_program_in_path_handles_empty_and_multi_component_paths() {
        assert_eq!(find_program_in_path("", &[], None), None);

        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("tool");
        std::fs::write(&file, b"#!/bin/sh\n").expect("write");

        let file_str = file.to_str().expect("utf8 path");
        assert_eq!(find_program_in_path(file_str, &[], None), Some(file));

        let dir_str = dir.path().to_str().expect("utf8 path");
        assert_eq!(find_program_in_path(dir_str, &[], None), None);

        let missing = dir.path().join("missing");
        assert_eq!(
            find_program_in_path(missing.to_str().expect("utf8 path"), &[], None),
            None
        );
    }

    #[cfg(unix)]
    #[test]
    fn find_program_in_path_prefers_extra_paths_and_skips_non_executable() {
        let dir = tempfile::tempdir().expect("tempdir");
        let extra = dir.path().join("extra");
        let path_dir = dir.path().join("path_dir");
        std::fs::create_dir_all(&extra).expect("mkdir extra");
        std::fs::create_dir_all(&path_dir).expect("mkdir path_dir");

        let extra_bin = extra.join("demo-tool");
        let path_bin = path_dir.join("demo-tool");
        std::fs::write(&extra_bin, b"#!/bin/sh\n").expect("write extra");
        std::fs::write(&path_bin, b"#!/bin/sh\n").expect("write path");
        make_executable(&path_bin);

        // Non-executable in extra_paths is skipped in favor of executable in path_var.
        assert_eq!(
            find_program_in_path(
                "demo-tool",
                std::slice::from_ref(&extra),
                Some(path_dir.as_os_str()),
            ),
            Some(path_bin.clone())
        );

        // Once executable, extra_paths takes precedence over path_var.
        make_executable(&extra_bin);
        assert_eq!(
            find_program_in_path(
                "demo-tool",
                std::slice::from_ref(&extra),
                Some(path_dir.as_os_str()),
            ),
            Some(extra_bin)
        );

        // Without path_var or extra_paths, nothing is found.
        assert_eq!(find_program_in_path("demo-tool", &[], None), None);

        // Relative and empty PATH entries are ignored so untrusted projects cannot shadow tools.
        let cwd = std::env::current_dir().expect("current_dir");
        let mut rel_bin = PathBuf::new();
        for _ in cwd.components() {
            rel_bin.push("..");
        }
        rel_bin.push("bin");
        if is_executable(&rel_bin.join("sh")) {
            assert_eq!(
                find_program_in_path("sh", &[], Some(OsStr::new(&rel_bin))),
                None
            );
            assert_eq!(
                find_program_in_path("sh", std::slice::from_ref(&rel_bin), None),
                None
            );
        }
        assert_eq!(
            find_program_in_path("demo-tool", &[], Some(OsStr::new(":/nonexistent"))),
            None
        );
    }
}
