//! Regression tests for mark shifting across multi-edit transactions, mixed line
//! endings, new-file permissions, and saving over a file replaced on disk.

use std::fs;

use ruvi_core::buffer::Buffer;
use ruvi_core::coords::{BufferPoint, BufferRow, ByteIdx};
use ruvi_core::io::{self, IoError};
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};

#[test]
fn local_mark_survives_multi_edit_transaction() {
    let mut buf = Buffer::from_text(&"x".repeat(100));
    buf.set_mark(
        'a',
        BufferPoint {
            row: BufferRow(0),
            byte_col: 95,
        },
    );
    let changes = ChangeSet::from_edits(
        vec![
            Edit::new(ByteIdx(0), ByteIdx(50), ""),
            Edit::new(ByteIdx(90), ByteIdx(90), "y"),
        ],
        buf.rope(),
    )
    .expect("valid edits");
    buf.commit(Transaction::new(changes, None, None, None, TxOrigin::User))
        .expect("commit");

    // 95 -> 96 (one byte inserted before it) -> 46 (fifty bytes deleted before it).
    assert_eq!(buf.mark('a').expect("mark a").byte_col, 46);
}

#[test]
fn mixed_line_endings_round_trip_unchanged() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("mixed.txt");
    fs::write(&path, b"a\r\nb\nc\n").expect("write fixture");

    let mut buf = io::load_file(&path).expect("load");
    io::save_file(&mut buf, None, false).expect("save");

    assert_eq!(fs::read(&path).expect("read back"), b"a\r\nb\nc\n");
}

#[cfg(unix)]
#[test]
fn new_file_gets_umask_permissions() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().expect("tempdir");
    // A file created the ordinary way shows what the current umask produces.
    let reference = dir.path().join("reference.txt");
    fs::File::create(&reference).expect("create reference");
    let expected = fs::metadata(&reference).expect("stat").permissions().mode() & 0o777;

    let path = dir.path().join("new.txt");
    let mut buf = Buffer::from_text("hi\n");
    io::save_file(&mut buf, Some(&path), false).expect("save");

    let mode = fs::metadata(&path).expect("stat").permissions().mode() & 0o777;
    assert_eq!(mode, expected);
}

#[cfg(unix)]
#[test]
fn save_refuses_to_overwrite_file_replaced_on_disk() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("shared.txt");
    fs::write(&path, "original\n").expect("write fixture");
    let mut buf = io::load_file(&path).expect("load");

    // Another program replaces the file atomically, as editors and `git checkout` do.
    let replacement = dir.path().join("shared.txt.new");
    fs::write(&replacement, "theirs\n").expect("write replacement");
    fs::rename(&replacement, &path).expect("replace");

    let err = io::save_file(&mut buf, None, false).expect_err("must refuse");
    assert!(matches!(err, IoError::ChangedOnDisk(p) if p == path));
    assert_eq!(fs::read_to_string(&path).expect("read"), "theirs\n");

    io::save_file(&mut buf, None, true).expect("forced save");
    assert_eq!(fs::read_to_string(&path).expect("read"), "original\n");

    // After a successful save the buffer tracks the new file again.
    io::save_file(&mut buf, None, false).expect("normal save after force");
}
