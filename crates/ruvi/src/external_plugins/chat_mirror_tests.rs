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

fn find_all_rows(editor: &EditorState, needle: &str) -> BTreeMap<BufferRow, Vec<(usize, usize)>> {
    let mut rows = BTreeMap::new();
    let rope = editor.active_buffer().rope();
    for line_idx in 0..rope.len_lines() {
        let line = rope.line(line_idx).to_string();
        let mut spans = Vec::new();
        let mut pos = 0;
        while let Some(found) = line[pos..].find(needle) {
            spans.push((pos + found, pos + found + needle.len()));
            pos += found + needle.len();
        }
        if !spans.is_empty() {
            rows.insert(BufferRow(line_idx), spans);
        }
    }
    rows
}

fn visible_matches_from(
    full: &BTreeMap<usize, Vec<ChatMatch>>,
    layout: &ruvi_core::chat::ChatLayout,
    top: usize,
    height: u16,
) -> BTreeMap<usize, Vec<ChatMatch>> {
    let end = top
        .saturating_add(usize::from(height))
        .min(layout.rows.len());
    let mut out: BTreeMap<usize, Vec<ChatMatch>> = BTreeMap::new();
    for row in &layout.rows[top.min(layout.rows.len())..end] {
        let ruvi_core::chat::ChatRowKind::Text { start, end, .. } = row.kind else {
            continue;
        };
        if let Some(list) = full.get(&row.block) {
            let entry = out.entry(row.block).or_default();
            for &m in list {
                if m.end > start && m.start < end && !entry.contains(&m) {
                    entry.push(m);
                }
            }
        }
    }
    out.retain(|_, v| !v.is_empty());
    out
}

#[test]
fn viewport_sliced_matches_equal_full_projection_on_visible_rows() {
    use ruvi_core::chat::{ChatLayout, ChatRowKind};
    use ruvi_core::overlays::DialogChoice;

    let mut editor =
        EditorState::with_options(WindowOptions::default(), Box::new(MemoryClipboard::new()));
    let buffer = editor.active_buffer_id();
    let _ = editor.set_scratch(buffer);
    let mut log = ChatLog::default();
    let mut mirror = ChatMirror::new(buffer);
    let delta = log
        .append_batch([
            (1, ChatBlockKind::User, "alpha one\nalpha two"),
            (
                2,
                ChatBlockKind::Agent,
                "alpha wraps across multiple lines with alpha repeated many times alpha end",
            ),
            (3, ChatBlockKind::Question, "alpha title?\nalpha body"),
            (4, ChatBlockKind::Agent, "final alpha line"),
        ])
        .unwrap();
    mirror
        .apply_delta(&mut editor, log.blocks(), delta)
        .unwrap();
    let answers = ["No", "Yes"].map(|label| DialogChoice::new(label, None));
    log.set_answers(3, answers.to_vec()).unwrap();

    editor.set_search_highlights(find_all_rows(&editor, "alpha"), None);
    editor.set_cursor(mirror.char_at(&editor, 1, 39).unwrap());

    let layout = ChatLayout::new(log.blocks(), 24);
    let full = mirror.matches_by_block(&editor);

    // Every single-row and multi-row viewport slice agrees with full projection
    // on all matches intersecting the visible rows, including `current`.
    for height in [1u16, 2, 4, 8] {
        for top in 0..=layout.rows.len() {
            let sliced = mirror.matches_by_block_in_view(&editor, &layout, top, height);
            let expected = visible_matches_from(&full, &layout, top, height);
            for (block, want) in &expected {
                let got = sliced.get(block).expect("visible block present");
                for m in want {
                    assert!(
                        got.contains(m),
                        "missing {m:?} at top={top} height={height}"
                    );
                }
            }
            for (block, got) in &sliced {
                let all = &full[block];
                for m in got {
                    assert!(
                        all.contains(m),
                        "unexpected {m:?} at top={top} height={height}"
                    );
                }
            }
        }
    }

    // Empty viewport and out-of-range top return empty.
    assert!(
        mirror
            .matches_by_block_in_view(&editor, &layout, 0, 0)
            .is_empty()
    );
    assert!(
        mirror
            .matches_by_block_in_view(&editor, &layout, layout.rows.len() + 5, 10)
            .is_empty()
    );

    // Viewport showing only non-text rows (Pad/Gap/Answer/Hint) returns empty.
    let non_text = layout
        .rows
        .iter()
        .position(|r| !matches!(r.kind, ChatRowKind::Text { .. }))
        .unwrap();
    assert!(
        mirror
            .matches_by_block_in_view(&editor, &layout, non_text, 1)
            .is_empty()
    );
}

