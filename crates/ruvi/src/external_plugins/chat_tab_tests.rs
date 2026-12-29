use ruvi_core::editor::{EditorState, MemoryClipboard, WindowOptions};
use ruvi_protocols::plugin::{
    ChatAppendParams, ChatBlock, ChatUpdateParams, ChatWriteParams, TabRef,
};

use super::*;

fn editor_with_chat(chats: &mut ChatTabs) -> (EditorState, TabRef) {
    let mut editor =
        EditorState::with_options(WindowOptions::default(), Box::new(MemoryClipboard::new()));
    let tab = editor.new_tab();
    chats.open(&mut editor, tab, "harness", Some("Chat demo-1"));
    (editor, TabRef(tab.0))
}

fn block(id: u64, kind: wire::ChatBlockKind, text: &str) -> ChatBlock {
    ChatBlock {
        id,
        kind,
        text: text.to_owned(),
    }
}

#[test]
fn the_chat_buffer_is_a_named_scratch_of_the_chat_filetype() {
    let mut chats = ChatTabs::default();
    let (editor, _) = editor_with_chat(&mut chats);
    let buffer = editor.active_buffer_id();
    assert!(editor.is_scratch(buffer));
    assert!(editor.is_view_buffer(buffer));
    assert_eq!(editor.unsaved_name(buffer), Some("Chat demo-1"));
    assert_eq!(editor.active_buffer().filetype(), Some(CHAT_FILETYPE));
    assert!(chats.here(&editor));
}

#[test]
fn only_the_owner_changes_its_chat() {
    let mut chats = ChatTabs::default();
    let (mut editor, tab) = editor_with_chat(&mut chats);
    let blocks = vec![block(1, wire::ChatBlockKind::Agent, "Read")];
    chats
        .append(
            &mut editor,
            "harness",
            ChatAppendParams {
                tab,
                blocks: blocks.clone(),
            },
            &[],
        )
        .unwrap();
    let other = chats.append(&mut editor, "other", ChatAppendParams { tab, blocks }, &[]);
    assert_eq!(other.unwrap_err().code, PERMISSION_DENIED);
    chats
        .write(
            &mut editor,
            "harness",
            &ChatWriteParams {
                tab,
                block: 1,
                text: "ing".into(),
            },
        )
        .unwrap();
    chats
        .update(
            &mut editor,
            "harness",
            &ChatUpdateParams {
                tab,
                block: 1,
                text: "Done".into(),
            },
        )
        .unwrap();
    assert_eq!(chats.tabs[0].log.blocks()[0].text, "Done");
}

#[test]
fn a_bad_block_adds_none_of_the_batch() {
    let mut chats = ChatTabs::default();
    let (mut editor, tab) = editor_with_chat(&mut chats);
    let blocks = vec![
        block(1, wire::ChatBlockKind::User, "hi"),
        block(1, wire::ChatBlockKind::Agent, "dup"),
    ];
    assert!(
        chats
            .append(
                &mut editor,
                "harness",
                ChatAppendParams { tab, blocks },
                &[]
            )
            .is_err()
    );
    assert_eq!(chats.tabs[0].log.blocks(), []);
}

#[test]
fn steps_move_only_in_a_chat_tab() {
    let mut chats = ChatTabs::default();
    let (mut editor, tab) = editor_with_chat(&mut chats);
    let blocks = (1..=3)
        .map(|id| block(id, wire::ChatBlockKind::Agent, "line"))
        .collect();
    chats
        .append(
            &mut editor,
            "harness",
            ChatAppendParams { tab, blocks },
            &[],
        )
        .unwrap();
    assert!(chats.step(&mut editor, ChatStep::First));
    assert!(chats.step(&mut editor, ChatStep::Down));
    assert!(!chats.tabs[0].view.follow);
    let first = editor.tab_order()[0];
    let _ = editor.switch_tab(first);
    assert!(!chats.step(&mut editor, ChatStep::Down));
}

