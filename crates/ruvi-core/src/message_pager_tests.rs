//! Unit tests for the message area layout and paging.

use std::borrow::Cow;

use super::*;

/// Columns that the box takes for itself.
const EDGES: usize = 4;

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
    let layout = MessageLayout::new("\u{1b}[31mred\u{1b}[0m", 20, EDGES, strip_controls);
    assert_eq!(layout.rows(), ["[31mred[0m"]);
    assert_eq!(layout.view(0, 8).prompt, MessagePrompt::None);
}

#[test]
fn crlf_and_trailing_newlines_do_not_add_rows() {
    // Process output often ends in a newline; it must not force a prompt.
    let layout = MessageLayout::new("error: boom\r\n\n", 20, EDGES, keep);
    assert_eq!(layout.rows(), ["error: boom"]);
    assert_eq!(layout.view(0, 8).prompt, MessagePrompt::None);
    let layout = MessageLayout::new("a\r\nb", 20, EDGES, keep);
    assert_eq!(layout.rows(), ["a", "b"]);
}

#[test]
fn empty_lines_inside_a_message_are_kept() {
    let layout = MessageLayout::new("a\n\nb", 20, EDGES, keep);
    assert_eq!(layout.rows(), ["a", "", "b"]);
}

#[test]
fn wide_graphemes_never_split() {
    // Each CJK character is two cells; three cells hold one per row.
    let layout = MessageLayout::new("日本語", 6, 3, keep);
    assert_eq!(layout.rows(), ["日", "本", "語"]);
    // A grapheme wider than the screen still gets a row instead of looping.
    let layout = MessageLayout::new("日", 1, EDGES, keep);
    assert_eq!(layout.rows(), ["日"]);
}

#[test]
fn tiny_screens_keep_the_single_row_behaviour() {
    let layout = MessageLayout::new(&lines(3), 20, EDGES, keep);
    let view = layout.view(0, 1);
    assert_eq!(view.prompt, MessagePrompt::None);
    assert_eq!(view.rows, ["l1"]);
    let layout = MessageLayout::new("abc", 0, EDGES, keep);
    assert_eq!(layout.view(0, 8).prompt, MessagePrompt::None);
}

#[test]
fn a_message_that_leaves_the_last_column_free_stays_on_the_command_row() {
    let layout = MessageLayout::new("nineteen-characters", 20, EDGES, keep);
    assert_eq!(layout.view(0, 8).prompt, MessagePrompt::None);
    let layout = MessageLayout::new("exactly-twenty-chars", 20, EDGES, keep);
    assert_eq!(layout.view(0, 8).prompt, MessagePrompt::HitEnter);
}

#[test]
fn a_long_message_breaks_between_words() {
    // 16 columns hold the text of a box on a screen of 20.
    let layout = MessageLayout::new("cannot write the file: disk is full", 20, EDGES, keep);
    assert_eq!(layout.rows(), ["cannot write the", "file: disk is", "full"]);
}

#[test]
fn a_word_wider_than_the_box_breaks_inside() {
    let layout = MessageLayout::new("see /a/very/long/path/to.rs", 20, EDGES, keep);
    assert_eq!(layout.rows(), ["see", "/a/very/long/pat", "h/to.rs"]);
}

/// The columns of `:ls` and `:registers` stay in line.
#[test]
fn spaces_at_the_start_and_inside_a_line_stay() {
    let layout = MessageLayout::new("  1 %a   \"a.rs\"\n  2      \"b.rs\"", 40, EDGES, keep);
    assert_eq!(layout.rows(), ["  1 %a   \"a.rs\"", "  2      \"b.rs\""]);
    // The spaces before a line's first word are no place to break it.
    let layout = MessageLayout::new("    abcdefghijklmnop", 20, EDGES, keep);
    assert_eq!(layout.rows(), ["    abcdefghijkl", "mnop"]);
}

#[test]
fn a_short_screen_has_no_empty_rows_around_the_message() {
    let layout = MessageLayout::new("a\nb", 20, EDGES, keep);
    assert!(!layout.view(0, 11).airy);
    assert!(layout.view(0, 12).airy);
    // The smallest box: a row of the message and the keys.
    let view = layout.view(0, 2);
    assert_eq!(
        (view.rows, view.prompt),
        (&["a".to_owned()][..], MessagePrompt::More)
    );
}

#[test]
fn a_message_that_just_fits_is_shown_whole() {
    let seven = lines(7);
    let layout = MessageLayout::new(&seven, 20, EDGES, keep);
    assert_eq!(layout.view(0, 8).prompt, MessagePrompt::HitEnter);
    let eight = lines(8);
    let layout = MessageLayout::new(&eight, 20, EDGES, keep);
    assert_eq!(layout.view(0, 8).prompt, MessagePrompt::More);
}

#[test]
fn a_new_message_starts_on_its_first_page() {
    let first = lines(12);
    let layout = MessageLayout::new(&first, 20, EDGES, keep);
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
    let layout = MessageLayout::new(&message, 20, EDGES, keep);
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
    let layout = MessageLayout::new(&message, 20, EDGES, keep);
    let mut pager = MessagePager::default();
    pager.scroll(&message, &layout, 4, PagerScroll::Bottom);
    let view = layout.view(pager.top_for(&message), 14);
    assert_eq!(view.prompt, MessagePrompt::HitEnter);
    assert_eq!(view.rows.last().map(String::as_str), Some("l12"));
}
