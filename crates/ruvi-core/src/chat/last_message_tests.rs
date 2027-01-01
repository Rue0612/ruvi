//! Moving in a last message that is taller than the screen.

use super::*;

const ROWS: u16 = 4;
const LINES: usize = 12;

/// A short message, then a tall one.
fn tall_last() -> ChatLayout {
    let lines = ["line"; LINES].join("\n");
    let chat = log(&[(ChatBlockKind::User, "hi"), (ChatBlockKind::Agent, &lines)]);
    ChatLayout::new(chat.blocks(), 20)
}

fn max() -> usize {
    ChatView::max_block_rows(ROWS, 0.5)
}

/// Following, with the end on the screen.
fn at_end(layout: &ChatLayout) -> ChatView {
    let mut view = ChatView::following();
    view.settle(layout, ROWS);
    assert_eq!(view.top, layout.rows.len() - usize::from(ROWS));
    view
}

#[test]
fn k_walks_up_from_the_end_row_by_row() {
    let layout = tall_last();
    let mut view = at_end(&layout);
    for top in (layout.starts[1]..view.top).rev() {
        view.up(&layout, ChatMove::Mixed, max());
        view.settle(&layout, ROWS);
        assert_eq!(view.top, top);
        assert!(!view.follow);
    }
}

#[test]
fn j_walks_down_row_by_row_and_follows_at_the_end() {
    let layout = tall_last();
    let mut view = ChatView::default();
    let end = layout.rows.len() - usize::from(ROWS);
    let mut before = 0;
    while !view.follow {
        view.down(&layout, ChatMove::Mixed, max(), ROWS);
        view.settle(&layout, ROWS);
        assert!(view.top <= before + 1, "a row was skipped");
        before = view.top;
    }
    assert_eq!(view.top, end);
}

#[test]
fn a_found_row_of_the_last_message_stays_on_the_screen() {
    let layout = tall_last();
    let mut view = at_end(&layout);
    let row = layout.starts[1] + 2;
    view.select_row(&layout, row, ROWS);
    view.settle(&layout, ROWS);
    assert_eq!((view.cursor, view.top), (row, row));
}

#[test]
fn a_short_last_message_is_followed_from_any_row() {
    let chat = log(&[(ChatBlockKind::User, "hi"), (ChatBlockKind::Agent, "1\n2")]);
    let layout = ChatLayout::new(chat.blocks(), 20);
    let mut view = ChatView::default();
    for _ in 0..layout.starts[1] {
        view.down(&layout, ChatMove::Line, 0, ROWS);
        view.settle(&layout, ROWS);
    }
    assert!(view.follow);
    view.down(&layout, ChatMove::Line, 0, ROWS);
    view.settle(&layout, ROWS);
    assert_eq!(view.cursor, layout.rows.len() - 1, "`j` goes on");
    assert!(view.follow);
}

#[test]
fn scrolling_up_from_the_end_keeps_the_message_selected() {
    let layout = tall_last();
    let mut view = at_end(&layout);
    while view.top > layout.starts[1] - 2 {
        view.scroll(&layout, -2, ROWS);
        view.settle(&layout, ROWS);
        assert_eq!(view.selected(&layout), Some(1), "{view:?}");
    }
}

#[test]
fn scrolling_row_by_row_reaches_both_ends() {
    let (_, layout) = three();
    let mut view = ChatView::default();
    let end = layout.rows.len() - 5;
    for top in (1..=end).chain((0..end).rev()) {
        let delta = if top > view.top { 1 } else { -1 };
        view.scroll(&layout, delta, 5);
        view.settle(&layout, 5);
        assert_eq!(view.top, top, "{view:?}");
    }
}
