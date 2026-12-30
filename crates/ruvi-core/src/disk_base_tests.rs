use std::fs;

use tempfile::tempdir;

use super::*;

/// The base of `path` and the buffer it was read into.
fn opened(path: &Path) -> (DiskBase, Buffer) {
    let buffer = io::load_file(path).unwrap();
    (DiskBase::of(&buffer), buffer)
}

#[test]
fn saves_over_an_unchanged_file_and_creates_a_missing_one() {
    let dir = tempdir().unwrap();
    let (old, new) = (dir.path().join("old.rs"), dir.path().join("x/new.rs"));
    fs::write(&old, "a\n").unwrap();
    for path in [&old, &new] {
        let (base, mut buffer) = opened(path);
        let saved = base.save(&buffer, "b\n", path).unwrap();
        saved.mark(&mut buffer);
        assert_eq!(fs::read_to_string(path).unwrap(), "b\n");
        assert!(!buffer.is_dirty());
        assert_eq!(buffer.file_identity(), io::file_identity(path));
    }
}

/// A refused save leaves the file and no temporary file behind.
#[test]
fn a_refused_save_leaves_the_folder_as_it_was() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("a.rs");
    fs::write(&path, "a\n").unwrap();
    let (base, buffer) = opened(&path);
    fs::write(&path, "mine\n").unwrap();
    let err = base.save(&buffer, "b\n", &path).unwrap_err();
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
        let (base, buffer) = opened(&path);
        let err = base.save(&buffer, "b\n", &path).unwrap_err();
        assert!(matches!(err, DiskBaseError::Partial), "{err}");
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
}

/// The file keeps its byte order mark and line endings.
#[test]
fn the_text_is_saved_as_the_buffer_would_be() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("a.rs");
    fs::write(&path, "\u{feff}a\r\n").unwrap();
    let (base, buffer) = opened(&path);
    let _ = base.save(&buffer, "b\nc\n", &path).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "\u{feff}b\r\nc\r\n");
}

/// What was accepted is what is written: `fixendofline` is for the user's own
/// saves (decision 0112).
#[test]
fn a_text_without_a_last_break_is_saved_without_one() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("a.rs");
    fs::write(&path, "a\n").unwrap();
    let (base, mut buffer) = opened(&path);
    buffer.options_mut().insert_final_newline = true;
    let _ = base.save(&buffer, "b", &path).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "b");
}

/// A name given to text that was never read from it is not a base.
#[test]
fn a_file_that_was_never_read_is_not_replaced() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("a.rs");
    fs::write(&path, "a\n").unwrap();
    let buffer = Buffer::from_text("a\n");
    let err = DiskBase::of(&buffer).check(&path).unwrap_err();
    assert!(matches!(err, DiskBaseError::Changed), "{err}");
}
