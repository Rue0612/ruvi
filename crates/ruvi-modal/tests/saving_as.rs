#![forbid(unsafe_code)]
//! `:saveas` and `:enew`, on real files.

use std::path::PathBuf;

use ruvi_core::editor::{BufferId, EditorState, MemoryClipboard, WindowOptions};
use ruvi_modal::{KeySequence, ModalEngine, ScopeContext};

struct Rig {
    editor: EditorState,
    modal: ModalEngine,
    folder: tempfile::TempDir,
}

impl Rig {
    /// `a.txt` is open, with the text "one".
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.txt"), "one\n").unwrap();
        let clipboard = Box::new(MemoryClipboard::new());
        let mut editor = EditorState::with_options(WindowOptions::default(), clipboard);
        editor.open_file(&folder.path().join("a.txt")).unwrap();
        Self {
            editor,
            modal: ModalEngine::new(),
            folder,
        }
    }

    /// Types `keys`, with `DIR` for the folder, and returns the last error.
    fn keys(&mut self, keys: &str) -> Option<String> {
        let keys = keys.replace("DIR", &self.folder.path().display().to_string());
        let ctx = ScopeContext::new(BufferId(1));
        let mut error = None;
        for &key in KeySequence::parse(&keys).unwrap().as_slice() {
            for action in self.modal.handle_key(key, &ctx) {
                let done = self.modal.execute_action(action, &mut self.editor);
                error = done.err().map(|e| e.to_string()).or(error);
            }
        }
        error
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    fn on_disk(&self, name: &str) -> String {
        std::fs::read_to_string(self.path(name)).unwrap()
    }

    fn open_path(&self) -> Option<&PathBuf> {
        self.editor.active_buffer().path()
    }
}

#[test]
fn saveas_goes_on_in_the_new_file() {
    let mut rig = Rig::new();
    let id = rig.editor.active_buffer_id();
    rig.keys("mAx");
    assert_eq!(rig.keys(":saveas DIR/b.txt<CR>"), None);
    let told = rig.modal.status_message().unwrap();
    assert!(told.ends_with("b.txt\" 1L, 3B written"), "{told}");
    assert_eq!(rig.open_path(), Some(&rig.path("b.txt")));
    assert_eq!(rig.editor.active_buffer_id(), id);
    assert!(!rig.editor.active_buffer().is_dirty());
    // The mark goes with the text, also in the next session.
    let mark = rig.editor.global_mark('A').unwrap();
    assert_eq!(mark.path, Some(rig.path("b.txt")));

    // From here on `:w` writes the new file, and nothing on the disk changed.
    assert_eq!(rig.keys("x:w<CR>"), None);
    assert_eq!(rig.on_disk("b.txt"), "e\n");
    assert_eq!(rig.on_disk("a.txt"), "one\n");
    // The old file opens again, by itself.
    assert_eq!(rig.keys(":e DIR/a.txt<CR>"), None);
    assert_ne!(rig.editor.active_buffer_id(), id);
}

#[test]
fn saveas_replaces_a_file_only_with_a_bang() {
    let mut rig = Rig::new();
    std::fs::write(rig.path("b.txt"), "other\n").unwrap();
    let error = rig.keys("x:saveas DIR/b.txt<CR>");
    assert_eq!(
        error.as_deref(),
        Some("E13: File exists (add ! to override)")
    );
    assert_eq!(rig.on_disk("b.txt"), "other\n");
    assert_eq!(rig.open_path(), Some(&rig.path("a.txt")));
    assert!(rig.editor.active_buffer().is_dirty());

    assert_eq!(rig.keys(":sav! DIR/b.txt<CR>"), None);
    assert_eq!(rig.on_disk("b.txt"), "ne\n");
    assert_eq!(rig.open_path(), Some(&rig.path("b.txt")));
}

#[test]
fn saveas_never_takes_the_file_of_another_buffer() {
    let mut rig = Rig::new();
    std::fs::write(rig.path("b.txt"), "other\n").unwrap();
    rig.keys(":pin<CR>:e DIR/b.txt<CR>:pin<CR>");
    let error = rig.keys(":saveas! DIR/a.txt<CR>");
    assert_eq!(
        error.as_deref(),
        Some("E139: File is loaded in another buffer")
    );
    assert_eq!(rig.on_disk("a.txt"), "one\n");
    assert_eq!(rig.open_path(), Some(&rig.path("b.txt")));
}

#[test]
fn saveas_needs_a_name_and_a_folder_that_exists() {
    let mut rig = Rig::new();
    let error = rig.keys(":saveas<CR>").unwrap();
    assert!(error.contains("E471: Argument required"), "{error}");
    let error = rig.keys(":saveas DIR/no/b.txt<CR>").unwrap();
    assert!(error.contains("E212"), "{error}");
    assert_eq!(rig.open_path(), Some(&rig.path("a.txt")));
}

#[test]
fn saveas_to_its_own_name_saves_it() {
    let mut rig = Rig::new();
    assert_eq!(rig.keys("x:saveas DIR/a.txt<CR>"), None);
    assert_eq!(rig.on_disk("a.txt"), "ne\n");
    assert!(!rig.editor.active_buffer().is_dirty());
}

/// The file may have changed on disk; the copy doesn't touch it.
#[test]
fn saveas_leaves_the_old_file_as_others_wrote_it() {
    let mut rig = Rig::new();
    std::fs::write(rig.path("a.txt"), "theirs\n").unwrap();
    assert_eq!(rig.keys("x:saveas DIR/b.txt<CR>"), None);
    assert_eq!(rig.on_disk("a.txt"), "theirs\n");
    assert_eq!(rig.on_disk("b.txt"), "ne\n");
    assert_eq!(rig.keys("x:w<CR>"), None);
}

#[test]
fn enew_opens_an_empty_tab_and_keeps_the_changes() {
    let mut rig = Rig::new();
    let id = rig.editor.active_buffer_id();
    assert_eq!(rig.keys("x:enew<CR>"), None);
    assert_eq!(rig.open_path(), None);
    assert_eq!(rig.editor.active_buffer().len_bytes(), 0);
    assert_eq!(rig.editor.tab_order().len(), 2);
    // An empty one is enough.
    rig.keys(":ene!<CR>");
    assert_eq!(rig.editor.tab_order().len(), 2);

    assert_eq!(rig.keys(":b#<CR>"), None);
    assert_eq!(rig.editor.active_buffer_id(), id);
    assert!(rig.editor.active_buffer().is_dirty());
}
