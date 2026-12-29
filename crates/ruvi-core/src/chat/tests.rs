use super::*;

fn log(blocks: &[(ChatBlockKind, &str)]) -> ChatLog {
    let mut log = ChatLog::default();
    for (id, (kind, text)) in (1..).zip(blocks) {
        log.append(id, *kind, text).unwrap();
    }
    log
}

#[test]
fn text_loses_control_characters_but_newlines() {
    let mut chat = ChatLog::default();
    chat.append(1, ChatBlockKind::Agent, "a\x1b[31mb\tc\r\nd\u{7}")
        .unwrap();
    assert_eq!(chat.blocks()[0].text, "a[31mb c\nd");
}

#[test]
fn sanitize_text_normalizes_bare_carriage_returns() {
    assert_eq!(sanitize_text("a\rb\r\nc\r"), "a\nb\nc\n");
}

#[test]
fn write_streams_into_a_block_and_update_replaces_it() {
    let mut chat = log(&[(ChatBlockKind::Agent, "Read")]);
    chat.write(1, "ing").unwrap();
    assert_eq!(chat.blocks()[0].text, "Reading");
    chat.update(1, "Done").unwrap();
    assert_eq!(chat.blocks()[0].text, "Done");
    assert_eq!(chat.write(9, "x"), Err(ChatError::UnknownBlock(9)));
    assert_eq!(
        chat.append(1, ChatBlockKind::Agent, "again"),
        Err(ChatError::DuplicateBlock(1))
    );
}

#[test]
fn oldest_block_goes_past_the_limit() {
    let mut chat = ChatLog::default();
    for id in 0..=u64::try_from(MAX_CHAT_BLOCKS).unwrap() {
        chat.append(id, ChatBlockKind::Notice, "n").unwrap();
    }
    assert_eq!(chat.blocks().len(), MAX_CHAT_BLOCKS);
    assert_eq!(chat.blocks()[0].id, 1);
}

#[test]
fn layout_wraps_at_spaces_pads_panels_and_gaps_blocks() {
    let chat = log(&[
        (ChatBlockKind::User, "one two three"),
        (ChatBlockKind::Agent, "x\n\ny"),
    ]);
    let layout = ChatLayout::new(chat.blocks(), 10);
    // User: pad, "one two", "three", pad; gap; agent: "x", "", "y".
    assert_eq!(layout.starts, vec![0, 5]);
    assert_eq!(layout.ends, vec![4, 8]);
    assert_eq!(layout.rows[4].kind, ChatRowKind::Gap);
    let texts: Vec<&str> = layout.rows[..4]
        .iter()
        .filter_map(|r| match r.kind {
            ChatRowKind::Text { start, end, .. } => Some(&chat.blocks()[0].text[start..end]),
            _ => None,
        })
        .collect();
    assert_eq!(texts, vec!["one two", "three"]);
}

#[test]
fn a_word_wider_than_the_row_is_cut() {
    let chat = log(&[(ChatBlockKind::Agent, "abcdefghij")]);
    let layout = ChatLayout::new(chat.blocks(), 6);
    assert_eq!(layout.rows.len(), 3);
}

/// Three blocks: a short panel, a tall agent answer, a short notice.
fn three() -> (ChatLog, ChatLayout) {
    let chat = log(&[
        (ChatBlockKind::User, "hi"),
        (ChatBlockKind::Agent, "1\n2\n3\n4\n5\n6"),
        (ChatBlockKind::Notice, "end"),
    ]);
    let layout = ChatLayout::new(chat.blocks(), 20);
    (chat, layout)
}

#[test]
fn mixed_skips_short_blocks_and_walks_tall_ones() {
    let (_, layout) = three();
    let mut view = ChatView::default();
    view.settle(&layout, 10);
    let max = ChatView::max_block_rows(10, 0.5);
    view.down(&layout, ChatMove::Mixed, max);
    assert_eq!(view.cursor, layout.starts[1]);
    for _ in 0..5 {
        view.down(&layout, ChatMove::Mixed, max);
    }
    assert_eq!(view.cursor, layout.ends[1] - 1);
    view.down(&layout, ChatMove::Mixed, max);
    assert_eq!(view.selected(&layout), Some(2));
    assert!(view.follow, "on the last block");
    view.up(&layout, ChatMove::Mixed, max);
    assert_eq!(
        view.cursor,
        layout.ends[1] - 1,
        "back into the tall block's end"
    );
}

