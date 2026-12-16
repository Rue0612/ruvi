//! Unit tests for the message area layout and paging. Screen-for-screen
//! parity with Neovim lives in `tests/message_pager_oracle.rs`.

use std::borrow::Cow;

use super::*;

fn keep(text: &str) -> Cow<'_, str> {
    Cow::Borrowed(text)
}

/// Stand-in for the frontend sanitizer: drops every control character.
fn strip_controls(text: &str) -> Cow<'_, str> {
    Cow::Owned(text.chars().filter(|ch| !ch.is_control()).collect())
}

fn lines(count: usize) -> String {
    (1..=count)
        .map(|n| format!("l{n}"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn layout_measures_sanitized_text() {
    // An escape sequence must not take cells: the frontend strips it before
    // drawing, so the layout has to measure the same text.
    let layout = MessageLayout::new("\u{1b}[31mred\u{1b}[0m", 20, strip_controls);
    assert_eq!(layout.rows(), ["[31mred[0m"]);
    assert_eq!(layout.view(0, 8).prompt, MessagePrompt::None);
}

#[test]
fn crlf_and_trailing_newlines_do_not_add_rows() {
    // Process output often ends in a newline; it must not force a prompt.
    let layout = MessageLayout::new("error: boom\r\n\n", 20, keep);
    assert_eq!(layout.rows(), ["error: boom"]);
    assert_eq!(layout.view(0, 8).prompt, MessagePrompt::None);
    let layout = MessageLayout::new("a\r\nb", 20, keep);
    assert_eq!(layout.rows(), ["a", "b"]);
}

#[test]
fn empty_lines_inside_a_message_are_kept() {
    let layout = MessageLayout::new("a\n\nb", 20, keep);
    assert_eq!(layout.rows(), ["a", "", "b"]);
}

#[test]
fn wide_graphemes_never_split() {
    // Each CJK character is two cells; three cells hold one per row.
    let layout = MessageLayout::new("日本語", 3, keep);
    assert_eq!(layout.rows(), ["日", "本", "語"]);
    // A grapheme wider than the screen still gets a row instead of looping.
    let layout = MessageLayout::new("日", 1, keep);
    assert_eq!(layout.rows(), ["日"]);
}

#[test]
fn tiny_screens_keep_the_single_row_behaviour() {
    let layout = MessageLayout::new(&lines(3), 20, keep);
    let view = layout.view(0, 1);
    assert_eq!(view.prompt, MessagePrompt::None);
    assert_eq!(view.rows, ["l1"]);
    let layout = MessageLayout::new("abc", 0, keep);
    assert_eq!(layout.view(0, 8).prompt, MessagePrompt::None);
}

#[test]
fn prompt_rows_leave_room_for_one_message_row() {
    // At 10 columns the hit-enter prompt wraps over 5 rows; a 3-row screen
    // keeps one message row and cuts the prompt.
    let layout = MessageLayout::new("a\nb", 10, keep);
    let view = layout.view(0, 3);
    assert_eq!(view.prompt, MessagePrompt::HitEnter);
    assert_eq!(view.rows, ["b"]);
    assert_eq!(view.height(), 3);
}

#[test]
fn a_new_message_starts_on_its_first_page() {
    let first = lines(12);
    let layout = MessageLayout::new(&first, 20, keep);
    let mut pager = MessagePager::default();
    pager.scroll(&first, &layout, 8, PagerScroll::LineDown);
    assert_eq!(pager.top_for(&first), 1);
    assert_eq!(pager.top_for("another message"), 0);
    pager.reset();
    assert_eq!(pager.top_for(&first), 0);
}

#[test]
fn scrolling_clamps_to_the_first_and_last_page() {
    let message = lines(12);
    let layout = MessageLayout::new(&message, 20, keep);
    let mut pager = MessagePager::default();
    pager.scroll(&message, &layout, 8, PagerScroll::LineUp);
    assert_eq!(pager.top_for(&message), 0);
    for _ in 0..5 {
        pager.scroll(&message, &layout, 8, PagerScroll::PageDown);
    }
    // 12 rows with 7 per page: the last page starts at row 5.
    assert_eq!(pager.top_for(&message), 5);
    pager.scroll(&message, &layout, 8, PagerScroll::HalfPageUp);
    assert_eq!(pager.top_for(&message), 2);
    pager.scroll(&message, &layout, 8, PagerScroll::Top);
    assert_eq!(pager.top_for(&message), 0);
    pager.scroll(&message, &layout, 8, PagerScroll::HalfPageDown);
    assert_eq!(pager.top_for(&message), 3);
    pager.scroll(&message, &layout, 8, PagerScroll::PageUp);
    assert_eq!(pager.top_for(&message), 0);
}

#[test]
fn a_page_scrolled_before_a_resize_stays_in_bounds() {
    // Scrolled on a short screen, then shown on a taller one: the view must
    // not slice past the message.
    let message = lines(12);
    let layout = MessageLayout::new(&message, 20, keep);
    let mut pager = MessagePager::default();
    pager.scroll(&message, &layout, 4, PagerScroll::Bottom);
    let view = layout.view(pager.top_for(&message), 10);
    assert_eq!(view.prompt, MessagePrompt::HitEnter);
    assert_eq!(view.rows.last().map(String::as_str), Some("l12"));
}
