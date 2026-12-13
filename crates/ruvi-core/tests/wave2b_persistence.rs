#![forbid(unsafe_code)]
//! Integration and contract tests for Wave 2B `T2.3` (`ruvi_core::persistence`).

use std::fs;
use std::path::{Path, PathBuf};

use ropey::Rope;
use ruvi_core::buffer::Buffer;
use ruvi_core::coords::{BufferPoint, BufferRow, ByteIdx, CharIdx};
use ruvi_core::extmarks::{Gravity, NamespaceId};
use ruvi_core::persistence::recovery::{
    MAX_RECOVERY_UNCOMPRESSED_BYTES, RECOVERY_MAGIC, RecoveryLiveness, RecoveryRecord,
    current_hostname, list_recovery_snapshots, read_recovery_snapshot, recovery_file_path,
    remove_recovery_snapshot, write_recovery_record, write_recovery_snapshot,
};
use ruvi_core::persistence::state::{
    MAX_CMD_HISTORY, MAX_CURSOR_POSITIONS, MAX_MRU_FILES, MAX_SEARCH_HISTORY,
    MAX_STATE_UNCOMPRESSED_BYTES, PersistedGlobalMark, PersistentState, STATE_MAGIC,
};
use ruvi_core::persistence::undofile::{
    MAX_UNDOFILE_UNCOMPRESSED_BYTES, UNDOFILE_MAGIC, UndoLoadResult, load_undo_file,
    save_undo_file, undo_file_path,
};
use ruvi_core::persistence::{
    PersistenceError, PersistencePaths, ensure_secure_dir, path_hash_hex, rope_sha256,
    write_secure_atomic,
};
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};
use tempfile::tempdir;

#[test]
fn persistence_paths_and_rope_sha256_streaming_match() {
    let dir = tempdir().unwrap();
    let paths = PersistencePaths::from_data_dir(dir.path());
    assert_eq!(paths.undo_dir, dir.path().join("undo"));
    assert_eq!(paths.recovery_dir, dir.path().join("recovery"));
    assert_eq!(paths.state_file, dir.path().join("state.bin"));

    // Construct a multi-chunk rope (> 1 KiB) and verify streaming digest matches byte-for-byte.
    let text = "héllo 🦀 world\n".repeat(300);
    let rope = Rope::from_str(&text);
    let buf = Buffer::from_text(&text);
    assert_eq!(rope_sha256(&rope), rope_sha256(buf.rope()));
    assert_ne!(
        rope_sha256(&rope),
        rope_sha256(&Rope::from_str("different"))
    );
}

#[test]
fn path_hash_hex_consistent_across_relative_dot_dot_and_before_after_creation() {
    let dir = tempdir().unwrap();
    let sub = dir.path().join("sub");
    fs::create_dir(&sub).unwrap();
    let target = sub.join("note.rs");

    // Hash before target file exists vs after target file is created.
    let hash_before = path_hash_hex(&target);
    assert_eq!(hash_before.len(), 64);

    // Non-existent nested segments with `.` and `..` normalize to the same canonical target.
    let messy = dir
        .path()
        .join("sub")
        .join("missing")
        .join("..")
        .join(".")
        .join("note.rs");
    assert_eq!(path_hash_hex(&messy), hash_before);

    fs::write(&target, "fn main() {}\n").unwrap();
    let hash_after = path_hash_hex(&target);
    assert_eq!(hash_before, hash_after);

    // Relative path against CWD matches canonicalized path.
    let cwd = std::env::current_dir().unwrap();
    let rel = Path::new("crates/ruvi-core/Cargo.toml");
    let abs = cwd.join("crates").join("ruvi-core").join("Cargo.toml");
    assert_eq!(path_hash_hex(rel), path_hash_hex(&abs));
}

#[cfg(unix)]
#[test]
fn path_hash_hex_handles_non_utf8_os_bytes_without_collision() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let dir = tempdir().unwrap();
    let p1 = dir.path().join(OsStr::from_bytes(b"file-\xFF-a"));
    let p2 = dir.path().join(OsStr::from_bytes(b"file-\xFE-a"));
    assert_ne!(path_hash_hex(&p1), path_hash_hex(&p2));
}

