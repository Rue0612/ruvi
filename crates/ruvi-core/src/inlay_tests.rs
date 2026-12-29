use std::path::PathBuf;

use ropey::Rope;

use crate::coords::{BufferRow, ByteIdx, DisplayCol, VisualRow};
use crate::display_map::InlaySpan;
use crate::editor::{BufferId, EditorState, MemoryClipboard, WindowOptions};
use crate::tx::{ChangeSet, Edit, Transaction, TxOrigin};

fn hint(pos: usize, text: &str) -> InlaySpan {
    InlaySpan {
        pos: ByteIdx(pos),
        text: text.into(),
    }
}

fn editor(text: &str) -> (EditorState, BufferId) {
    let options = WindowOptions::default();
    let mut ed = EditorState::with_options(options, Box::new(MemoryClipboard::new()));
    let id = ed.open_text(text, Some(PathBuf::from("/work/a.rs")));
    ed.set_viewport(40, 10);
    (ed, id)
}

fn set(ed: &mut EditorState, id: BufferId, spans: Vec<InlaySpan>) -> bool {
    let version = ed.buffer(id).unwrap().version();
    ed.set_inlay_hints(id, version, spans)
}

fn edit(ed: &mut EditorState, id: BufferId, start: usize, end: usize, with: &str) {
    let buf = ed.buffer_mut(id).unwrap();
    let edit = Edit::new(ByteIdx(start), ByteIdx(end), with);
    let changes = ChangeSet::single(edit, buf.rope()).unwrap();
    buf.commit(Transaction::new(changes, None, None, None, TxOrigin::User))
        .unwrap();
}

fn positions(ed: &EditorState, id: BufferId) -> Vec<usize> {
    let hints = ed.buffer(id).unwrap().inlays().spans();
    hints.iter().map(|s| s.pos.0).collect()
}

#[test]
fn hints_move_with_typing_and_go_with_the_text_they_were_in() {
    let (mut ed, id) = editor("let x = f(1);\n");
    assert!(set(&mut ed, id, vec![hint(10, "n: "), hint(5, ": i32")]));
    assert_eq!(positions(&ed, id), [5, 10]);
    // Typing where a hint is pushes it after the new text.
    edit(&mut ed, id, 5, 5, "y");
    assert_eq!(positions(&ed, id), [6, 11]);
    edit(&mut ed, id, 8, 13, "");
    assert_eq!(positions(&ed, id), [6]);
    ed.buffer_mut(id).unwrap().undo().unwrap();
    assert_eq!(positions(&ed, id), [6]);
}

#[test]
fn an_answer_for_older_text_lands_on_the_current_one() {
    let (mut ed, id) = editor("a b\n");
    let asked = ed.buffer(id).unwrap().version();
    edit(&mut ed, id, 0, 0, "// ");
    assert!(ed.set_inlay_hints(id, asked, vec![hint(1, ": u8")]));
    assert_eq!(positions(&ed, id), [4]);
}

#[test]
fn the_same_hints_again_change_nothing() {
    let (mut ed, id) = editor("a\n");
    assert!(set(&mut ed, id, vec![hint(1, ": u8")]));
    assert!(!set(&mut ed, id, vec![hint(1, ": u8")]));
    assert!(set(&mut ed, id, Vec::new()));
}

#[test]
fn hints_take_columns_that_the_cursor_and_clicks_skip() {
    let (mut ed, id) = editor("let x = f(1);\n");
    set(&mut ed, id, vec![hint(5, ": i32"), hint(10, "n: ")]);
    let dm = ed.active_window().display_map().clone();
    let rope: Rope = ed.buffer(id).unwrap().rope().clone();
    let col = |byte| dm.buffer_to_visual(BufferRow(0), byte, &rope).col.0;
    assert_eq!(col(4), 4);
    assert_eq!(col(5), 10);
    assert_eq!(col(10), 18);
    // A click on the hint lands on the character after it.
    for vcol in [5, 7, 10] {
        let point = dm.visual_to_buffer(VisualRow(0), DisplayCol(vcol), &rope);
        assert_eq!(point.byte_col, 5, "column {vcol}");
    }
    let row = dm.visual_row(VisualRow(0)).unwrap();
    assert_eq!(row.display_width, 21);
}

#[test]
fn a_hint_at_the_end_of_a_line_stays_after_the_cursor() {
    let (mut ed, id) = editor("foo()\n");
    set(&mut ed, id, vec![hint(5, ": u8")]);
    let dm = ed.active_window().display_map().clone();
    let rope = ed.buffer(id).unwrap().rope().clone();
    assert_eq!(dm.buffer_to_visual(BufferRow(0), 5, &rope).col.0, 5);
    assert_eq!(dm.visual_row(VisualRow(0)).unwrap().display_width, 9);
}

#[test]
fn hints_wrap_with_their_character_and_leave_when_removed() {
    let (mut ed, id) = editor("abcdefgh\n");
    ed.set_viewport(10, 10);
    let rows = |ed: &EditorState| ed.active_window().display_map().visual_line_count();
    let before = rows(&ed);
    set(&mut ed, id, vec![hint(6, "123456")]);
    assert_eq!(rows(&ed), before + 1);
    set(&mut ed, id, Vec::new());
    assert_eq!(rows(&ed), before);
}