#[test]
fn yy_copies_the_selected_message_line_wise() {
    use ruvi_core::registers::{RegisterKind, RegisterName};

    let mut ui = super::super::host_ui::PluginUi::default();
    let (mut editor, tab) = editor_with_chat(&mut ui.chats);
    let blocks = vec![
        block(1, wire::ChatBlockKind::Agent, "first\nsecond\nthird"),
        block(2, wire::ChatBlockKind::Agent, "last"),
    ];
    ui.chats
        .append(
            &mut editor,
            "harness",
            ChatAppendParams { tab, blocks },
            &[],
        )
        .unwrap();
    assert!(ui.chats.step(&mut editor, ChatStep::First));
    let told = ui.chat_command(super::super::chat_actions::COPY_MESSAGE, &mut editor);
    assert_eq!(told.as_deref(), Some("3 lines yanked"));
    let entry = editor
        .read_register_with(RegisterName::Unnamed, None, None, None)
        .unwrap();
    assert_eq!(entry.text, "first\nsecond\nthird\n");
    assert_eq!(entry.kind, RegisterKind::Linewise);
}

#[test]
fn a_search_in_the_chat_buffer_selects_the_block_it_found() {
    let mut chats = ChatTabs::default();
    let (mut editor, tab) = editor_with_chat(&mut chats);
    let blocks = vec![
        block(1, wire::ChatBlockKind::User, "count words"),
        block(2, wire::ChatBlockKind::Agent, "Reading src/lib.rs"),
        block(3, wire::ChatBlockKind::Agent, "Done"),
    ];
    chats
        .append(
            &mut editor,
            "harness",
            ChatAppendParams { tab, blocks },
            &[],
        )
        .unwrap();
    assert_eq!(editor.cursor().0, 33, "following: on the last block");
    editor.set_cursor(ruvi_core::coords::CharIdx(21));
    assert_eq!(
        chats.selected_text(&mut editor).as_deref(),
        Some("Reading src/lib.rs")
    );
    assert!(chats.step(&mut editor, ChatStep::Up));
    assert_eq!(editor.cursor().0, 0, "the cursor follows j and k");
}

#[test]
fn a_search_keeps_its_place_while_the_agent_writes() {
    use ruvi_core::coords::CharIdx;

    let mut chats = ChatTabs::default();
    let (mut editor, tab) = editor_with_chat(&mut chats);
    let blocks = vec![
        block(1, wire::ChatBlockKind::User, "count words"),
        block(2, wire::ChatBlockKind::Agent, "Reading"),
    ];
    chats
        .append(
            &mut editor,
            "harness",
            ChatAppendParams { tab, blocks },
            &[],
        )
        .unwrap();
    // A search lands on "words", in the first block.
    editor.set_cursor(CharIdx(6));
    chats
        .write(
            &mut editor,
            "harness",
            &ChatWriteParams {
                tab,
                block: 2,
                text: " src/lib.rs".into(),
            },
        )
        .unwrap();
    assert_eq!(editor.cursor(), CharIdx(6), "still on the match");
    assert_eq!(
        chats.selected_text(&mut editor).as_deref(),
        Some("count words")
    );
    assert_eq!(editor.cursor(), CharIdx(6), "yy does not move it");
}

fn stream_and_render(
    chats: &mut ChatTabs,
    editor: &mut EditorState,
    target: (TabRef, u64),
    grid: &mut CellGrid,
    prefix: &str,
    count: usize,
) {
    let theme = UiTheme::default();
    for i in 0..count {
        chats
            .write(
                editor,
                "harness",
                &ChatWriteParams {
                    tab: target.0,
                    block: target.1,
                    text: format!(" {prefix}-{i}"),
                },
            )
            .unwrap();
        chats.render(editor, grid, &theme, false);
    }
}