#[test]
fn undofile_roundtrip_restores_history_extmarks_local_marks_and_version() {
    let dir = tempdir().unwrap();
    let undo_dir = dir.path().join("undo");
    let target = dir.path().join("doc.txt");

    let mut buf = Buffer::from_text("hello world\n");
    buf.set_mark('a', BufferPoint::new(BufferRow(0), 6));
    let mark_id = buf.extmarks_mut().add(
        NamespaceId(7),
        ByteIdx(6),
        Some(ByteIdx(11)),
        Gravity::Right,
        Gravity::Left,
        Some("Search".into()),
        None,
    );

    // Commit 1: coalesced InsertGroup typing ("!" then "?")
    let gid = buf.next_undo_group_id();
    let tx1 = Transaction::new(
        ChangeSet::single(Edit::new(ByteIdx(5), ByteIdx(5), "!"), buf.rope()).unwrap(),
        Some(CharIdx(5)),
        Some(CharIdx(6)),
        Some(gid),
        TxOrigin::InsertGroup,
    );
    buf.commit(tx1).unwrap();

    let tx2 = Transaction::new(
        ChangeSet::single(Edit::new(ByteIdx(6), ByteIdx(6), "?"), buf.rope()).unwrap(),
        Some(CharIdx(6)),
        Some(CharIdx(7)),
        Some(gid),
        TxOrigin::InsertGroup,
    );
    buf.commit(tx2).unwrap();

    // Commit 2: separate User edit (" world" -> " rust")
    let tx3 = Transaction::new(
        ChangeSet::single(Edit::new(ByteIdx(8), ByteIdx(13), "rust"), buf.rope()).unwrap(),
        Some(CharIdx(8)),
        Some(CharIdx(12)),
        None,
        TxOrigin::User,
    );
    buf.commit(tx3).unwrap();

    // Undo Commit 2 so both undo_stack and redo_stack are populated when saved.
    buf.undo().unwrap().unwrap();
    buf.mark_saved();
    assert_eq!(buf.rope().to_string(), "hello!? world\n");
    assert_eq!(buf.undo_depth(), 1);
    assert_eq!(buf.redo_depth(), 1);

    let saved_undo_path = save_undo_file(&undo_dir, &target, &buf).unwrap();
    assert_eq!(saved_undo_path, undo_file_path(&undo_dir, &target));
    assert!(saved_undo_path.exists());

    // Restore into a fresh buffer loaded from the exact same text.
    let mut restored = Buffer::from_text("hello!? world\n");
    restored.set_mark('a', BufferPoint::new(BufferRow(0), 8));
    let restored_mark_id = restored
        .extmarks_mut()
        .insert(buf.extmarks().get(mark_id).unwrap().clone());

    let res = load_undo_file(&undo_dir, &target, &mut restored).unwrap();
    assert_eq!(res, UndoLoadResult::Loaded);
    assert!(!restored.is_dirty());
    assert_eq!(restored.undo_depth(), 1);
    assert_eq!(restored.redo_depth(), 1);

    // Redo restores Commit 2 ("hello!? rust\n") and bumps BufferVersion.
    let v_before_redo = restored.version();
    let redo_out = restored.redo().unwrap().unwrap();
    assert_eq!(redo_out.cursor, Some(CharIdx(12)));
    assert_eq!(restored.rope().to_string(), "hello!? rust\n");
    assert_eq!(restored.version(), v_before_redo.next());
    assert!(restored.is_dirty());

    // Undo Commit 2 back to "hello!? world\n"
    restored.undo().unwrap().unwrap();
    assert_eq!(restored.rope().to_string(), "hello!? world\n");
    assert!(!restored.is_dirty());

    // Undo coalesced InsertGroup back to "hello world\n", restoring extmark & local mark 'a'
    let undo_out = restored.undo().unwrap().unwrap();
    assert_eq!(undo_out.cursor, Some(CharIdx(5)));
    assert_eq!(restored.rope().to_string(), "hello world\n");
    assert_eq!(restored.mark('a'), Some(BufferPoint::new(BufferRow(0), 6)));
    let ext = restored.extmarks().get(restored_mark_id).unwrap();
    assert_eq!(ext.start, ByteIdx(6));
    assert_eq!(ext.end, Some(ByteIdx(11)));
}

