use crate::coords::{BufferRow, ByteIdx, CharIdx};
use crate::editor::EditorState;
use crate::highlight::HighlightGroup;
use crate::tx::{ChangeSet, Edit, Transaction, TxOrigin};

use super::*;

/// Four rows, with the first one colored and a fold over the last three.
fn editor() -> EditorState {
    let mut editor = EditorState::new();
    editor.window_options_mut().foldcolumn = true;
    let id = editor.open_text("title\nfold\none\ntwo", None);
    editor.window_options_mut().foldcolumn = true;
    let look = ViewLook {
        highlights: BTreeMap::from([(BufferRow(0), vec![(0, 5, HighlightGroup::Heading)])]),
        folds: vec![(1, 3)],
    };
    editor.buffer_mut(id).unwrap().set_look(look);
    editor
}

#[test]
fn the_text_is_drawn_with_the_colors_and_folds_it_was_given() {
    let editor = editor();
    let snapshot = editor.render_snapshot("NORMAL", None, None);
    let window = &snapshot.windows[0];
    let title = vec![(0, 5, HighlightGroup::Heading)];
    assert_eq!(window.syntax_highlights[&BufferRow(0)], title);
    assert_eq!(window.fold_markers, BTreeMap::from([(BufferRow(1), false)]));
}

#[test]
fn its_folds_close_and_open_as_those_of_a_file() {
    let mut editor = editor();
    editor.set_cursor(CharIdx(6));
    assert!(editor.fold_close(1));
    assert_eq!(editor.closed_folds(), [(1, 3)]);
    assert!(editor.toggle_fold_starting_at(1));
    assert_eq!(editor.closed_folds(), []);
    editor.fold_close_all();
    assert_eq!(editor.closed_folds(), [(1, 3)]);
}

/// Why: the spans would color other words.
#[test]
fn an_edit_takes_them_away() {
    let mut editor = editor();
    let edit = Edit::new(ByteIdx(0), ByteIdx(0), "a\n");
    let edit = ChangeSet::single(edit, editor.active_buffer().rope()).unwrap();
    let edit = Transaction::new(edit, None, None, None, TxOrigin::User);
    editor.commit_active(edit).unwrap();
    assert_eq!(editor.active_buffer().look(), None);
}
