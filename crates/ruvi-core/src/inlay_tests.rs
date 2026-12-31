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

#[test]
fn visible_buffer_ranges_only_includes_active_tab_windows() {
    let mut ed =
        EditorState::with_options(WindowOptions::default(), Box::new(MemoryClipboard::new()));
    let text = "line\n".repeat(200);
    let b1 = ed.open_text(&text, Some(PathBuf::from("/work/b1.rs")));
    let b2 = ed.open_text(&text, Some(PathBuf::from("/work/b2.rs")));
    let b3 = ed.open_text(&text, Some(PathBuf::from("/work/b3.rs")));
    ed.set_viewport(40, 10);

    // Tab 1 shows b1 and b2 in two splits; b3 is hidden.
    ed.switch_buffer(b1);
    let _right = ed.split_active(crate::layout::SplitAxis::Vertical, true);
    ed.switch_buffer(b2);
    ed.set_viewport(40, 10);
    ed.set_active_top_visual_row(VisualRow(50));

    // Tab 2 shows b3 (inactive tab).
    let tab1 = ed.active_tab_id();
    let _tab2 = ed.new_tab();
    ed.switch_buffer(b3);
    ed.switch_tab(tab1);

    let visible = ed.visible_buffer_ranges();
    assert_eq!(visible.len(), 2);
    assert!(
        visible
            .iter()
            .any(|(id, r)| *id == b1 && r.start == 0 && r.end <= 20)
    );
    assert!(
        visible
            .iter()
            .any(|(id, r)| *id == b2 && r.start == 50 && r.end <= 70)
    );
    assert!(visible.iter().all(|(id, _)| *id != b3));
}

#[test]
fn merge_inlay_hints_preserves_other_splits_and_rebases_across_edits() {
    let text = "let a = 1;\nlet b = 2;\nlet c = 3;\nlet d = 4;\nlet e = 5;\nlet f = 6;\n";
    let (mut ed, id) = editor(text);
    let v0 = ed.buffer(id).unwrap().version();
    let rope = ed.buffer(id).unwrap().rope().clone();
    let line_byte = |l: usize| rope.line_to_byte(l);

    // Populate hints for lines 0..2.
    assert!(ed.merge_inlay_hints(
        id,
        v0,
        line_byte(0)..line_byte(2),
        vec![hint(line_byte(0) + 5, ": i32")],
    ));
    let gen_after_first = ed.buffer(id).unwrap().inlays().generation();
    assert_eq!(positions(&ed, id), [line_byte(0) + 5]);

    // Populate hints for lines 4..6; hints on line 0 must remain.
    assert!(ed.merge_inlay_hints(
        id,
        v0,
        line_byte(4)..line_byte(6),
        vec![hint(line_byte(4) + 5, ": u64")],
    ));
    assert_eq!(positions(&ed, id), [line_byte(0) + 5, line_byte(4) + 5]);
    let gen_after_second = ed.buffer(id).unwrap().inlays().generation();
    assert_eq!(gen_after_second, gen_after_first + 1);

    // Re-merging identical hints for lines 4..6 must be a no-op (no generation bump).
    assert!(!ed.merge_inlay_hints(
        id,
        v0,
        line_byte(4)..line_byte(6),
        vec![hint(line_byte(4) + 5, ": u64")],
    ));
    assert_eq!(
        ed.buffer(id).unwrap().inlays().generation(),
        gen_after_second
    );

    // Edit line 0, then merge a reply based on v0 for lines 4..6: both range and
    // spans must rebase by +3 bytes while preserving the shifted line 0 hint.
    edit(&mut ed, id, 0, 0, "// ");
    assert!(ed.merge_inlay_hints(
        id,
        v0,
        line_byte(4)..line_byte(6),
        vec![hint(line_byte(5) + 5, ": f64")],
    ));
    assert_eq!(positions(&ed, id), [line_byte(0) + 8, line_byte(5) + 8]);
}
