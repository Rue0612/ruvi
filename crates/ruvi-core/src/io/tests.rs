use std::fs;
use tempfile::tempdir;

use super::*;

#[test]
fn new_file_and_directory_error() {
    let dir = tempdir().unwrap();

    // Directory returns IsDirectory
    assert!(matches!(
        load_file(dir.path()),
        Err(IoError::IsDirectory(_))
    ));

    // Nonexistent path returns empty [New] buffer bound to path
    let new_path = dir.path().join("fresh.txt");
    let buf = load_file(&new_path).unwrap();
    assert_eq!(buf.path().map(PathBuf::as_path), Some(new_path.as_path()));
    assert_eq!(buf.file_identity(), None);
    assert!(!buf.readonly());
    assert_eq!(buf.len_bytes(), 0);
    assert!(!buf.is_dirty());
}

#[test]
fn bom_and_crlf_roundtrip_without_duplication() {
    let dir = tempdir().unwrap();
    let file_path = dir.path().join("win.txt");
    let original = b"\xEF\xBB\xBFline1\r\nline2\r\n";
    fs::write(&file_path, original).unwrap();

    let mut buf = load_file(&file_path).unwrap();
    assert!(buf.has_bom());
    assert_eq!(buf.line_ending(), LineEnding::CrLf);
    assert!(!buf.encoding_lossy());
    assert!(!buf.readonly());
    // Rope stores normalized LF without BOM
    assert_eq!(buf.rope().to_string(), "line1\nline2\n");

    save_file(&mut buf, None, false).unwrap();
    let saved = fs::read(&file_path).unwrap();
    assert_eq!(saved, original);
}

#[test]
fn lossy_utf8_and_binary_guards_refuse_normal_save() {
    let dir = tempdir().unwrap();
    let bad_utf8 = dir.path().join("latin1.bin");
    fs::write(&bad_utf8, b"hello \xFF world").unwrap();

    let mut buf = load_file(&bad_utf8).unwrap();
    assert!(buf.encoding_lossy());
    assert!(buf.readonly());
    assert!(matches!(
        save_file(&mut buf, None, false),
        Err(IoError::EncodingLossy(_))
    ));

    // Force save succeeds
    save_file(&mut buf, None, true).unwrap();

    // NUL byte triggers binary_guard + readonly
    let bin_buf = load_bytes(b"abc\0def");
    assert!(bin_buf.binary_guard());
    assert!(bin_buf.readonly());
}

#[test]
fn large_file_and_long_line_guards() {
    let dir = tempdir().unwrap();
    let long_line_path = dir.path().join("minified.js");
    let long_line = "x".repeat(MAX_NORMAL_LINE_BYTES + 10);
    fs::write(&long_line_path, &long_line).unwrap();

    let mut buf = load_file(&long_line_path).unwrap();
    assert!(buf.large_file_guard());
    assert!(buf.readonly());
    assert!(matches!(
        save_file(&mut buf, None, false),
        Err(IoError::ReadOnly(_))
    ));

    // > 10 MiB file guard
    let big_path = dir.path().join("big.txt");
    let big_bytes = vec![b'a'; usize::try_from(MAX_NORMAL_FILE_BYTES).unwrap() + 64];
    fs::write(&big_path, &big_bytes).unwrap();
    let big_buf = load_file(&big_path).unwrap();
    assert!(big_buf.large_file_guard());
    assert!(big_buf.readonly());
    assert!(big_buf.len_bytes() <= usize::try_from(MAX_NORMAL_FILE_BYTES).unwrap());
}

#[cfg(unix)]
#[test]
fn symlink_preserving_atomic_save_refreshes_inode_and_preserves_perms() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let dir = tempdir().unwrap();
    let target_dir = dir.path().join("real");
    fs::create_dir(&target_dir).unwrap();
    let target_path = target_dir.join("target.txt");
    fs::write(&target_path, "before\n").unwrap();
    fs::set_permissions(&target_path, fs::Permissions::from_mode(0o640)).unwrap();

    let link_path = dir.path().join("link.txt");
    symlink(&target_path, &link_path).unwrap();

    let mut buf = load_file(&link_path).unwrap();
    let old_id = buf.file_identity().unwrap();

    // Modify buffer
    let tx = crate::tx::Transaction::new(
        crate::tx::ChangeSet::single(
            crate::tx::Edit::new(
                crate::coords::ByteIdx(0),
                crate::coords::ByteIdx(6),
                "after",
            ),
            buf.rope(),
        )
        .unwrap(),
        None,
        None,
        None,
        crate::tx::TxOrigin::User,
    );
    buf.commit(tx).unwrap();

    save_file(&mut buf, None, false).unwrap();

    // Symlink itself must remain a symlink!
    assert!(
        fs::symlink_metadata(&link_path)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    // Target file content updated and permissions preserved
    assert_eq!(fs::read_to_string(&target_path).unwrap(), "after\n");
    let perms = fs::metadata(&target_path).unwrap().permissions().mode() & 0o777;
    assert_eq!(perms, 0o640);
    // Post-persist identity updated to new inode
    let post_id = file_identity(&target_path).unwrap();
    assert_eq!(buf.file_identity(), Some(post_id));
    assert_ne!(old_id.ino, 0);
}