#[test]
fn block_and_line_moves() {
    let (_, layout) = three();
    let mut view = ChatView::default();
    view.down(&layout, ChatMove::Block, 0);
    view.down(&layout, ChatMove::Block, 0);
    assert_eq!(view.selected(&layout), Some(2));
    view.first(&layout);
    view.down(&layout, ChatMove::Line, 100);
    assert_eq!(view.cursor, 1, "the user panel's text row");
}

#[test]
fn settle_follows_and_keeps_the_block_on_screen() {
    let (_, layout) = three();
    let mut view = ChatView::following();
    view.settle(&layout, 4);
    assert_eq!(view.selected(&layout), Some(2));
    assert_eq!(view.top, layout.rows.len() - 4);
    view.first(&layout);
    view.follow = false;
    view.settle(&layout, 4);
    assert_eq!(view.top, 0);
}

#[test]
fn scroll_keeps_the_cursor_on_screen() {
    let (_, layout) = three();
    let mut view = ChatView::default();
    view.scroll(&layout, 6, 3);
    assert!(view.cursor >= view.top && view.cursor < view.top + 3);
    assert!(layout.block_at(view.cursor).is_some());
}

#[test]
fn blank_lines_around_a_block_are_not_drawn() {
    let chat = log(&[(ChatBlockKind::Agent, "\n\nReading\n")]);
    let layout = ChatLayout::new(chat.blocks(), 20);
    assert_eq!(layout.rows.len(), 1);
    let ChatRowKind::Text { start, end, .. } = layout.rows[0].kind else {
        panic!("a text row");
    };
    assert_eq!(&chat.blocks()[0].text[start..end], "Reading");
}

/// An invisible character takes the columns of its code (decision 0037).
#[test]
fn wrapping_counts_the_codes_of_invisible_characters() {
    let chat = log(&[(ChatBlockKind::Agent, "ab\u{200B}cd")]);
    // "ab<U+200B>cd" is 12 cells; the text has 2 cells before it.
    let layout = ChatLayout::new(chat.blocks(), 12);
    assert_eq!(layout.rows.len(), 2);
}

#[test]
fn warning_is_a_panel_that_reserves_mark_cols() {
    assert!(ChatBlockKind::Warning.is_panel());
    assert_eq!(
        layout_cols::text_col(ChatBlockKind::Warning),
        layout_cols::LEAD_COLS + layout_cols::MARK_COLS
    );
    let chat = log(&[(ChatBlockKind::Warning, "watch out")]);
    let layout = ChatLayout::new(chat.blocks(), 20);
    // Panel pad above, text row, panel pad below.
    assert_eq!(layout.rows.len(), 3);
    assert_eq!(layout.rows[0].kind, ChatRowKind::Pad);
    assert!(matches!(
        layout.rows[1].kind,
        ChatRowKind::Text { first: true, .. }
    ));
    assert_eq!(layout.rows[2].kind, ChatRowKind::Pad);
}

#[test]
fn answer_choices_shrink_gap_before_wrapping_at_narrow_widths() {
    let mut chat = log(&[(ChatBlockKind::Permission, "Run command?")]);
    let short_choices = vec![
        DialogChoice::new("Deny", Some('d')),
        DialogChoice::new("Allow once", Some('y')),
    ];
    chat.set_answers(1, short_choices.clone()).unwrap();
    // max_key = 1, max_label = 10:
    // wide (gap 2) needs room 13 => width 15; compact (gap 1) needs room 12 => width 14.
    assert_eq!(layout_cols::answer_key_gap(&short_choices, 15), 2);
    let compact = ChatLayout::new(chat.blocks(), 14);
    let compact_answers: Vec<_> = compact
        .rows
        .iter()
        .filter(|r| matches!(r.kind, ChatRowKind::Answer { .. }))
        .collect();
    assert_eq!(compact_answers.len(), 2, "fits single-line with 1-cell gap");
    assert_eq!(layout_cols::answer_key_gap(&short_choices, 14), 1);

    // At width 13 (room = 11), "Allow once" wraps across two rows.
    let wrapped = ChatLayout::new(chat.blocks(), 13);
    let allow_rows: Vec<_> = wrapped
        .rows
        .iter()
        .filter_map(|r| match r.kind {
            ChatRowKind::Answer {
                index: 1,
                first,
                start,
                end,
            } => Some((first, &short_choices[1].label[start..end])),
            _ => None,
        })
        .collect();
    assert_eq!(allow_rows, vec![(true, "Allow"), (false, "once")]);

    // 40-char labels wrap cleanly at 20, 30, and 40 columns.
    let long_label = "Allow running this shell command one tim";
    assert_eq!(long_label.len(), 40);
    let long_choices = vec![
        DialogChoice::new("Deny this command and cancel the request", Some('d')),
        DialogChoice::new(long_label, Some('y')),
    ];
    chat.set_answers(1, long_choices.clone()).unwrap();
    for width in [20u16, 30, 40] {
        let layout = ChatLayout::new(chat.blocks(), width);
        for (idx, choice) in long_choices.iter().enumerate() {
            let pieces: Vec<_> = layout
                .rows
                .iter()
                .filter_map(|r| match r.kind {
                    ChatRowKind::Answer {
                        index,
                        first,
                        start,
                        end,
                    } if index == idx => Some((first, &choice.label[start..end])),
                    _ => None,
                })
                .collect();
            assert!(
                pieces.len() >= 2,
                "40-char label should wrap at width {width}"
            );
            assert!(pieces[0].0, "first row marked first");
            assert!(pieces[1..].iter().all(|(f, _)| !f), "continuations !first");
            let joined = pieces.iter().map(|(_, s)| *s).collect::<Vec<_>>().join(" ");
            assert_eq!(joined, choice.label, "width {width} preserves all words");
        }
    }
}

