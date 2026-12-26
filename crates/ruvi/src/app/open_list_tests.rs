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
        let tabs = self.editor.open_tabs_by_use();
        tabs.into_iter().map(|tab| tab.label).collect()
    }

    fn close_tab_of(&mut self, id: BufferId) {
        self.editor.go_to_buffer(id);
        close_tab(
            self.editor.active_tab_id(),
            &mut self.editor,
            &mut self.modal,
        );
    }
}

#[test]
fn the_tab_used_last_comes_first() {
    let mut rig = Rig::new();
    let a = rig.open("a.txt");
    rig.open("b.txt");
    rig.open("c.txt");
    assert_eq!(rig.listed(), ["c.txt", "b.txt", "a.txt"]);
    rig.editor.go_to_buffer(a);
    assert_eq!(rig.listed(), ["a.txt", "c.txt", "b.txt"]);
}

#[test]
fn closing_a_saved_tab_leaves_the_others() {
    let mut rig = Rig::new();
    let a = rig.open("a.txt");
    rig.open("b.txt");
    rig.close_tab_of(a);
    assert_eq!(rig.listed(), ["b.txt"]);
    assert!(rig.modal.save_question().is_none());
}

#[test]
fn closing_an_unsaved_tab_asks_first() {
    let mut rig = Rig::new();
    let a = rig.open("a.txt");
    make_dirty(&mut rig.editor, a);
    rig.open("b.txt");
    rig.close_tab_of(a);
    assert_eq!(rig.modal.save_question().unwrap().closing, Some(a));
    assert_eq!(rig.listed(), ["a.txt", "b.txt"], "nothing is lost yet");
}

#[test]
fn closing_the_only_tab_leaves_an_empty_file() {
    let mut rig = Rig::new();
    let a = rig.open("a.txt");
    rig.close_tab_of(a);
    assert_eq!(rig.listed(), ["[No Name]"]);
}
