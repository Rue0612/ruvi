//! The language server's colors in the editor's snapshot.

use std::path::PathBuf;

use crate::coords::{BufferRow, ByteIdx};
use crate::editor::{BufferId, EditorState, MemoryClipboard, WindowOptions};
use crate::highlight::{HighlightGroup, RowHighlights};
use crate::server_colors::ColorSpan;
use crate::tx::{ChangeSet, Edit, Transaction, TxOrigin};

const TEXT: &str = "fn a(x: B) {\n    x;\n}\nlet b = a;\n";

fn editor() -> (EditorState, BufferId) {
    let mut ed =
        EditorState::with_options(WindowOptions::default(), Box::new(MemoryClipboard::new()));
    let id = ed.open_text(TEXT, Some(PathBuf::from("/work/a.txt")));
    ed.set_viewport(40, 10);
    (ed, id)
}

/// Says that the `B` of the first line is a type and the `x` of the second a
/// parameter.
fn answer(ed: &mut EditorState, id: BufferId) -> bool {
    let version = ed.buffer(id).unwrap().version();
    let spans = vec![
        ColorSpan {
            bytes: 8..9,
            group: HighlightGroup::Type,
        },
        ColorSpan {
            bytes: 17..18,
            group: HighlightGroup::Parameter,
        },
    ];
    ed.merge_server_colors(id, version, 0..21, spans)
}

fn row(ed: &EditorState, row: usize) -> Option<RowHighlights> {
    ed.render_snapshot("NORMAL", None, None).windows[0]
        .syntax_highlights
        .get(&BufferRow(row))
        .cloned()
}

#[test]
fn a_closed_fold_keeps_the_colors_of_its_first_line() {
    let (mut ed, id) = editor();
    assert!(answer(&mut ed, id));
    let wanted = Some(vec![(8, 9, HighlightGroup::Type)]);
    assert_eq!(row(&ed, 0), wanted, "open");
    assert!(row(&ed, 1).is_some());

    ed.close_fold_range(0, 2);
    assert_eq!(row(&ed, 0), wanted, "closed");
    assert_eq!(row(&ed, 1), None, "hidden");
}

#[test]
fn an_answer_about_an_older_text_follows_the_edits() {
    let (mut ed, id) = editor();
    let version = ed.buffer(id).unwrap().version();
    let spans = vec![ColorSpan {
        bytes: 8..9,
        group: HighlightGroup::Type,
    }];
    let buf = ed.buffer_mut(id).unwrap();
    let edit = Edit::new(ByteIdx(0), ByteIdx(0), "pub ");
    let changes = ChangeSet::single(edit, buf.rope()).unwrap();
    buf.commit(Transaction::new(changes, None, None, None, TxOrigin::User))
        .unwrap();
    assert!(ed.merge_server_colors(id, version, 0..13, spans));
    assert_eq!(row(&ed, 0), Some(vec![(12, 13, HighlightGroup::Type)]));
    assert!(ed.clear_server_colors(id));
    assert_eq!(row(&ed, 0), None);
}