#[test]
fn undofile_returns_not_found_and_refuses_hash_mismatch_without_mutating_buffer() {
    let dir = tempdir().unwrap();
    let undo_dir = dir.path().join("undo");
    let target = dir.path().join("edited.txt");

    let mut clean_buf = Buffer::from_text("original\n");
    assert_eq!(
        load_undo_file(&undo_dir, &target, &mut clean_buf).unwrap(),
        UndoLoadResult::NotFound
    );

    let tx = Transaction::new(
        ChangeSet::single(
            Edit::new(ByteIdx(0), ByteIdx(8), "updated"),
            clean_buf.rope(),
        )
        .unwrap(),
        Some(CharIdx(0)),
        Some(CharIdx(7)),
        None,
        TxOrigin::User,
    );
    clean_buf.commit(tx).unwrap();
    clean_buf.mark_saved();
    save_undo_file(&undo_dir, &target, &clean_buf).unwrap();

    // Simulate external modification to disk content before reopening.
    let mut externally_modified = Buffer::from_text("externally modified\n");
    let tx_other = Transaction::new(
        ChangeSet::single(
            Edit::new(ByteIdx(0), ByteIdx(0), "// "),
            externally_modified.rope(),
        )
        .unwrap(),
        None,
        None,
        None,
        TxOrigin::User,
    );
    externally_modified.commit(tx_other).unwrap();
    let version_before = externally_modified.version();
    let undo_depth_before = externally_modified.undo_depth();
    let text_before = externally_modified.rope().to_string();

    let res = load_undo_file(&undo_dir, &target, &mut externally_modified).unwrap();
    assert_eq!(res, UndoLoadResult::HashMismatch);
    assert_eq!(externally_modified.version(), version_before);
    assert_eq!(externally_modified.undo_depth(), undo_depth_before);
    assert_eq!(externally_modified.rope().to_string(), text_before);
}

#[test]
fn undofile_rejects_corrupt_version_and_oversized_headers() {
    let dir = tempdir().unwrap();
    let undo_dir = dir.path().join("undo");
    let target = dir.path().join("corrupt.txt");
    let path = undo_file_path(&undo_dir, &target);
    let mut buf = Buffer::from_text("abc");
    let sha = rope_sha256(buf.rope());

    // 1. Truncated / bad magic
    write_secure_atomic(&path, b"BADMAGIC").unwrap();
    assert!(matches!(
        load_undo_file(&undo_dir, &target, &mut buf),
        Err(PersistenceError::CorruptHeader {
            expected_magic: &UNDOFILE_MAGIC
        })
    ));

    // 2. Unsupported version
    let mut bad_ver = Vec::new();
    bad_ver.extend_from_slice(&UNDOFILE_MAGIC);
    bad_ver.extend_from_slice(&99u32.to_le_bytes());
    bad_ver.extend_from_slice(&sha);
    bad_ver.extend_from_slice(&16u32.to_le_bytes());
    write_secure_atomic(&path, &bad_ver).unwrap();
    assert!(matches!(
        load_undo_file(&undo_dir, &target, &mut buf),
        Err(PersistenceError::UnsupportedVersion(99))
    ));

    // 3. Oversized uncompressed_len (> 64 MiB)
    let mut oversized = Vec::new();
    oversized.extend_from_slice(&UNDOFILE_MAGIC);
    oversized.extend_from_slice(&1u32.to_le_bytes());
    oversized.extend_from_slice(&sha);
    oversized.extend_from_slice(
        &(u32::try_from(MAX_UNDOFILE_UNCOMPRESSED_BYTES).unwrap() + 1).to_le_bytes(),
    );
    write_secure_atomic(&path, &oversized).unwrap();
    assert!(matches!(
        load_undo_file(&undo_dir, &target, &mut buf),
        Err(PersistenceError::PayloadTooLarge { .. })
    ));

    // 4. Corrupt compressed payload with valid header & matching SHA-256
    let mut bad_lz4 = Vec::new();
    bad_lz4.extend_from_slice(&UNDOFILE_MAGIC);
    bad_lz4.extend_from_slice(&1u32.to_le_bytes());
    bad_lz4.extend_from_slice(&sha);
    bad_lz4.extend_from_slice(&32u32.to_le_bytes());
    bad_lz4.extend_from_slice(b"not-valid-lz4-block");
    write_secure_atomic(&path, &bad_lz4).unwrap();
    assert!(matches!(
        load_undo_file(&undo_dir, &target, &mut buf),
        Err(PersistenceError::Compression(_))
    ));
}

