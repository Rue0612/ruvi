use std::fs;
use std::path::PathBuf;

use super::*;
use crate::coords::ByteIdx;
use crate::tx::{ChangeSet, Edit, TxOrigin};

struct Opened {
    editor: EditorState,
    dir: tempfile::TempDir,
}

/// The files `names`, opened in this order, none a preview nor kept.
fn open(names: &str) -> Opened {
    let mut opened = Opened {
        editor: EditorState::new(),
        dir: tempfile::tempdir().unwrap(),
    };
    for name in names.chars() {
        opened.open(name);
    }
    opened
}

impl Opened {
    fn path(&self, name: char) -> PathBuf {
        self.dir.path().join(name.to_string())
    }

    fn open(&mut self, name: char) {
        let path = self.path(name);
        if !path.exists() {
            fs::write(&path, "text\n").unwrap();
        }
        self.editor.open_file(&path).unwrap();
        self.editor.unsaved.preview = None;
    }

    fn type_text(&mut self) {
        let edit = Edit::new(ByteIdx(0), ByteIdx(0), "x");
        let changes = ChangeSet::single(edit, self.editor.active_buffer().rope()).unwrap();
        let tx = Transaction::new(changes, None, None, None, TxOrigin::User);
        self.editor.commit_active(tx).unwrap();
    }

    /// Closes old files, and gives the names of the tabs that are left.
    fn left(&mut self, max: usize) -> String {
        let before = self.editor.tab_count();
        let closed = self.editor.close_old_files(max);
        assert_eq!(closed, self.editor.tab_count() < before);
        let tabs = self.editor.tab_snapshots();
        tabs.into_iter().map(|tab| tab.label).collect()
    }
}

#[test]
fn the_files_used_longest_ago_close_until_the_limit() {
    let mut files = open("abcd");
    files.open('a');
    assert_eq!(files.left(4), "abcd");
    assert_eq!(files.left(2), "ad");
    assert_eq!(files.editor.buffer_ids().count(), 2);
    assert_eq!(files.left(0), "a", "never the current one");
}

#[test]
fn unsaved_changes_never_close_and_others_do_instead() {
    let mut files = open("a");
    files.type_text();
    for name in "bcd".chars() {
        files.open(name);
    }
    assert_eq!(files.left(2), "ad");
    assert_eq!(files.left(1), "ad");
    assert!(files.editor.any_dirty());
}

#[test]
fn a_kept_file_never_closes() {
    let mut files = open("a");
    let kept = files.editor.active_buffer_id();
    files.editor.pin(kept);
    files.open('b');
    files.open('c');
    assert_eq!(files.left(1), "ac");
}

#[test]
fn a_text_that_the_disk_no_longer_has_stays() {
    let mut files = open("abcd");
    fs::remove_file(files.path('a')).unwrap();
    fs::write(files.path('b'), "theirs\n").unwrap();
    assert_eq!(files.left(1), "abd");
}

#[test]
fn files_side_by_side_and_tabs_without_a_file_stay() {
    let mut files = open("ab");
    files.editor.split_active(SplitAxis::Vertical, true);
    files.editor.unsaved.kept.clear();
    files.open('c');
    files.editor.new_tab();
    files.open('d');
    let tabs = files.editor.tab_count();
    files.left(3);
    assert_eq!(files.editor.tab_count(), tabs - 1, "only a closed");
    files.left(1);
    assert!(files.editor.buffer_of_file(&files.path('b')).is_some());
}