#[test]
fn append_batch_is_atomic_and_returns_exact_deltas() {
    let mut chat = log(&[(ChatBlockKind::User, "one"), (ChatBlockKind::Agent, "two")]);
    let v0 = chat.version();

    assert_eq!(
        chat.append_batch(std::iter::empty::<(u64, ChatBlockKind, &str)>()),
        Ok(ChatDelta::None)
    );
    assert_eq!(chat.version(), v0);

    // Duplicate with existing block rejects the whole batch.
    assert_eq!(
        chat.append_batch([
            (3, ChatBlockKind::Agent, "three"),
            (1, ChatBlockKind::Agent, "dup"),
        ]),
        Err(ChatError::DuplicateBlock(1))
    );
    assert_eq!(chat.blocks().len(), 2);
    assert_eq!(chat.version(), v0);

    // Duplicate within batch rejects the whole batch.
    assert_eq!(
        chat.append_batch([
            (3, ChatBlockKind::Agent, "three"),
            (3, ChatBlockKind::Agent, "dup"),
        ]),
        Err(ChatError::DuplicateBlock(3))
    );
    assert_eq!(chat.blocks().len(), 2);

    // Oversized block rejects the whole batch.
    let too_long = "a".repeat(MAX_BLOCK_CHARS + 1);
    assert_eq!(
        chat.append_batch([
            (3, ChatBlockKind::Agent, "three"),
            (4, ChatBlockKind::Agent, too_long.as_str()),
        ]),
        Err(ChatError::TextTooLong)
    );
    assert_eq!(chat.blocks().len(), 2);
    assert_eq!(chat.version(), v0);

    // Valid batch appends atomically.
    assert_eq!(
        chat.append_batch([
            (3, ChatBlockKind::Tool, "three"),
            (4, ChatBlockKind::Notice, "four"),
        ]),
        Ok(ChatDelta::Appended {
            evicted: 0,
            added: 2
        })
    );
    assert_eq!(chat.blocks().len(), 4);
    assert_eq!(chat.version(), v0 + 1);
}

#[test]
fn incremental_layout_matches_full_rebuild_across_evictions() {
    let mut chat = ChatLog::default();
    let width = 18;
    let mut layout = ChatLayout::new(chat.blocks(), width);
    let kinds = [
        ChatBlockKind::User,
        ChatBlockKind::Agent,
        ChatBlockKind::Tool,
        ChatBlockKind::Notice,
        ChatBlockKind::Review,
    ];
    for id in 0..u64::try_from(MAX_CHAT_BLOCKS + 5).unwrap() {
        let kind = kinds[usize::try_from(id).unwrap() % kinds.len()];
        let text = format!("block {id} é 日本語\u{200B} wrap");
        let delta = chat.append(id, kind, &text).unwrap();
        layout.apply_delta(chat.blocks(), width, delta);
        if id >= u64::try_from(MAX_CHAT_BLOCKS - 2).unwrap() {
            assert_eq!(layout, ChatLayout::new(chat.blocks(), width));
        }
    }

    // Batch append that evicts blocks and reuses an evicted id in the same batch.
    let delta = chat
        .append_batch([
            (10_000, ChatBlockKind::User, "reusing evicted id next"),
            (5, ChatBlockKind::Agent, "\n\nreused id 5\n"),
        ])
        .unwrap();
    assert_eq!(
        delta,
        ChatDelta::Appended {
            evicted: 2,
            added: 2
        }
    );
    layout.apply_delta(chat.blocks(), width, delta);
    assert_eq!(layout, ChatLayout::new(chat.blocks(), width));

    // Batch larger than MAX_CHAT_BLOCKS evicts the entire previous log.
    let huge: Vec<(u64, ChatBlockKind, String)> = (0..MAX_CHAT_BLOCKS + 3)
        .map(|i| {
            let id = 20_000 + u64::try_from(i).unwrap();
            (id, kinds[i % kinds.len()], format!("huge {i}"))
        })
        .collect();
    let delta = chat
        .append_batch(huge.iter().map(|(id, k, t)| (*id, *k, t.as_str())))
        .unwrap();
    assert_eq!(
        delta,
        ChatDelta::Appended {
            evicted: MAX_CHAT_BLOCKS,
            added: MAX_CHAT_BLOCKS,
        }
    );
    layout.apply_delta(chat.blocks(), width, delta);
    assert_eq!(layout, ChatLayout::new(chat.blocks(), width));
}

