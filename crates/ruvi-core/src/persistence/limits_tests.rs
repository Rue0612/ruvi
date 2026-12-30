use std::collections::BTreeMap;
use std::fs;

use super::*;
use crate::buffer::{Buffer, UndoEntrySnapshot};
use crate::extmarks::ExtmarkSnapshot;
use crate::persistence::undofile::MAX_UNDOFILE_STRUCTURE_BYTES;
use crate::persistence::{PersistentState, load_undo_file, save_undo_file, undo_file_path};
use crate::tx::TxOrigin;

const LIMITS: Limits = Limits {
    payload: 100,
    structure: 4,
};

#[test]
fn structure_has_a_limit_and_text_does_not_count() {
    let read = |list: &[&str]| {
        let raw = postcard::to_stdvec(list).unwrap();
        from_bytes::<Vec<String>>(&raw, LIMITS.structure)
    };
    // One byte for the length of the list, and one for that of each text.
    let text = "a text far longer than the limit";
    assert_eq!(read(&[text; 3]).unwrap(), [text; 3]);
    assert!(read(&[""; 4]).is_err());
}

#[test]
fn a_file_larger_than_any_saved_one_is_not_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("saved");
    let largest = MAX_HEADER_BYTES + lz4_flex::block::get_maximum_output_size(LIMITS.payload);

    fs::write(&path, vec![0; largest]).unwrap();
    assert_eq!(read_saved(&path, LIMITS).unwrap().len(), largest);
    fs::write(&path, vec![0; largest + 1]).unwrap();
    assert!(matches!(
        read_saved(&path, LIMITS),
        Err(PersistenceError::PayloadTooLarge { .. })
    ));
}

/// A saved file of version 1: `magic`, `extra` and the compressed `raw`.
fn framed(magic: &[u8], extra: &[u8], raw: &[u8]) -> Vec<u8> {
    let len = u32::try_from(raw.len()).unwrap();
    let mut file = magic.to_vec();
    file.extend(1u32.to_le_bytes());
    file.extend(extra);
    file.extend(len.to_le_bytes());
    file.extend(lz4_flex::block::compress(raw));
    file
}

#[test]
fn damaged_files_that_are_all_structure_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("a.txt");
    let mut buffer = Buffer::from_text("abc");
    let sha = crate::persistence::rope_sha256(buffer.rope());

    // An empty path, then many empty undo entries.
    let entries = 1_000_000usize;
    let mut raw = vec![0];
    raw.extend(postcard::to_stdvec(&entries).unwrap());
    raw.resize(raw.len() + entries * 9 + 5, 0);
    let file = framed(&crate::persistence::undofile::UNDOFILE_MAGIC, &sha, &raw);
    fs::write(undo_file_path(dir.path(), &target), file).unwrap();
    assert!(matches!(
        load_undo_file(dir.path(), &target, &mut buffer),
        Err(PersistenceError::Deserialize(_))
    ));

    // Many empty paths, then four empty lists.
    let paths = 2_000_000usize;
    let mut raw = postcard::to_stdvec(&paths).unwrap();
    raw.resize(raw.len() + paths + 4, 0);
    let state = dir.path().join("state.bin");
    let file = framed(&crate::persistence::state::STATE_MAGIC, &[], &raw);
    fs::write(&state, file).unwrap();
    assert!(matches!(
        PersistentState::load(&state),
        Err(PersistenceError::Deserialize(_))
    ));
}

/// A buffer whose history has `count` entries that change nothing.
fn with_entries(count: usize) -> Buffer {
    let mut buffer = Buffer::from_text("abc");
    let entry = UndoEntrySnapshot {
        inverses: Vec::new(),
        extmarks_before: ExtmarkSnapshot::default(),
        marks_before: BTreeMap::new(),
        group_id: None,
        origin: TxOrigin::User,
        cursor_before: None,
        cursor_after: None,
        state_before: 0,
        state_after: 0,
    };
    let mut history = buffer.export_undo_history();
    history.undo_stack = vec![entry; count];
    buffer.restore_undo_history(history).unwrap();
    buffer
}

#[test]
fn an_undo_file_is_written_only_when_it_can_be_read_back() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("a.txt");
    // Close to the limit: an entry like these takes 9 bytes.
    let fits = MAX_UNDOFILE_STRUCTURE_BYTES / 9 - 10;

    save_undo_file(dir.path(), &target, &with_entries(fits)).unwrap();
    let mut reopened = Buffer::from_text("abc");
    load_undo_file(dir.path(), &target, &mut reopened).unwrap();
    assert_eq!(reopened.undo_depth(), fits);

    assert!(matches!(
        save_undo_file(dir.path(), &target, &with_entries(fits + 20)),
        Err(PersistenceError::PayloadTooLarge { .. })
    ));
}
