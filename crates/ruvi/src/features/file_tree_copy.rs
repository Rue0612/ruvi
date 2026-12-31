//! Copies a file or a folder for the file tree, whole or with an error: a move
//! to another disk deletes the source after it.

use std::fs;
use std::io::{Error, ErrorKind, Result};
use std::path::Path;

/// Copies `src` to `dest`, which isn't there yet. A link stays a link, and a
/// folder keeps who may read it.
pub(super) fn copy_entry(src: &Path, dest: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(src)?;
    let kind = meta.file_type();
    if kind.is_symlink() {
        return copy_link(src, dest);
    }
    if kind.is_file() {
        return fs::copy(src, dest).map(drop);
    }
    // Reading a pipe, for one, could wait forever.
    if !kind.is_dir() {
        return Err(Error::new(
            ErrorKind::Unsupported,
            format!("{} is not a file, a folder or a link", src.display()),
        ));
    }
    fs::create_dir(dest)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        copy_entry(&entry.path(), &dest.join(entry.file_name()))?;
    }
    // Last, since the folder may be read-only.
    fs::set_permissions(dest, meta.permissions())
}

#[cfg(unix)]
fn copy_link(src: &Path, dest: &Path) -> Result<()> {
    std::os::unix::fs::symlink(fs::read_link(src)?, dest)
}

#[cfg(not(unix))]
fn copy_link(src: &Path, _: &Path) -> Result<()> {
    Err(Error::new(
        ErrorKind::Unsupported,
        format!("{} is a link", src.display()),
    ))
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::{PermissionsExt as _, symlink};
    use std::os::unix::net::UnixListener;

    use super::*;

    #[test]
    fn a_folder_is_copied_with_its_links_and_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let (src, dest) = (dir.path().join("src"), dir.path().join("dest"));
        fs::create_dir_all(src.join("in")).unwrap();
        fs::write(src.join("in/a"), "a").unwrap();
        symlink("in/a", src.join("link")).unwrap();
        symlink("nowhere", src.join("in/broken")).unwrap();
        fs::set_permissions(&src, fs::Permissions::from_mode(0o700)).unwrap();

        copy_entry(&src, &dest).unwrap();

        assert_eq!(fs::read_to_string(dest.join("in/a")).unwrap(), "a");
        assert_eq!(fs::read_link(dest.join("link")).unwrap(), Path::new("in/a"));
        let broken = fs::read_link(dest.join("in/broken")).unwrap();
        assert_eq!(broken, Path::new("nowhere"));
        let mode = fs::metadata(&dest).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    #[test]
    fn what_cannot_be_copied_is_an_error_and_not_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        fs::create_dir(&src).unwrap();
        let _socket = UnixListener::bind(src.join("socket")).unwrap();
        let err = copy_entry(&src, &dir.path().join("dest")).unwrap_err();
        assert!(err.to_string().contains("socket"), "{err}");
    }
}