mod prop_tests {
    use proptest::prelude::*;

    use super::*;

    #[derive(Clone, Debug)]
    enum Op {
        Append(ChatBlockKind, String),
        AppendBatch(Vec<(ChatBlockKind, String)>),
        Write(usize, String),
        Update(usize, String),
        Resize(u16),
    }

    fn arb_kind() -> impl Strategy<Value = ChatBlockKind> {
        prop_oneof![
            Just(ChatBlockKind::User),
            Just(ChatBlockKind::Agent),
            Just(ChatBlockKind::Tool),
            Just(ChatBlockKind::TurnMeta),
            Just(ChatBlockKind::Review),
            Just(ChatBlockKind::ReviewEnded),
            Just(ChatBlockKind::Question),
            Just(ChatBlockKind::Permission),
            Just(ChatBlockKind::Notice),
            Just(ChatBlockKind::Warning),
        ]
    }

    fn arb_text() -> impl Strategy<Value = String> {
        prop_oneof![
            Just(String::new()),
            Just("\n\n".to_owned()),
            Just("\nhello\n".to_owned()),
            Just("ab\u{200B}cd é 日本語 🚀".to_owned()),
            "[a-z \n\t\r]{0,40}",
            "[a-zA-Z0-9 é日本語🚀\u{200B}\n]{0,30}",
        ]
    }

    fn arb_op() -> impl Strategy<Value = Op> {
        prop_oneof![
            (arb_kind(), arb_text()).prop_map(|(k, t)| Op::Append(k, t)),
            prop::collection::vec((arb_kind(), arb_text()), 0..4).prop_map(Op::AppendBatch),
            (0usize..16, arb_text()).prop_map(|(i, t)| Op::Write(i, t)),
            (0usize..16, arb_text()).prop_map(|(i, t)| Op::Update(i, t)),
            (1u16..48).prop_map(Op::Resize),
        ]
    }

    proptest! {
        #[test]
        fn incremental_layout_matches_full_rebuild(
            init_width in 1u16..48,
            ops in prop::collection::vec(arb_op(), 1..40),
        ) {
            let mut chat = ChatLog::default();
            let mut width = init_width;
            let mut layout = ChatLayout::new(chat.blocks(), width);
            let mut next_id = 1u64;

            for op in ops {
                match op {
                    Op::Append(kind, text) => {
                        let id = next_id;
                        next_id += 1;
                        let delta = chat.append(id, kind, &text).unwrap();
                        layout.apply_delta(chat.blocks(), width, delta);
                    }
                    Op::AppendBatch(items) => {
                        let batch: Vec<(u64, ChatBlockKind, String)> = items
                            .into_iter()
                            .map(|(k, t)| {
                                let id = next_id;
                                next_id += 1;
                                (id, k, t)
                            })
                            .collect();
                        let delta = chat
                            .append_batch(batch.iter().map(|(id, k, t)| (*id, *k, t.as_str())))
                            .unwrap();
                        layout.apply_delta(chat.blocks(), width, delta);
                    }
                    Op::Write(target, text) => {
                        if !chat.blocks().is_empty() {
                            let id = chat.blocks()[target % chat.blocks().len()].id;
                            let delta = chat.write(id, &text).unwrap();
                            layout.apply_delta(chat.blocks(), width, delta);
                        }
                    }
                    Op::Update(target, text) => {
                        if !chat.blocks().is_empty() {
                            let id = chat.blocks()[target % chat.blocks().len()].id;
                            let delta = chat.update(id, &text).unwrap();
                            layout.apply_delta(chat.blocks(), width, delta);
                        }
                    }
                    Op::Resize(new_width) => {
                        width = new_width;
                        layout = ChatLayout::new(chat.blocks(), width);
                    }
                }
                prop_assert_eq!(&layout, &ChatLayout::new(chat.blocks(), width));
            }
        }
    }
}
