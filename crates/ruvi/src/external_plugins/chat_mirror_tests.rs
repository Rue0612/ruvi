use std::collections::BTreeMap;

use ruvi_core::chat::{ChatBlockKind, ChatLog};
use ruvi_core::editor::{MemoryClipboard, WindowOptions};

use super::*;

fn chat() -> (EditorState, ChatMirror, ChatLog) {
    let mut editor =
        EditorState::with_options(WindowOptions::default(), Box::new(MemoryClipboard::new()));
    let buffer = editor.active_buffer_id();
    let _ = editor.set_scratch(buffer);
    let mut log = ChatLog::default();
    let mut mirror = ChatMirror::new(buffer);
    let d1 = log.append(1, ChatBlockKind::User, "count words").unwrap();
    mirror.apply_delta(&mut editor, log.blocks(), d1).unwrap();
    let d2 = log
        .append(2, ChatBlockKind::Agent, "Reading\nsrc/lib.rs")
        .unwrap();
    mirror.apply_delta(&mut editor, log.blocks(), d2).unwrap();
    (editor, mirror, log)
}

#[test]
fn the_buffer_holds_each_block_and_a_blank_line() {
    let (mut editor, mut mirror, mut log) = chat();
    let text = |e: &EditorState| e.active_buffer().rope().to_string();
    assert_eq!(text(&editor), "count words\n\nReading\nsrc/lib.rs\n\n");
    let delta = log.write(2, " ok").unwrap();
    mirror
        .apply_delta(&mut editor, log.blocks(), delta)
        .unwrap();
    assert_eq!(text(&editor), "count words\n\nReading\nsrc/lib.rs ok\n\n");
    assert!(!editor.active_buffer().is_dirty());
    assert_eq!(mirror.locate(15), Some((1, 2)));
    assert_eq!(mirror.char_at(&editor, 1, 8), Some(CharIdx(21)));
}

#[test]
fn search_matches_come_back_as_block_ranges() {
    let (mut editor, mirror, _) = chat();
    let rows = BTreeMap::from([(BufferRow(0), vec![(6, 11)]), (BufferRow(3), vec![(4, 7)])]);
    editor.set_search_highlights(rows, None);
    editor.set_cursor(mirror.char_at(&editor, 1, 12).unwrap());
    let found = mirror.matches_by_block(&editor);
    assert_eq!(found[&0][0].start..found[&0][0].end, 6..11);
    assert!(!found[&0][0].current);
    let lib = found[&1][0];
    assert_eq!((lib.start, lib.end, lib.current), (12, 15, true));
}

fn ref_text_and_starts(blocks: &[ChatBlock]) -> (String, Vec<usize>) {
    let mut text = String::new();
    let mut starts = Vec::with_capacity(blocks.len());
    for block in blocks {
        starts.push(text.len());
        text.push_str(&block.text);
        text.push_str(BLOCK_END);
    }
    (text, starts)
}

fn assert_mirror_matches_reference(
    editor: &mut EditorState,
    mirror: &ChatMirror,
    blocks: &[ChatBlock],
) {
    let (ref_text, ref_starts) = ref_text_and_starts(blocks);
    let actual = editor.buffer(mirror.buffer).unwrap().rope().to_string();
    assert_eq!(actual, ref_text);
    assert!(!editor.buffer(mirror.buffer).unwrap().is_dirty());

    // Check locate and char_at at representative blocks (first, middle, last).
    let mut sample_blocks = Vec::new();
    if !blocks.is_empty() {
        sample_blocks.push(0);
        sample_blocks.push(blocks.len() / 2);
        sample_blocks.push(blocks.len() - 1);
    }
    sample_blocks.dedup();
    for block_idx in sample_blocks {
        let base = ref_starts[block_idx];
        let text = &blocks[block_idx].text;
        for offset in [0, text.len() / 2, text.len()] {
            assert_eq!(mirror.locate(base + offset), Some((block_idx, offset)));
            let byte = (0..=(base + offset))
                .rev()
                .find(|&b| ref_text.is_char_boundary(b))
                .unwrap();
            let expected_char = CharIdx(ref_text[..byte].chars().count());
            assert_eq!(
                mirror.char_at(editor, block_idx, offset),
                Some(expected_char)
            );
        }
    }
}