#[test]
fn recovery_snapshot_centralized_live_stale_unknown_and_cleanup() {
    let dir = tempdir().unwrap();
    let work_dir = dir.path().join("project");
    let recovery_dir = dir.path().join("recovery");
    fs::create_dir(&work_dir).unwrap();

    let target = work_dir.join("main.rs");
    let mut buf = Buffer::from_text("fn main() {}\n");
    let base_sha = rope_sha256(buf.rope());
    let tx = Transaction::new(
        ChangeSet::single(
            Edit::new(ByteIdx(11), ByteIdx(11), "println!();"),
            buf.rope(),
        )
        .unwrap(),
        None,
        None,
        None,
        TxOrigin::User,
    );
    buf.commit(tx).unwrap();

    let swp_path =
        write_recovery_snapshot(&recovery_dir, &target, &buf, base_sha, CharIdx(15)).unwrap();
    assert_eq!(swp_path, recovery_file_path(&recovery_dir, &target));
    assert!(swp_path.starts_with(&recovery_dir));
    // Never creates `.swp` files inside user's project directory!
    let project_entries: Vec<_> = fs::read_dir(&work_dir).unwrap().collect();
    assert!(project_entries.is_empty());

    let (record, liveness) = read_recovery_snapshot(&recovery_dir, &target)
        .unwrap()
        .expect("snapshot should exist");
    assert_eq!(record.target_path, target);
    assert_eq!(record.pid, std::process::id());
    assert_eq!(record.hostname, current_hostname());
    assert_eq!(record.base_sha256, base_sha);
    assert!(record.modified);
    assert_eq!(record.content, "fn main() {println!();}\n");
    assert_eq!(record.cursor_char, 15);
    assert_eq!(liveness, RecoveryLiveness::LiveProcess(std::process::id()));

    // Remote hostname -> RecoveryLiveness::Unknown
    let remote_target = work_dir.join("remote.rs");
    let remote_record = RecoveryRecord {
        target_path: remote_target.clone(),
        pid: 4242,
        hostname: "other-host.example".to_owned(),
        timestamp_unix_secs: 1_700_000_000,
        base_sha256: [0u8; 32],
        modified: false,
        content: "remote\n".to_owned(),
        cursor_char: 0,
    };
    write_recovery_record(&recovery_dir, &remote_target, &remote_record).unwrap();
    let (_, remote_liveness) = read_recovery_snapshot(&recovery_dir, &remote_target)
        .unwrap()
        .unwrap();
    assert_eq!(remote_liveness, RecoveryLiveness::Unknown);

    // List snapshots returns both entries cleanly.
    let listed = list_recovery_snapshots(&recovery_dir).unwrap();
    assert_eq!(listed.len(), 2);

    // Remove snapshots cleanly (including idempotent removal when absent).
    remove_recovery_snapshot(&recovery_dir, &target).unwrap();
    remove_recovery_snapshot(&recovery_dir, &target).unwrap();
    assert!(
        read_recovery_snapshot(&recovery_dir, &target)
            .unwrap()
            .is_none()
    );
    assert_eq!(list_recovery_snapshots(&recovery_dir).unwrap().len(), 1);
}

