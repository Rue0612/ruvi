use ruvi_core::coords::ByteIdx;
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};
use tempfile::tempdir;

use super::*;

fn make_dirty(editor: &mut EditorState, id: BufferId) {
    let changes = ChangeSet::single(
        Edit::new(ByteIdx(0), ByteIdx(0), "x"),
        editor.buffer(id).unwrap().rope(),
    )
    .unwrap();
    let tx = Transaction::new(changes, None, None, None, TxOrigin::User);
    editor.commit_buffer(id, tx).unwrap();
}

struct Rig {
    _dir: tempfile::TempDir,
    root: PathBuf,
    editor: EditorState,
    modal: ModalEngine,
}

impl Rig {
    fn new() -> Self {
        let dir = tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for name in ["a.txt", "b.txt", "c.txt"] {
            std::fs::write(root.join(name), "text\n").unwrap();
        }
        Self {
            _dir: dir,
            root,
            editor: EditorState::new(),
            modal: ModalEngine::new(),
        }
    }

    /// Opens `name` in a tab that stays.
    fn open(&mut self, name: &str) -> BufferId {
        let id = self.editor.open_file(&self.root.join(name)).unwrap();
        self.editor.pin(id);
        id
    }

    fn listed(&self) -> Vec<String> {
        entries(&self.editor)
            .iter()
            .map(|entry| match &entry.path {
                Some(path) => path.file_name().unwrap().to_string_lossy().into_owned(),
                None => "[No Name]".to_owned(),
            })
            .collect()
    }
}

#[test]
fn the_file_used_last_comes_first() {
    let mut rig = Rig::new();
    let a = rig.open("a.txt");
    rig.open("b.txt");
    rig.open("c.txt");
    assert_eq!(rig.listed(), ["c.txt", "b.txt", "a.txt"]);
    rig.editor.go_to_buffer(a);
    assert_eq!(rig.listed(), ["a.txt", "c.txt", "b.txt"]);
}

#[test]
fn closing_a_saved_file_takes_its_tab_and_stays_put() {
    let mut rig = Rig::new();
    let a = rig.open("a.txt");
    let b = rig.open("b.txt");
    rig.modal.close_listed_file(a, &mut rig.editor);
    assert_eq!(rig.listed(), ["b.txt"]);
    assert_eq!(rig.editor.tab_count(), 1);
    assert_eq!(rig.editor.active_buffer_id(), b);
    assert!(rig.modal.save_question().is_none());
}

#[test]
fn closing_an_unsaved_file_asks_first() {
    let mut rig = Rig::new();
    let a = rig.open("a.txt");
    make_dirty(&mut rig.editor, a);
    rig.open("b.txt");
    rig.modal.close_listed_file(a, &mut rig.editor);
    assert_eq!(rig.modal.save_question().unwrap().closing, Some(a));
    assert_eq!(rig.listed(), ["a.txt", "b.txt"], "nothing is lost yet");
}

#[test]
fn closing_the_only_file_leaves_an_empty_one() {
    let mut rig = Rig::new();
    let a = rig.open("a.txt");
    rig.modal.close_listed_file(a, &mut rig.editor);
    assert_eq!(rig.listed(), ["[No Name]"]);
}
