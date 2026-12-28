//! Atomic package directories with one kept-back previous version.
//!
//! Every package kind lives in its own root (`grammars/`, `servers/`). A
//! package is built in a staging directory inside that root, so it is on the
//! same filesystem, and only then moved into place with `rename`. The version
//! it replaces (or a removed package) moves to `<root>/.prev/<name>`, so one
//! step can always be undone with [`restore_previous`]. A failure at any point
//! leaves the installed package as it was.

use crate::persistence::create_private_dir;
use std::io;
use std::path::{Path, PathBuf};

/// Directory, inside a package root, that keeps the previous version of each package.
pub const PREV_DIR: &str = ".prev";

/// Where the kept-back previous version of `name` lives.
#[must_use]
pub fn prev_path(root: &Path, name: &str) -> PathBuf {
    root.join(PREV_DIR).join(name)
}

/// Whether a previous version of `name` is kept.
#[must_use]
pub fn has_previous(root: &Path, name: &str) -> bool {
    prev_path(root, name).is_dir()
}

/// Creates an empty staging directory inside `root`, removed when dropped.
///
/// # Errors
/// Fails when `root` cannot be created or written.
pub fn staging_dir(root: &Path) -> io::Result<tempfile::TempDir> {
    create_private_dir(root)?;
    tempfile::Builder::new()
        .prefix(".staging-")
        .tempdir_in(root)
}

/// Moves the fully built package `staged` to `<root>/<name>`.
///
/// The installed version, if any, becomes the previous version (replacing
/// an older kept one). If the final move fails, the installed version is put
/// back, so `<root>/<name>` is never missing or half-written.
///
/// # Errors
/// Fails when a rename fails; the installed package is unchanged then.
pub fn commit(root: &Path, name: &str, staged: &Path) -> io::Result<()> {
    let dest = root.join(name);
    let prev = prev_path(root, name);
    let had_old = dest.exists();
    if had_old {
        create_private_dir(&root.join(PREV_DIR))?;
        if prev.exists() {
            std::fs::remove_dir_all(&prev)?;
        }
        std::fs::rename(&dest, &prev)?;
    }
    if let Err(err) = std::fs::rename(staged, &dest) {
        if had_old {
            let _ = std::fs::rename(&prev, &dest);
        }
        return Err(err);
    }
    Ok(())
}

/// Moves `<root>/<name>` to the previous-version slot, so the removal can be
/// undone. Returns `false` when it is not installed.
///
/// # Errors
/// Fails when the move fails; the package stays installed then.
pub fn remove(root: &Path, name: &str) -> io::Result<bool> {
    let dest = root.join(name);
    if !dest.exists() {
        return Ok(false);
    }
    create_private_dir(&root.join(PREV_DIR))?;
    let prev = prev_path(root, name);
    if prev.exists() {
        std::fs::remove_dir_all(&prev)?;
    }
    std::fs::rename(&dest, &prev)?;
    Ok(true)
}

/// Swaps `<root>/<name>` with its previous version. Running it twice gets
/// back to where it started. When the package is not installed (it was
/// removed), the previous version is simply put back.
///
/// Returns `false` when no previous version is kept.
///
/// # Errors
/// Fails when a rename fails; whatever was installed stays installed then.
pub fn restore_previous(root: &Path, name: &str) -> io::Result<bool> {
    let dest = root.join(name);
    let prev = prev_path(root, name);
    if !prev.is_dir() {
        return Ok(false);
    }
    let swap = root.join(PREV_DIR).join(format!(".swap-{name}"));
    if swap.exists() {
        std::fs::remove_dir_all(&swap)?;
    }
    let had_current = dest.exists();
    if had_current {
        std::fs::rename(&dest, &swap)?;
    }
    if let Err(err) = std::fs::rename(&prev, &dest) {
        if had_current {
            let _ = std::fs::rename(&swap, &dest);
        }
        return Err(err);
    }
    if had_current {
        std::fs::rename(&swap, &prev)?;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pkg(dir: &Path, text: &str) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("v"), text).unwrap();
    }

    fn read(dir: &Path) -> String {
        std::fs::read_to_string(dir.join("v")).unwrap()
    }

    #[test]
    fn commit_keeps_the_old_version_and_restore_swaps_back_and_forth() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let stage = staging_dir(root).unwrap();
        pkg(&stage.path().join("a"), "1");
        commit(root, "a", &stage.path().join("a")).unwrap();
        assert_eq!(read(&root.join("a")), "1");
        assert!(!has_previous(root, "a"));

        let stage = staging_dir(root).unwrap();
        pkg(&stage.path().join("a"), "2");
        commit(root, "a", &stage.path().join("a")).unwrap();
        assert_eq!(read(&root.join("a")), "2");
        assert_eq!(read(&prev_path(root, "a")), "1");

        assert!(restore_previous(root, "a").unwrap());
        assert_eq!(read(&root.join("a")), "1");
        assert_eq!(read(&prev_path(root, "a")), "2");
        assert!(restore_previous(root, "a").unwrap());
        assert_eq!(read(&root.join("a")), "2");
    }

    #[test]
    fn failed_commit_leaves_the_installed_version() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        pkg(&root.join("a"), "1");
        let missing = root.join("nothing-here");
        assert!(commit(root, "a", &missing).is_err());
        assert_eq!(read(&root.join("a")), "1");
    }

    #[test]
    fn removal_can_be_undone() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        pkg(&root.join("a"), "1");
        assert!(remove(root, "a").unwrap());
        assert!(!root.join("a").exists());
        assert!(!remove(root, "a").unwrap());
        assert!(restore_previous(root, "a").unwrap());
        assert_eq!(read(&root.join("a")), "1");
        assert!(!has_previous(root, "a"));
        assert!(!restore_previous(root, "a").unwrap());
    }
}