#[test]
fn trim_incomplete_trailing_utf8_handles_multibyte_boundaries_and_invalid_tails() {
    // Valid incomplete trailing sequences preceded by 4-byte emoji
    assert_eq!(
        trim_incomplete_trailing_utf8(b"\xF0\x9F\xA6\x80\xC3"),
        b"\xF0\x9F\xA6\x80"
    );
    assert_eq!(
        trim_incomplete_trailing_utf8(b"\xF0\x9F\xA6\x80\xE2\x82"),
        b"\xF0\x9F\xA6\x80"
    );
    assert_eq!(
        trim_incomplete_trailing_utf8(b"\xF0\x9F\xA6\x80\xF0\x9F\xA6"),
        b"\xF0\x9F\xA6\x80"
    );

    // Complete trailing multi-byte characters are preserved
    assert_eq!(
        trim_incomplete_trailing_utf8("🦀é".as_bytes()),
        "🦀é".as_bytes()
    );
    assert_eq!(
        trim_incomplete_trailing_utf8("🦀".as_bytes()),
        "🦀".as_bytes()
    );
    assert_eq!(trim_incomplete_trailing_utf8(b""), b"");

    // Genuinely invalid UTF-8 tails must NOT be swallowed
    assert_eq!(trim_incomplete_trailing_utf8(b"abc\x80"), b"abc\x80");
    assert_eq!(
        trim_incomplete_trailing_utf8(b"\x80\x80\x80"),
        b"\x80\x80\x80"
    );
    assert_eq!(
        trim_incomplete_trailing_utf8(b"\xC3\x80\x80"),
        b"\xC3\x80\x80"
    );
    assert_eq!(trim_incomplete_trailing_utf8(b"a\xF5\x80"), b"a\xF5\x80");
    assert_eq!(trim_incomplete_trailing_utf8(b"a\xE0\x80"), b"a\xE0\x80");
    assert_eq!(trim_incomplete_trailing_utf8(b"a\xED\xA0"), b"a\xED\xA0");
}

#[test]
fn load_file_over_10mib_with_multibyte_chars_near_boundary_is_not_lossy() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("big_utf8.txt");
    let limit = usize::try_from(MAX_NORMAL_FILE_BYTES).unwrap();
    let mut valid_utf8 = vec![b'a'; limit - 5];
    valid_utf8.extend_from_slice("🦀".as_bytes());
    valid_utf8.extend_from_slice("é".as_bytes());
    valid_utf8.extend_from_slice(b"\n");
    fs::write(&path, &valid_utf8).unwrap();

    let buf = load_file(&path).unwrap();
    assert!(buf.truncated());
    assert!(buf.large_file_guard());
    assert!(buf.readonly());
    assert!(!buf.encoding_lossy());
}

#[test]
fn truncated_buffer_blocks_force_save_in_place_and_allows_save_to_new_path() {
    let dir = tempdir().unwrap();
    let big_path = dir.path().join("big.txt");
    let limit = usize::try_from(MAX_NORMAL_FILE_BYTES).unwrap();
    let mut original = vec![b'a'; limit];
    original.extend_from_slice(b"\ntail-must-not-be-lost\n");
    fs::write(&big_path, &original).unwrap();

    let mut buf = load_file(&big_path).unwrap();
    assert!(buf.truncated());
    assert!(buf.large_file_guard());
    assert!(buf.readonly());

    // Normal save and force save to own file are both blocked
    assert!(matches!(
        save_file(&mut buf, None, false),
        Err(IoError::TruncatedBuffer(_))
    ));
    assert!(matches!(
        save_file(&mut buf, None, true),
        Err(IoError::TruncatedBuffer(_))
    ));
    assert!(matches!(
        save_file(&mut buf, Some(&big_path), true),
        Err(IoError::TruncatedBuffer(_))
    ));
    // Original file on disk must be completely unchanged
    assert_eq!(fs::read(&big_path).unwrap(), original);

    // Writing a copy to a brand-new path succeeds; the buffer stays on its file
    let new_path = dir.path().join("copy.txt");
    let saved = save_file(&mut buf, Some(&new_path), false).unwrap();
    assert_eq!(saved, new_path);
    assert!(buf.truncated());
    assert_eq!(buf.path(), Some(&big_path));
    assert_eq!(fs::read(&new_path).unwrap().len(), limit);
    assert_eq!(fs::read(&big_path).unwrap(), original);
}

