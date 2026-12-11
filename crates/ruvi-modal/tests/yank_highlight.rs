#![forbid(unsafe_code)]
//! Yanks flash the yanked text (`vim.hl.on_yank()`), except inside macros.

use std::collections::BTreeMap;
use std::time::Duration;

use ruvi_core::coords::BufferRow;
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_modal::{KeySequence, ModalEngine, ScopeContext};

fn run(text: &str, keys: &str) -> BTreeMap<BufferRow, Vec<(usize, usize)>> {
    let mut engine = ModalEngine::new();
    let mut editor = EditorState::new();
    editor.open_text(text, None);
    editor.set_viewport(40, 10);
    editor.set_yank_highlight(Some(Duration::from_millis(150)));
    let ctx = ScopeContext::new(BufferId(1));
    for &kp in KeySequence::parse(keys).expect("keys").as_slice() {
        for action in engine.handle_key(kp, &ctx) {
            let _ = engine.execute_action(action, &mut editor);
        }
    }
    let snap = editor.render_snapshot("NORMAL", None, None);
    snap.windows[0].yank_highlights.clone()
}

#[test]
fn yank_word_flashes_the_word() {
    let hl = run("foo bar", "wyiw");
    assert_eq!(hl.get(&BufferRow(0)), Some(&vec![(4, 7)]));
}

#[test]
fn visual_and_linewise_yanks_flash() {
    let hl = run("ab\ncd\nef", "vjy");
    assert_eq!(hl.get(&BufferRow(0)), Some(&vec![(0, 3)]));
    assert_eq!(hl.get(&BufferRow(1)), Some(&vec![(0, 1)]));
    let hl = run("ab\ncd\nef", "yj");
    assert_eq!(hl.len(), 2);
}

#[test]
fn block_yank_flashes_each_row() {
    let hl = run("abcd\nefgh", "l<C-v>jly");
    assert_eq!(hl.get(&BufferRow(0)), Some(&vec![(1, 3)]));
    assert_eq!(hl.get(&BufferRow(1)), Some(&vec![(1, 3)]));
}

#[test]
fn deletes_and_macros_do_not_flash() {
    assert!(run("foo bar", "diw").is_empty());
    // `qqyiwq` flashes once while recording; replaying with `@q` does not.
    let hl = run("foo bar", "qqyiwq0w@q");
    assert_eq!(hl.get(&BufferRow(0)), Some(&vec![(0, 3)]));
}
