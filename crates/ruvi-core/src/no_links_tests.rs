use std::fs;
use std::io::Read as _;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

use tempfile::{TempDir, tempdir};

use super::*;

/// A folder `real` with a file, and a folder `other` with one too.
fn world() -> (TempDir, PathBuf) {
    let dir = tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    for folder in ["real", "other"] {
        fs::create_dir(base.join(folder)).unwrap();
        fs::write(base.join(folder).join("a.txt"), folder).unwrap();
    }
    (dir, base)
}

#[test]
fn a_file_is_opened_only_without_links() {
    let (_dir, base) = world();
    symlink(base.join("real"), base.join("folder")).unwrap();
    symlink(base.join("real/a.txt"), base.join("file")).unwrap();
    let mut text = String::new();
    let mut file = open_file(&base.join("real/a.txt")).unwrap().unwrap();
    file.read_to_string(&mut text).unwrap();
    assert_eq!(text, "real");
    assert!(open_file(&base.join("folder/a.txt")).unwrap().is_none());
    assert!(open_file(&base.join("file")).unwrap().is_none());
    let missing = open_file(&base.join("real/none/a.txt")).unwrap_err();
    assert_eq!(missing.kind(), io::ErrorKind::NotFound);
    assert!(open_file(Path::new("a.txt")).is_err());
}

#[test]
fn an_open_folder_stays_the_same_one() {
    let (_dir, base) = world();
    let folder = Folder::make(&base.join("real")).unwrap().unwrap();
    fs::rename(base.join("real"), base.join("moved")).unwrap();
    symlink(base.join("other"), base.join("real")).unwrap();
    let path = folder.join("a.txt".as_ref());
    assert_eq!(fs::read_to_string(path).unwrap(), "real");
    fs::write(folder.join("new.txt".as_ref()), "").unwrap();
    assert!(base.join("moved/new.txt").exists());
    assert!(!base.join("other/new.txt").exists());
}

#[test]
fn missing_folders_are_made_but_never_behind_a_link() {
    let (_dir, base) = world();
    assert!(Folder::make(&base.join("real/a/b")).unwrap().is_some());
    assert!(base.join("real/a/b").is_dir());
    symlink(base.join("other"), base.join("real/link")).unwrap();
    assert!(Folder::make(&base.join("real/link/b")).unwrap().is_none());
    assert!(Folder::make(&base.join("real/a.txt")).unwrap().is_none());
    assert!(!base.join("other/b").exists());
}

#[test]
fn what_was_found_is_opened_whatever_is_there_later() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("a");
    std::fs::write(&path, "found").unwrap();
    let (found, _) = find(&path).unwrap().unwrap();
    std::fs::rename(&path, path.with_extension("old")).unwrap();
    std::fs::write(&path, "later").unwrap();

    let text = io::read_to_string(reopen(found, &path).unwrap()).unwrap();

    assert_eq!(text, "found");
}
