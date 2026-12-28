use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use tempfile::{TempDir, tempdir};

use super::*;
use crate::io::load_file;
use crate::review::DiffSide;

const TEXT: &[u8] = b"one\ntwo\n";

/// A file that holds `bytes`, and the review of its deletion.
fn deletion(bytes: &[u8]) -> (TempDir, PathBuf, ReviewFile) {
    let dir = tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("a.rs");
    fs::write(&path, bytes).unwrap();
    let file = ReviewFile::deletion_of(path.clone(), &load_file(&path).unwrap());
    (dir, path, file)
}

fn check(file: &ReviewFile, path: &Path) -> Result<(), DeletionError> {
    file.deletion
        .unwrap()
        .check(path, Instant::now() + Duration::from_secs(20))
}

/// A line too long to edit is no reason to keep a file.
#[test]
fn a_file_that_holds_what_was_shown_can_go() {
    let long = "x".repeat(20_000);
    for bytes in [TEXT, b"", b"\xEF\xBB\xBFone\r\ntwo\r\n", long.as_bytes()] {
        let (_dir, path, file) = deletion(bytes);
        assert_eq!(check(&file, &path), Ok(()));
    }
}

#[test]
fn a_file_that_changed_stays() {
    let (dir, path, file) = deletion(TEXT);
    fs::write(&path, "one\nTWO\n").unwrap();
    assert_eq!(check(&file, &path), Err(DeletionError::Changed));
    fs::write(&path, "one\r\ntwo\r\n").unwrap();
    assert_eq!(check(&file, &path), Err(DeletionError::Changed));
    fs::remove_file(&path).unwrap();
    assert_eq!(check(&file, &path), Err(DeletionError::Gone));
    fs::create_dir(&path).unwrap();
    assert_eq!(check(&file, &path), Err(DeletionError::NotAFile));
    drop(dir);
}

#[test]
fn a_file_the_review_could_not_show_stays() {
    for bytes in [b"a\0b".as_slice(), b"\xff\xfe"] {
        let (_dir, path, file) = deletion(bytes);
        assert_eq!(check(&file, &path), Err(DeletionError::Partial));
    }
}

#[cfg(unix)]
#[test]
fn a_link_put_there_since_is_not_followed() {
    let (dir, path, file) = deletion(TEXT);
    let mine = dir.path().join("mine.rs");
    fs::rename(&path, &mine).unwrap();
    std::os::unix::fs::symlink(&mine, &path).unwrap();
    assert_eq!(check(&file, &path), Err(DeletionError::Linked));
}

/// An empty file is asked about too, and all of any other is one change.
#[test]
fn a_deletion_is_one_change_nobody_can_edit() {
    let (_dir, _, mut file) = deletion(b"");
    assert_eq!(file.hunks.len(), 1);
    assert_eq!(file.hunk_at_row(DiffSide::Base, 0), Some(0));
    file.decide(0, HunkDecision::Accepted, None);
    assert!(file.is_going());

    let (_dir, _, mut file) = deletion(TEXT);
    assert_eq!(file.hunks[0].diff.old_count, 2);
    file.decide(0, HunkDecision::Accepted, None);
    file.set_after_text("typed\n");
    assert_eq!(
        (file.after_text(), file.hunk_counts().0),
        (String::new(), 1)
    );
}

/// Emptying a file and deleting it look the same, and are not.
#[test]
fn a_yes_to_an_empty_file_is_no_yes_to_deleting_it() {
    let (_dir, path, deleted) = deletion(TEXT);
    let mut emptied = ReviewFile::from_texts(path, None, None, "one\ntwo\n", "");
    emptied.decide(0, HunkDecision::Accepted, None);
    let mut now = deleted.clone();
    assert_eq!(now.take_over(&emptied), []);
    assert_eq!(now.hunk_counts(), (0, 0, 1));

    let mut accepted = deleted.clone();
    accepted.decide(0, HunkDecision::Accepted, None);
    now.take_over(&accepted);
    assert_eq!(now.hunk_counts(), (1, 0, 0));
}
