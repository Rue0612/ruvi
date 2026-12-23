use std::collections::BTreeMap;

use ruvi_core::chat::{ChatBlockKind, ChatLog};
use ruvi_core::editor::{MemoryClipboard, WindowOptions};

use super::*;

#[test]
fn the_change_is_the_differing_middle() {
    assert_eq!(changed("ab\n\n", "abc\n\n"), (2, 2, 3));
    assert_eq!(changed("", "hi\n\n"), (0, 0, 4));
    assert_eq!(changed("same", "same"), (4, 4, 4));
    assert_eq!(changed("x é\n", "x è\n"), (2, 4, 4), "on char boundaries");
}

fn chat() -> (EditorState, ChatMirror, ChatLog) {
    let mut editor =
        EditorState::with_options(WindowOptions::default(), Box::new(MemoryClipboard::new()));
    let buffer = editor.active_buffer_id();
    let _ = editor.set_scratch(buffer);
    let mut log = ChatLog::default();
    log.append(1, ChatBlockKind::User, "count words").unwrap();
    log.append(2, ChatBlockKind::Agent, "Reading\nsrc/lib.rs")
        .unwrap();
    let mut mirror = ChatMirror::new(buffer);
    mirror.sync(&mut editor, log.blocks()).unwrap();
    (editor, mirror, log)
}

#[test]
fn the_buffer_holds_each_block_and_a_blank_line() {
    let (mut editor, mut mirror, mut log) = chat();
    let text = |e: &EditorState| e.active_buffer().rope().to_string();
    assert_eq!(text(&editor), "count words\n\nReading\nsrc/lib.rs\n\n");
    log.write(2, " ok").unwrap();
    mirror.sync(&mut editor, log.blocks()).unwrap();
    assert_eq!(text(&editor), "count words\n\nReading\nsrc/lib.rs ok\n\n");
    assert!(!editor.active_buffer().is_dirty());
    assert_eq!(mirror.locate(15), Some((1, 2)));
    assert_eq!(mirror.char_at(1, 8), Some(CharIdx(21)));
}

#[test]
fn search_matches_come_back_as_block_ranges() {
    let (mut editor, mirror, _) = chat();
    let rows = BTreeMap::from([(BufferRow(0), vec![(6, 11)]), (BufferRow(3), vec![(4, 7)])]);
    editor.set_search_highlights(rows, Some((BufferRow(3), 4, 7)));
    let found = mirror.matches_by_block(&editor);
    assert_eq!(found[&0][0].start..found[&0][0].end, 6..11);
    assert!(!found[&0][0].current);
    let lib = found[&1][0];
    assert_eq!((lib.start, lib.end, lib.current), (12, 15, true));
}