#[cfg(unix)]
#[test]
fn truncated_buffer_blocks_force_save_through_symlink_and_hardlink() {
    use std::os::unix::fs::symlink;

    let dir = tempdir().unwrap();
    let big_path = dir.path().join("big.txt");
    let limit = usize::try_from(MAX_NORMAL_FILE_BYTES).unwrap();
    let original = vec![b'z'; limit + 128];
    fs::write(&big_path, &original).unwrap();

    let link_path = dir.path().join("big_link.txt");
    symlink(&big_path, &link_path).unwrap();
    let hard_path = dir.path().join("big_hard.txt");
    fs::hard_link(&big_path, &hard_path).unwrap();

    let mut buf = load_file(&big_path).unwrap();
    assert!(buf.truncated());

    assert!(matches!(
        save_file(&mut buf, Some(&link_path), true),
        Err(IoError::TruncatedBuffer(_))
    ));
    assert!(matches!(
        save_file(&mut buf, Some(&hard_path), true),
        Err(IoError::TruncatedBuffer(_))
    ));
    assert_eq!(fs::read(&big_path).unwrap(), original);
}

#[test]
fn non_truncated_long_line_file_still_allows_force_save() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("minified.js");
    let long_line = "x".repeat(MAX_NORMAL_LINE_BYTES + 64);
    fs::write(&path, &long_line).unwrap();

    let mut buf = load_file(&path).unwrap();
    assert!(!buf.truncated());
    assert!(buf.large_file_guard());
    assert!(buf.readonly());

    assert!(matches!(
        save_file(&mut buf, None, false),
        Err(IoError::ReadOnly(_))
    ));
    save_file(&mut buf, None, true).unwrap();
}

#[test]
fn save_refuses_a_file_rewritten_in_place_since_it_was_read() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("notes.txt");
    fs::write(&path, "mine\n").unwrap();
    let mut buf = load_file(&path).unwrap();

    fs::write(&path, "theirs\n").unwrap();

    assert!(matches!(
        save_file(&mut buf, None, false),
        Err(IoError::ChangedOnDisk(_))
    ));
    assert_eq!(fs::read_to_string(&path).unwrap(), "theirs\n");
}

#[test]
fn a_refused_save_leaves_nothing_behind() {
    let dir = tempdir().unwrap();
    let folder = dir.path().join("folder");
    fs::create_dir(&folder).unwrap();
    let mut buf = Buffer::from_rope(Rope::from_str("text\n"));

    assert!(save_file(&mut buf, Some(&folder), true).is_err());

    let names: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, ["folder"]);
}

#[test]
fn a_path_written_as_a_folder_is_not_saved_to() {
    let dir = tempdir().unwrap();
    let mut buf = Buffer::from_rope(Rope::from_str("text\n"));
    for end in ["new/", "new/."] {
        let path = dir.path().join(end);
        assert!(matches!(
            save_file(&mut buf, Some(&path), true),
            Err(IoError::IsDirectory(_))
        ));
    }
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn a_file_written_as_a_folder_is_not_opened() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("a.txt"), "text\n").unwrap();
    assert!(load_file(&dir.path().join("a.txt/")).is_err());
}

#[test]
fn a_plugin_is_not_told_where_a_link_leads() {
    let moved = IoError::Moved("project/a".into(), "/home/secret".into());
    assert!(moved.to_string().contains("secret"));
    assert!(!moved.for_plugin().contains("secret"));
}

/// A save that fails says which file and why, once.
#[test]
fn a_save_into_a_missing_folder_names_the_file() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("no-such-folder/notes.txt");
    let mut buf = Buffer::from_text("text\n");
    let err = save_file(&mut buf, Some(&path), false).unwrap_err();
    assert!(matches!(err, IoError::NotSaved { .. }), "{err:?}");
    let said = format!(
        "E212: Cannot save {}: its folder does not exist",
        path.display()
    );
    assert_eq!(err.to_string(), said);
}
