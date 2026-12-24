use std::fs;

use tempfile::tempdir;

use super::*;

/// The base of `path` and a buffer that proposes `text` for it.
fn proposal(path: &Path, text: &str) -> (DiskBase, Buffer) {
    let base = DiskBase::of(&io::load_file(path).unwrap());
    (base, Buffer::from_text(text))
}

#[test]
fn saves_over_an_unchanged_file_and_creates_a_missing_one() {
    let dir = tempdir().unwrap();
    let (old, new) = (dir.path().join("old.rs"), dir.path().join("x/new.rs"));
    fs::write(&old, "a\n").unwrap();
    for path in [&old, &new] {
        let (base, mut buffer) = proposal(path, "b\n");
        base.save(&mut buffer, path).unwrap();
        assert_eq!(fs::read_to_string(path).unwrap(), "b\n");
        assert!(!buffer.is_dirty());
        assert_eq!(buffer.file_identity(), io::file_identity(path).ok());
    }
}

/// A refused save leaves the file and no temporary file behind.
#[test]
fn a_refused_save_leaves_the_folder_as_it_was() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("a.rs");
    fs::write(&path, "a\n").unwrap();
    let (base, mut buffer) = proposal(&path, "b\n");
    fs::write(&path, "mine\n").unwrap();
    let err = base.save(&mut buffer, &path).unwrap_err();
    assert!(matches!(err, DiskBaseError::Changed), "{err}");
    assert_eq!(fs::read_to_string(&path).unwrap(), "mine\n");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn a_file_that_is_not_all_text_is_never_saved() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("a.bin");
    for bytes in [&b"a\xFF\n"[..], b"a\0b\n"] {
        fs::write(&path, bytes).unwrap();
        let (base, mut buffer) = proposal(&path, "b\n");
        let err = base.save(&mut buffer, &path).unwrap_err();
        assert!(matches!(err, DiskBaseError::Partial), "{err}");
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
}
