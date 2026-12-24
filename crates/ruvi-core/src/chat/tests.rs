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