#[test]
fn viewport_slicing_matches_full_render_at_max_history() {
    use std::collections::BTreeSet;

    use ruvi_core::chat::{ChatLayout, ChatView, MAX_CHAT_BLOCKS};
    use ruvi_core::layout::Rect;
    use ruvi_tui::ui::chat::{ChatFrame, render_chat};
    use ruvi_tui::ui::chat_task::ChatTaskKeys;
    use ruvi_tui::ui::{CellGrid, UiTheme};

    let (width, height) = (80u16, 40u16);
    let area = Rect {
        row: 0,
        col: 0,
        width,
        height,
    };
    let theme = UiTheme::default();
    let marked = BTreeSet::new();
    let tasks = BTreeMap::new();
    let cards = BTreeMap::new();
    let task_keys = ChatTaskKeys::default();

    let mut editor =
        EditorState::with_options(WindowOptions::default(), Box::new(MemoryClipboard::new()));
    let buffer = editor.active_buffer_id();
    let _ = editor.set_scratch(buffer);
    let mut log = ChatLog::default();
    let mut mirror = ChatMirror::new(buffer);
    let entries: Vec<(u64, ChatBlockKind, String)> = (1..=u64::try_from(MAX_CHAT_BLOCKS).unwrap())
        .map(|i| {
            (
                i,
                ChatBlockKind::Agent,
                format!("msg {i}: alpha beta alpha gamma alpha"),
            )
        })
        .collect();
    let delta = log
        .append_batch(entries.iter().map(|(id, k, t)| (*id, *k, t.as_str())))
        .unwrap();
    mirror
        .apply_delta(&mut editor, log.blocks(), delta)
        .unwrap();
    editor.set_search_highlights(find_all_rows(&editor, "alpha"), None);
    let layout = ChatLayout::new(log.blocks(), width);
    let mut view = ChatView::following();
    view.settle(&layout, height);

    let full = mirror.matches_by_block(&editor);
    let sliced = mirror.matches_by_block_in_view(&editor, &layout, view.top, height);
    assert_eq!(full.len(), MAX_CHAT_BLOCKS);
    assert!(sliced.len() <= usize::from(height));

    let mut grid_full = CellGrid::new(width, height);
    let mut grid_sliced = CellGrid::new(width, height);
    let frame_full = ChatFrame {
        blocks: log.blocks(),
        layout: &layout,
        view: &view,
        matches: &full,
        marked: &marked,
        tasks: &tasks,
        task_keys: &task_keys,
        cards: &cards,
    };
    let frame_sliced = ChatFrame {
        matches: &sliced,
        ..frame_full
    };
    render_chat(&mut grid_full, area, &frame_full, &theme);
    render_chat(&mut grid_sliced, area, &frame_sliced, &theme);
    for row in 0..height {
        for col in 0..width {
            let a = grid_full.get(row, col).unwrap();
            let b = grid_sliced.get(row, col).unwrap();
            assert_eq!(
                (
                    grid_full.resolve_grapheme(&a.grapheme),
                    a.fg,
                    a.bg,
                    a.modifiers,
                ),
                (
                    grid_sliced.resolve_grapheme(&b.grapheme),
                    b.fg,
                    b.bg,
                    b.modifiers,
                ),
                "cell ({row}, {col}) mismatch"
            );
        }
    }
}

#[test]
fn cursor_lookup_renders_64k_block_with_dense_matches() {
    use std::collections::BTreeSet;

    use ruvi_core::chat::{ChatLayout, ChatView, MAX_BLOCK_CHARS};
    use ruvi_core::layout::Rect;
    use ruvi_tui::ui::chat::{ChatFrame, render_chat};
    use ruvi_tui::ui::chat_task::ChatTaskKeys;
    use ruvi_tui::ui::{CellGrid, UiTheme};

    let (width, height) = (80u16, 40u16);
    let area = Rect {
        row: 0,
        col: 0,
        width,
        height,
    };
    let theme = UiTheme::default();
    let marked = BTreeSet::new();
    let tasks = BTreeMap::new();
    let cards = BTreeMap::new();
    let task_keys = ChatTaskKeys::default();

    let mut editor =
        EditorState::with_options(WindowOptions::default(), Box::new(MemoryClipboard::new()));
    let buffer = editor.active_buffer_id();
    let _ = editor.set_scratch(buffer);
    let mut log = ChatLog::default();
    let mut mirror = ChatMirror::new(buffer);
    let chunk = "foo bar ";
    let big_text = chunk.repeat(MAX_BLOCK_CHARS / chunk.len());
    let delta = log.append(1, ChatBlockKind::Agent, &big_text).unwrap();
    mirror
        .apply_delta(&mut editor, log.blocks(), delta)
        .unwrap();
    editor.set_search_highlights(find_all_rows(&editor, "foo"), None);
    let layout = ChatLayout::new(log.blocks(), width);
    let mut view = ChatView::following();
    view.settle(&layout, height);
    let matches = mirror.matches_by_block_in_view(&editor, &layout, view.top, height);
    assert_eq!(matches[&0].len(), MAX_BLOCK_CHARS / chunk.len());
    let mut grid = CellGrid::new(width, height);
    let frame = ChatFrame {
        blocks: log.blocks(),
        layout: &layout,
        view: &view,
        matches: &matches,
        marked: &marked,
        tasks: &tasks,
        task_keys: &task_keys,
        cards: &cards,
    };
    render_chat(&mut grid, area, &frame, &theme);
    let foo_col = u16::try_from(grid.row_text(0).find("foo").unwrap()).unwrap();
    assert_eq!(grid.get(0, foo_col).unwrap().bg, theme.search_bg);
}