#[test]
fn streaming_write_and_render_reuse_cached_layout() {
    let mut chats = ChatTabs::default();
    let (mut editor, tab) = editor_with_chat(&mut chats);
    let _ = editor.compute_tab_layout(80, 24);
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(80, 24);

    let initial: Vec<ChatBlock> = (1..=20)
        .map(|id| {
            block(
                id,
                wire::ChatBlockKind::Agent,
                "Initial message with enough text to wrap cleanly.",
            )
        })
        .collect();
    chats
        .append(
            &mut editor,
            "harness",
            ChatAppendParams {
                tab,
                blocks: initial,
            },
            &[],
        )
        .unwrap();

    let rebuilds_after_init = chats.tabs[0].layout_cache.borrow().full_rebuilds;
    assert_eq!(rebuilds_after_init, 1, "one initial build at width 80");

    for _ in 0..5 {
        chats.render(&editor, &mut grid, &theme, false);
    }
    assert_eq!(
        chats.tabs[0].layout_cache.borrow().full_rebuilds,
        rebuilds_after_init,
        "render must reuse cached layout"
    );

    let inc_before = chats.tabs[0].layout_cache.borrow().incremental_updates;
    stream_and_render(&mut chats, &mut editor, (tab, 20), &mut grid, "c", 50);
    {
        let cache = chats.tabs[0].layout_cache.borrow();
        assert_eq!(cache.full_rebuilds, rebuilds_after_init);
        assert_eq!(cache.incremental_updates, inc_before + 50);
        assert_eq!(
            cache.layout,
            ChatLayout::new(chats.tabs[0].log.blocks(), chat_area(&editor).width)
        );
    }

    assert!(chats.step(&mut editor, ChatStep::First));
    assert!(chats.selected_text(&mut editor).is_some());
    assert_eq!(
        chats.tabs[0].layout_cache.borrow().full_rebuilds,
        rebuilds_after_init
    );

    // Resizing triggers exactly one full rebuild, then returns to incremental updates.
    editor.set_last_layout_area(Rect {
        row: 0,
        col: 0,
        width: 50,
        height: 24,
    });
    let mut narrow_grid = CellGrid::new(50, 24);
    chats.render(&editor, &mut narrow_grid, &theme, false);
    assert_eq!(
        chats.tabs[0].layout_cache.borrow().full_rebuilds,
        rebuilds_after_init + 1,
        "width change triggers exactly one rebuild"
    );
    stream_and_render(
        &mut chats,
        &mut editor,
        (tab, 20),
        &mut narrow_grid,
        "n",
        10,
    );
    let cache = chats.tabs[0].layout_cache.borrow();
    assert_eq!(cache.full_rebuilds, rebuilds_after_init + 1);
    assert_eq!(cache.incremental_updates, inc_before + 60);
    assert_eq!(
        cache.layout,
        ChatLayout::new(chats.tabs[0].log.blocks(), chat_area(&editor).width)
    );
}

#[test]
fn streaming_1000_chunks_into_1000_blocks_is_sublinear_and_fast() {
    use std::time::Instant;

    let mut chats = ChatTabs::default();
    let (mut editor, tab) = editor_with_chat(&mut chats);
    let _ = editor.compute_tab_layout(80, 24);
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(80, 24);

    let seed: Vec<ChatBlock> = (1..=1_000)
        .map(|id| {
            block(
                id,
                wire::ChatBlockKind::Agent,
                "Agent message line with several words so wrapping exercises real line breaks across a realistic chat transcript.",
            )
        })
        .collect();
    chats
        .append(
            &mut editor,
            "harness",
            ChatAppendParams { tab, blocks: seed },
            &[],
        )
        .unwrap();
    chats.render(&editor, &mut grid, &theme, false);

    // Measure 1,000 streaming writes + interleaved renders on the incremental path.
    let mut chunk_nanos = Vec::with_capacity(1_000);
    let inc_start = Instant::now();
    for i in 0..1_000u64 {
        let t0 = Instant::now();
        chats
            .write(
                &mut editor,
                "harness",
                &ChatWriteParams {
                    tab,
                    block: 1_000,
                    text: format!(" tok{i}"),
                },
            )
            .unwrap();
        chats.render(&editor, &mut grid, &theme, false);
        chunk_nanos.push(t0.elapsed().as_nanos());
    }
    let inc_total = inc_start.elapsed();
    chunk_nanos.sort_unstable();
    let inc_p50_us = chunk_nanos[chunk_nanos.len() / 2] / 1_000;
    let inc_p99_us = chunk_nanos[(chunk_nanos.len() * 99) / 100] / 1_000;
    let inc_per_chunk_ns = inc_total.as_nanos() / 1_000;

    // Measure the old full-rebuild work per chunk (2x ChatLayout::new + full-string mirror rebuild).
    let width = chat_area(&editor).width;
    let baseline_iters = 20u128;
    let base_start = Instant::now();
    for _ in 0..baseline_iters {
        let blocks = chats.tabs[0].log.blocks();
        let mut full = String::new();
        for b in blocks {
            full.push_str(&b.text);
            full.push_str("\n\n");
        }
        let l1 = ChatLayout::new(blocks, width);
        let l2 = ChatLayout::new(blocks, width);
        std::hint::black_box((full.len(), l1.rows.len(), l2.rows.len()));
    }
    let base_per_chunk_ns = base_start.elapsed().as_nanos() / baseline_iters;
    let speedup = base_per_chunk_ns / inc_per_chunk_ns.max(1);

    eprintln!(
        "chat streaming (1000 chunks into 1000 blocks): incremental total={inc_total:?} \
         mean={}us p50={inc_p50_us}us p99={inc_p99_us}us | baseline mean={}us | speedup={speedup}x",
        inc_per_chunk_ns / 1_000,
        base_per_chunk_ns / 1_000,
    );

    assert_eq!(
        chats.tabs[0].layout_cache.borrow().full_rebuilds,
        1,
        "zero full rebuilds during 1,000 streaming chunks"
    );
    assert!(
        speedup >= 5,
        "expected >=5x speedup over full-rebuild baseline, got {speedup}x \
         (inc={}us/chunk vs base={}us/chunk)",
        inc_per_chunk_ns / 1_000,
        base_per_chunk_ns / 1_000
    );
}