#[cfg(unix)]
#[test]
fn recovery_detects_stale_exited_process_pid_on_unix() {
    let dir = tempdir().unwrap();
    let recovery_dir = dir.path().join("recovery");
    let target = dir.path().join("crashed.txt");

    // Spawn the current test binary with `--help` so it exits immediately and yields a real dead PID.
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("--help")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let dead_pid = child.id();
    let status = child.wait_with_output().unwrap().status;
    assert!(status.success());

    let stale_record = RecoveryRecord {
        target_path: target.clone(),
        pid: dead_pid,
        hostname: current_hostname(),
        timestamp_unix_secs: 1_700_000_001,
        base_sha256: [1u8; 32],
        modified: true,
        content: "unsaved work\n".to_owned(),
        cursor_char: 4,
    };
    write_recovery_record(&recovery_dir, &target, &stale_record).unwrap();

    let (loaded, liveness) = read_recovery_snapshot(&recovery_dir, &target)
        .unwrap()
        .unwrap();
    assert_eq!(loaded.pid, dead_pid);
    assert_eq!(liveness, RecoveryLiveness::Stale);
}

#[test]
fn recovery_rejects_corrupt_and_oversized_headers() {
    let dir = tempdir().unwrap();
    let recovery_dir = dir.path().join("recovery");
    let target = dir.path().join("bad.swp.target");
    let swp = recovery_file_path(&recovery_dir, &target);

    write_secure_atomic(&swp, b"BADMAGIC").unwrap();
    assert!(matches!(
        read_recovery_snapshot(&recovery_dir, &target),
        Err(PersistenceError::CorruptHeader {
            expected_magic: &RECOVERY_MAGIC
        })
    ));

    let mut oversized = Vec::new();
    oversized.extend_from_slice(&RECOVERY_MAGIC);
    oversized.extend_from_slice(&1u32.to_le_bytes());
    oversized.extend_from_slice(
        &(u32::try_from(MAX_RECOVERY_UNCOMPRESSED_BYTES).unwrap() + 1).to_le_bytes(),
    );
    write_secure_atomic(&swp, &oversized).unwrap();
    assert!(matches!(
        read_recovery_snapshot(&recovery_dir, &target),
        Err(PersistenceError::PayloadTooLarge { .. })
    ));
}

