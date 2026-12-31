#![forbid(unsafe_code)]
//! `:b`, `gf`, `gF` and `:reg`, on real files.

use std::path::Path;

use ruvi_core::editor::{BufferId, EditorState, MemoryClipboard, WindowOptions};
use ruvi_modal::{KeySequence, ModalEngine, ScopeContext};

struct Rig {
    editor: EditorState,
    modal: ModalEngine,
    folder: tempfile::TempDir,
}

impl Rig {
    /// Files as `(name, text)`. The first one is open.
    fn new(files: &[(&str, &str)]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        for (name, text) in files {
            let path = folder.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let clipboard = Box::new(MemoryClipboard::new());
        let mut editor = EditorState::with_options(WindowOptions::default(), clipboard);
        editor.open_file(&folder.path().join(files[0].0)).unwrap();
        Self {
            editor,
            modal: ModalEngine::new(),
            folder,
        }
    }

    /// Types `keys` and returns the error of the last action that failed.
    fn keys(&mut self, keys: &str) -> Option<String> {
        let ctx = ScopeContext::new(BufferId(1));
        let mut error = None;
        for &key in KeySequence::parse(keys).unwrap().as_slice() {
            for action in self.modal.handle_key(key, &ctx) {
                let done = self.modal.execute_action(action, &mut self.editor);
                error = done.err().map(|e| e.to_string()).or(error);
            }
        }
        error
    }

    /// The open file and the cursor's line, from 1.
    fn place(&self) -> (String, usize) {
        let path = self.editor.active_buffer().path().unwrap();
        let folder = self.folder.path().canonicalize().unwrap();
        let name = path.strip_prefix(self.folder.path());
        let name = name.or_else(|_| path.strip_prefix(&folder)).unwrap();
        let row = self.editor.cursor_row_byte_col().0;
        (Path::new(name).display().to_string(), row.0 + 1)
    }
}

const LIST: &str = "see code/lib.rs:3:1, or\n(notes.md)\nno such.txt here\ncode\n";

fn project() -> Rig {
    Rig::new(&[
        ("list.txt", LIST),
        ("code/lib.rs", "1\n2\n3\n4\n"),
        ("notes.md", "notes\n"),
        ("code/main.rs", "main\n"),
    ])
}

#[test]
fn gf_opens_the_file_beside_this_one_and_ctrl_o_comes_back() {
    let mut rig = project();
    assert_eq!(rig.keys("gf"), Some("E447: Can't find file \"see\"".into()));
    assert_eq!(rig.keys("wgf"), None);
    assert_eq!(rig.place(), ("code/lib.rs".into(), 1));
    rig.keys("<C-o>");
    assert_eq!(rig.place(), ("list.txt".into(), 1));
    assert_eq!(rig.keys("jgf"), None);
    assert_eq!(rig.place(), ("notes.md".into(), 1));
}

#[test]
fn g_shift_f_goes_to_the_line_too() {
    let mut rig = project();
    rig.keys("wgF");
    assert_eq!(rig.place(), ("code/lib.rs".into(), 3));
    let mut rig = Rig::new(&[("a", "b:99\nb:0\n"), ("b", "1\n2\n")]);
    rig.keys("gF");
    assert_eq!(rig.place(), ("b".into(), 2));
}

#[test]
fn gf_opens_nothing_for_a_name_that_is_no_file() {
    let mut rig = project();
    let error = rig.keys("jjwgf");
    assert_eq!(error, Some("E447: Can't find file \"such.txt\"".into()));
    // A folder is no text to edit.
    let error = rig.keys("jgf");
    assert_eq!(error, Some("E447: Can't find file \"code\"".into()));
    assert_eq!(rig.place().0, "list.txt");
}

#[test]
fn b_goes_to_the_one_open_file_with_that_in_its_name() {
    let mut rig = project();
    rig.keys(":pin<CR>");
    for name in ["code/lib.rs", "code/main.rs"] {
        let path = rig.folder.path().join(name);
        rig.editor.open_file(&path).unwrap();
        // A tab that only shows a file gives its place to the next one.
        rig.keys(":pin<CR>");
    }
    assert_eq!(rig.keys(":b list<CR>"), None);
    assert_eq!(rig.place().0, "list.txt");
    assert_eq!(rig.keys(":b main<CR>"), None);
    assert_eq!(rig.place().0, "code/main.rs");
    assert_eq!(rig.keys(":b#<CR>"), None);
    assert_eq!(rig.place().0, "list.txt");
    // Two names hold it, but only one ends with it.
    assert_eq!(rig.keys(":b b.rs<CR>"), None);
    assert_eq!(rig.place().0, "code/lib.rs");
    let number = rig.editor.active_buffer_id().0;
    rig.keys(":b list<CR>");
    assert_eq!(rig.keys(&format!(":b{number}<CR>")), None);
    assert_eq!(rig.place().0, "code/lib.rs");

    for (typed, error) in [
        (":b .rs<CR>", "E93: More than one match for .rs"),
        // On the disk, but not open.
        (":b notes<CR>", "E94: No matching buffer for notes"),
        (":b 99<CR>", "E86: Buffer 99 does not exist"),
    ] {
        assert_eq!(rig.keys(typed), Some(error.into()));
    }
    assert_eq!(rig.place().0, "code/lib.rs");
}

/// The text of a register may be a password: `:messages` can be read later.
#[test]
fn reg_shows_the_registers_and_keeps_them_out_of_the_history() {
    let mut rig = Rig::new(&[("a", "one\ttwo\nthree\n")]);
    rig.keys("\"ayyj\"byiw:reg ab<CR>");
    assert_eq!(
        rig.modal.status_message(),
        Some("Type Name Content\n  l  \"a   one^Itwo^J\n  c  \"b   three")
    );
    rig.keys(":reg<CR>");
    let all = rig.modal.status_message().unwrap();
    assert!(all.contains("\n  c  \"\"   three\n"), "{all}");
    assert!(!rig.modal.message_history().any(|m| m.contains("three")));
}

/// As in Neovim, where the full path would be pasted into `:e` or a text.
#[test]
fn the_register_of_the_file_name_starts_at_the_working_directory() {
    let here = std::env::current_dir().unwrap();
    let mut rig = Rig::new(&[("a", "")]);
    rig.editor.open_file(&here.join("Cargo.toml")).unwrap();
    rig.keys(":reg %<CR>");
    let shown = rig.modal.status_message().unwrap();
    assert!(shown.ends_with("\"%   Cargo.toml"), "{shown}");
}