#[test]
fn delta_mirror_matches_full_rebuild_across_mutations_and_evictions() {
    use ruvi_core::chat::MAX_CHAT_BLOCKS;

    let mut editor =
        EditorState::with_options(WindowOptions::default(), Box::new(MemoryClipboard::new()));
    let buffer = editor.active_buffer_id();
    let _ = editor.set_scratch(buffer);
    let mut log = ChatLog::default();
    let mut mirror = ChatMirror::new(buffer);

    // Empty batch is a no-op.
    let delta = log
        .append_batch(std::iter::empty::<(u64, ChatBlockKind, &str)>())
        .unwrap();
    mirror
        .apply_delta(&mut editor, log.blocks(), delta)
        .unwrap();
    assert_mirror_matches_reference(&mut editor, &mirror, log.blocks());

    // Batch append with multibyte UTF-8 and multiline text.
    let delta = log
        .append_batch([
            (1, ChatBlockKind::User, "héllo 🚀"),
            (2, ChatBlockKind::Agent, "line1\n日本語"),
            (3, ChatBlockKind::Notice, ""),
        ])
        .unwrap();
    mirror
        .apply_delta(&mut editor, log.blocks(), delta)
        .unwrap();
    assert_mirror_matches_reference(&mut editor, &mirror, log.blocks());

    // Stream writes into middle, last, and empty blocks, plus an empty write.
    for (id, chunk) in [(2, " more"), (3, "filled"), (1, "!!"), (2, "")] {
        let delta = log.write(id, chunk).unwrap();
        mirror
            .apply_delta(&mut editor, log.blocks(), delta)
            .unwrap();
        assert_mirror_matches_reference(&mut editor, &mirror, log.blocks());
    }

    // Update blocks (grow, shrink, empty).
    for (id, replacement) in [
        (1, "short"),
        (2, "much longer replacement\nwith é and 日本語"),
        (3, ""),
    ] {
        let delta = log.update(id, replacement).unwrap();
        mirror
            .apply_delta(&mut editor, log.blocks(), delta)
            .unwrap();
        assert_mirror_matches_reference(&mut editor, &mirror, log.blocks());
    }

    // Search matches resolve via Rope::line_to_byte including out-of-range lines.
    let rows = BTreeMap::from([
        (BufferRow(0), vec![(0, 5)]),
        (BufferRow(3), vec![(5, 7)]),
        (BufferRow(999), vec![(0, 1)]),
    ]);
    editor.set_search_highlights(rows, None);
    let last_block = editor.active_buffer().rope().line_to_char(3);
    editor.set_cursor(CharIdx(last_block + 5));
    let found = mirror.matches_by_block(&editor);
    assert_eq!(found[&0].len(), 1);
    assert_eq!(found[&0][0].start..found[&0][0].end, 0..5);
    assert_eq!(found[&1].len(), 1);
    assert!(found[&1][0].current);
    assert!(!found.contains_key(&2));

    // Eviction past MAX_CHAT_BLOCKS (single append + batch append + full-log eviction).
    let fill: Vec<(u64, ChatBlockKind, String)> = (4..=u64::try_from(MAX_CHAT_BLOCKS + 2).unwrap())
        .map(|id| (id, ChatBlockKind::Agent, format!("msg {id} é")))
        .collect();
    let delta = log
        .append_batch(fill.iter().map(|(id, k, t)| (*id, *k, t.as_str())))
        .unwrap();
    mirror
        .apply_delta(&mut editor, log.blocks(), delta)
        .unwrap();
    assert_mirror_matches_reference(&mut editor, &mirror, log.blocks());

    let delta = log
        .append(10_000, ChatBlockKind::User, "evict one")
        .unwrap();
    mirror
        .apply_delta(&mut editor, log.blocks(), delta)
        .unwrap();
    assert_mirror_matches_reference(&mut editor, &mirror, log.blocks());

    let delta = log.write(10_000, " streaming").unwrap();
    mirror
        .apply_delta(&mut editor, log.blocks(), delta)
        .unwrap();
    assert_mirror_matches_reference(&mut editor, &mirror, log.blocks());
}