#[test]
fn state_bin_roundtrip_dedup_and_bounds() {
    let dir = tempdir().unwrap();
    let state_file = dir.path().join("data").join("state.bin");

    // Missing file returns default state cleanly.
    let mut state = PersistentState::load(&state_file).unwrap();
    assert_eq!(state, PersistentState::default());

    // MRU deduplication, move-to-front, and MAX_MRU_FILES cap.
    for i in 0..(MAX_MRU_FILES + 25) {
        state.record_mru(PathBuf::from(format!("/tmp/file_{i:03}.rs")));
    }
    assert_eq!(state.mru_files.len(), MAX_MRU_FILES);
    assert_eq!(
        state.mru_files[0],
        PathBuf::from(format!("/tmp/file_{:03}.rs", MAX_MRU_FILES + 24))
    );
    let promoted = PathBuf::from("/tmp/file_100.rs");
    state.record_mru(promoted.clone());
    assert_eq!(state.mru_files.len(), MAX_MRU_FILES);
    assert_eq!(state.mru_files[0], promoted);
    assert_eq!(
        state.mru_files.iter().filter(|p| *p == &promoted).count(),
        1
    );

    // Command and search histories skip empty strings and consecutive duplicates, and cap lengths.
    state.push_command_history(String::new());
    state.push_command_history("w".to_owned());
    state.push_command_history("w".to_owned());
    assert_eq!(state.command_history, vec!["w".to_owned()]);
    for i in 0..(MAX_CMD_HISTORY + 50) {
        state.push_command_history(format!("cmd_{i}"));
    }
    assert_eq!(state.command_history.len(), MAX_CMD_HISTORY);
    assert_eq!(
        state.command_history.last().unwrap(),
        &format!("cmd_{}", MAX_CMD_HISTORY + 49)
    );

    state.push_search_history(String::new());
    state.push_search_history("foo".to_owned());
    state.push_search_history("foo".to_owned());
    assert_eq!(state.search_history, vec!["foo".to_owned()]);
    for i in 0..(MAX_SEARCH_HISTORY + 50) {
        state.push_search_history(format!("pat_{i}"));
    }
    assert_eq!(state.search_history.len(), MAX_SEARCH_HISTORY);
    assert_eq!(
        state.search_history.last().unwrap(),
        &format!("pat_{}", MAX_SEARCH_HISTORY + 49)
    );

    // Global marks
    state.set_global_mark(
        'A',
        PersistedGlobalMark {
            path: promoted.clone(),
            row: 12,
            byte_col: 4,
        },
    );

    // Last cursor positions bounded by MAX_CURSOR_POSITIONS, preserving MRU paths.
    for p in state.mru_files.clone() {
        state.set_last_cursor(&p, 5, 2);
    }
    for i in 0..(MAX_CURSOR_POSITIONS + 50) {
        state.set_last_cursor(&PathBuf::from(format!("/non_mru/cursor_{i:04}.rs")), i, 1);
    }
    assert_eq!(state.last_cursors.len(), MAX_CURSOR_POSITIONS);
    // MRU entry remains preserved while non-MRU entries were evicted first.
    let mru_pos = state.last_cursor(&promoted).unwrap();
    assert_eq!(mru_pos.row, 5);
    assert_eq!(mru_pos.byte_col, 2);

    // Atomic save & reload round-trip
    state.save(&state_file).unwrap();
    let loaded = PersistentState::load(&state_file).unwrap();
    assert_eq!(loaded, state);

    // Corrupt / oversized state.bin rejection
    let mut bad = Vec::new();
    bad.extend_from_slice(&STATE_MAGIC);
    bad.extend_from_slice(&1u32.to_le_bytes());
    bad.extend_from_slice(
        &(u32::try_from(MAX_STATE_UNCOMPRESSED_BYTES).unwrap() + 1).to_le_bytes(),
    );
    write_secure_atomic(&state_file, &bad).unwrap();
    assert!(matches!(
        PersistentState::load(&state_file),
        Err(PersistenceError::PayloadTooLarge { .. })
    ));
}

#[cfg(unix)]
#[test]
fn unix_permissions_enforce_0700_dirs_and_0600_files() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempdir().unwrap();
    let nested_dir = dir.path().join("private_root").join("nested");
    ensure_secure_dir(&nested_dir).unwrap();
    let dir_mode = fs::metadata(&nested_dir).unwrap().permissions().mode() & 0o777;
    assert_eq!(dir_mode, 0o700);

    // Even if dir existed with permissive mode 0o755, ensure_secure_dir tightens it to 0o700.
    fs::set_permissions(&nested_dir, fs::Permissions::from_mode(0o755)).unwrap();
    ensure_secure_dir(&nested_dir).unwrap();
    assert_eq!(
        fs::metadata(&nested_dir).unwrap().permissions().mode() & 0o777,
        0o700
    );

    let undo_dir = dir.path().join("undo");
    let recovery_dir = dir.path().join("recovery");
    let state_dir = dir.path().join("state_dir");
    let state_file = state_dir.join("state.bin");
    let target = dir.path().join("secret.txt");

    let buf = Buffer::from_text("secret\n");
    let undo_path = save_undo_file(&undo_dir, &target, &buf).unwrap();
    let swp_path = write_recovery_snapshot(
        &recovery_dir,
        &target,
        &buf,
        rope_sha256(buf.rope()),
        CharIdx(0),
    )
    .unwrap();
    PersistentState::default().save(&state_file).unwrap();

    for secure_dir in [&undo_dir, &recovery_dir, &state_dir] {
        assert_eq!(
            fs::metadata(secure_dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
    }
    for secure_file in [&undo_path, &swp_path, &state_file] {
        assert_eq!(
            fs::metadata(secure_file).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}