#[test]
fn render_places_hardware_cursor_on_selected_block_and_active_choice() {
    use ruvi_modal::{KeyCode, KeyModifiers, KeyPress, KeymapRegistry};
    use serde_json::json;
    use std::time::Instant;

    let mut chats = ChatTabs::default();
    chats.options.question_delay = Duration::ZERO;
    let (mut editor, tab) = editor_with_chat(&mut chats);
    editor.set_last_layout_area(Rect {
        row: 0,
        col: 0,
        width: 40,
        height: 20,
    });
    let blocks = vec![
        block(1, wire::ChatBlockKind::User, "run tests"),
        block(2, wire::ChatBlockKind::Permission, "pending"),
    ];
    chats
        .append(
            &mut editor,
            "harness",
            ChatAppendParams { tab, blocks },
            &[],
        )
        .unwrap();
    let params = serde_json::from_value(json!({
        "title": "Allow shell?", "message": "cargo test",
        "choices": [
            { "id": "deny", "label": "Deny", "shortcut": "d" },
            { "id": "allow", "label": "Allow once" },
        ],
        "cancelId": "deny", "approveId": "allow", "chat": { "tab": tab.0, "block": 2 },
    }))
    .unwrap();
    chats.ask_in(&mut editor, "harness", &params, card::Reply::new(|_| {}));

    let theme = UiTheme::default();
    let mut grid = CellGrid::new(40, 20);
    // 1. Navigating to block 0 places block cursor on block 0's first text row.
    assert!(chats.step(&mut editor, ChatStep::First));
    chats.render(&editor, &mut grid, &theme, false);
    assert_eq!(
        (grid.cursor_shape(), grid.cursor_pos()),
        (CursorShape::Block, Some((1, 2)))
    );

    // 2. Navigating to block 1 and entering Choosing places cursor on active choice.
    assert!(chats.step(&mut editor, ChatStep::Last));
    let now = Instant::now();
    chats.note_shown(&editor, now);
    let registry = KeymapRegistry::new();
    let key = |code| KeyPress {
        code,
        modifiers: KeyModifiers::NONE,
    };
    assert!(chats.answer_key(key(KeyCode::Enter), &mut editor, &registry, now));
    chats.render(&editor, &mut grid, &theme, false);
    let choice0_pos = grid.cursor_pos().expect("cursor on choice 0");
    assert_eq!(grid.cursor_shape(), CursorShape::Block);

    assert!(chats.answer_key(key(KeyCode::Char('j')), &mut editor, &registry, now));
    chats.render(&editor, &mut grid, &theme, false);
    let choice1_pos = grid.cursor_pos().expect("cursor on choice 1");
    assert_eq!(choice1_pos, (choice0_pos.0 + 1, choice0_pos.1));

    // 3. When input_focused is true, ChatTabs::render leaves the input cursor intact.
    grid.set_cursor(Some((18, 5)), CursorShape::Bar);
    chats.render(&editor, &mut grid, &theme, true);
    assert_eq!(
        (grid.cursor_shape(), grid.cursor_pos()),
        (CursorShape::Bar, Some((18, 5)))
    );
}
