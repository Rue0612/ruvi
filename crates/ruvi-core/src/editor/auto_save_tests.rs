use std::fs;
use std::path::PathBuf;

use super::*;
use crate::coords::ByteIdx;
use crate::tx::{ChangeSet, Edit, TxOrigin};

const BEFORE: &str = "one\ntwo\n";

struct Opened {
    editor: EditorState,
    id: BufferId,
    path: PathBuf,
    _dir: tempfile::TempDir,
}

fn open() -> Opened {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file.txt");
    fs::write(&path, BEFORE).unwrap();
    let mut editor = EditorState::new();
    let id = editor.open_file(&path).unwrap();
    Opened {
        editor,
        id,
        path,
        _dir: dir,
    }
}

impl Opened {
    fn insert(&mut self, text: &str, origin: TxOrigin) {
        let rope = self.editor.active_buffer().rope();
        let edit = Edit::new(ByteIdx(0), ByteIdx(0), text);
        let changes = ChangeSet::single(edit, rope).unwrap();
        let cursor = Some(CharIdx(0));
        let tx = Transaction::new(changes, cursor, cursor, None, origin);
        self.editor.commit_active(tx).unwrap();
    }

    fn save(&mut self) -> Result<(), LeftUnsaved> {
        self.editor.auto_save(self.id)
    }

    fn on_disk(&self) -> String {
        fs::read_to_string(&self.path).unwrap()
    }

    fn is_dirty(&self) -> bool {
        self.editor.active_buffer().is_dirty()
    }
}

#[test]
fn the_users_changes_are_saved() {
    let mut file = open();
    file.insert("mine ", TxOrigin::User);
    file.save().unwrap();
    assert_eq!(file.on_disk(), "mine one\ntwo\n");
    assert!(!file.is_dirty());
}

#[test]
fn a_file_that_changed_on_disk_is_left_as_it_is() {
    let mut file = open();
    file.insert("mine ", TxOrigin::User);
    fs::write(&file.path, "theirs\n").unwrap();
    assert!(matches!(file.save(), Err(LeftUnsaved::ChangedOnDisk)));
    assert_eq!(file.on_disk(), "theirs\n");
    assert!(file.is_dirty());
}

#[test]
fn a_file_is_neither_made_nor_brought_back() {
    let mut file = open();
    file.insert("mine ", TxOrigin::User);
    fs::remove_file(&file.path).unwrap();
    assert!(matches!(file.save(), Err(LeftUnsaved::NotOnDisk)));
    assert!(!file.path.exists());

    let new = file.path.with_file_name("new.txt");
    file.id = file.editor.open_file(&new).unwrap();
    file.insert("mine", TxOrigin::User);
    assert!(matches!(file.save(), Err(LeftUnsaved::NotOnDisk)));
    assert!(!new.exists());
}

#[test]
fn a_read_only_file_is_left_as_it_is() {
    let mut file = open();
    file.insert("mine ", TxOrigin::User);
    let mut permissions = fs::metadata(&file.path).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&file.path, permissions).unwrap();
    assert!(matches!(file.save(), Err(LeftUnsaved::ReadOnly)));

    let mut file = open();
    file.insert("mine ", TxOrigin::User);
    file.editor.buffer_mut(file.id).unwrap().set_readonly(true);
    assert!(matches!(file.save(), Err(LeftUnsaved::ReadOnly)));
    assert_eq!(file.on_disk(), BEFORE);
}

#[cfg(unix)]
#[test]
fn a_link_that_leads_elsewhere_now_is_not_followed() {
    let mut file = open();
    let other = file.path.with_file_name("other.txt");
    let link = file.path.with_file_name("link.txt");
    fs::write(&other, "other\n").unwrap();
    std::os::unix::fs::symlink(&file.path, &link).unwrap();
    let mut editor = EditorState::new();
    file.id = editor.open_file(&link).unwrap();
    file.editor = editor;
    file.insert("mine ", TxOrigin::User);
    fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink(&other, &link).unwrap();
    assert!(matches!(file.save(), Err(LeftUnsaved::ChangedOnDisk)));
    assert_eq!(fs::read_to_string(&other).unwrap(), "other\n");
    assert_eq!(file.on_disk(), BEFORE);
}

#[test]
fn a_change_of_someone_else_waits_for_the_users_own_save() {
    let mut file = open();
    file.insert("plugin ", TxOrigin::External);
    file.insert("mine ", TxOrigin::User);
    assert!(matches!(file.save(), Err(LeftUnsaved::Held)));
    assert_eq!(file.on_disk(), BEFORE);

    file.editor.save_active(None, false).unwrap();
    file.insert("more ", TxOrigin::User);
    file.save().unwrap();
    assert_eq!(file.on_disk(), "more mine plugin one\ntwo\n");
}

#[test]
fn a_change_of_someone_else_that_was_undone_holds_nothing() {
    let mut file = open();
    file.insert("plugin ", TxOrigin::External);
    file.editor.undo_active().unwrap();
    file.insert("mine ", TxOrigin::User);
    file.save().unwrap();
    assert_eq!(file.on_disk(), "mine one\ntwo\n");
}

#[test]
fn undoing_what_was_read_from_the_disk_does_not_write_over_it() {
    let mut file = open();
    file.insert("mine ", TxOrigin::User);
    file.save().unwrap();
    fs::write(&file.path, "theirs\n").unwrap();
    file.editor.reload_same_file(file.id).unwrap();
    file.editor.undo_active().unwrap();
    assert!(matches!(file.save(), Err(LeftUnsaved::Held)));
    assert_eq!(file.on_disk(), "theirs\n");
}

#[test]
fn blanks_go_except_where_the_user_is() {
    let mut file = open();
    let options = file.editor.buffer_mut(file.id).unwrap().options_mut();
    options.trim_trailing_whitespace = true;
    options.insert_final_newline = true;
    file.insert("first \nsecond \n", TxOrigin::User);
    file.editor.set_cursor(CharIdx(2));
    file.save().unwrap();
    assert_eq!(file.on_disk(), "first \nsecond\none\ntwo\n");
    file.editor.save_active(None, false).unwrap();
    assert_eq!(file.on_disk(), "first\nsecond\none\ntwo\n");
}
