//! Breakpoints on the lines that keys delete, on the last line too, whether
//! or not a line break ends the file.

use std::path::PathBuf;

use ruvi_core::coords::CharIdx;
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_modal::{KeySequence, ModalEngine, ScopeContext};

/// The rows with a breakpoint after `keys`, from one on `row` of `text`.
fn rows_after(text: &str, row: usize, keys: &str) -> Vec<usize> {
    let mut engine = ModalEngine::new();
    let mut editor = EditorState::new();
    editor.open_text(text, Some(PathBuf::from("/nowhere/f.rs")));
    let start = editor.active_buffer().rope().line_to_char(row);
    editor.set_cursor(CharIdx(start));
    assert!(editor.toggle_breakpoint());
    let ctx = ScopeContext::new(BufferId(1));
    for &key in KeySequence::parse(keys).unwrap().as_slice() {
        for action in engine.handle_key(key, &ctx) {
            engine.execute_action(action, &mut editor).unwrap();
        }
    }
    editor.breakpoints().iter().map(|point| point.row).collect()
}

#[test]
fn a_breakpoint_goes_with_the_line_that_keys_delete() {
    let mut wrong = Vec::new();
    for text in ["a\nb\nc", "a\nb\nc\n"] {
        for (row, keys, expected) in [
            (2, "dd", vec![]),
            (1, "dd", vec![]),
            (1, "Gdd", vec![1]),
            (2, "kdj", vec![]),
            (2, "ggdj", vec![0]),
            (2, "ggdd", vec![1]),
            (2, ":$d<CR>", vec![]),
            (1, ":$d<CR>", vec![1]),
            (2, "ox<Esc>", vec![2]),
            (2, "Ox<Esc>", vec![3]),
            (2, "yyp", vec![2]),
            (2, "x", vec![2]),
        ] {
            let got = rows_after(text, row, keys);
            if got != expected {
                wrong.push(format!("{text:?} {row} {keys}: {got:?}, not {expected:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
