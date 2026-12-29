//! Tests for [`super::TextInput`].

use super::{INPUT_HISTORY_LEN, TextInput};

fn typed(text: &str) -> TextInput {
    let mut input = TextInput::default();
    input.insert(text);
    input
}

/// Editing works on characters, not bytes, so multi-byte text is safe.
#[test]
fn edits_move_by_characters() {
    let mut input = typed("aé🦀");
    input.backspace();
    assert_eq!(input.text(), "aé");
    input.left();
    input.delete();
    assert_eq!(input.text(), "a");
    input.insert("b c");
    input.delete_word();
    assert_eq!(input.text(), "ab ");
    input.insert("x\nyz");
    input.home();
    input.insert(">");
    assert_eq!(input.text(), "ab x\n>yz");
    input.end();
    input.delete_to_line_start();
    assert_eq!(input.text(), "ab x\n");
}

/// Pasted text is cleaned: no tabs, no `\r`, no other control characters.
#[test]
fn insert_cleans_control_characters() {
    assert_eq!(typed("a\tb\r\nc\u{1b}[31m\rd").text(), "a b\nc[31m\nd");
}

/// Submit clears the box; `<Up>`/`<Down>` walk the history and come back to
/// what was being typed; the history is bounded.
#[test]
fn submit_and_history() {
    let mut input = typed("one");
    assert_eq!(input.submit(), "one");
    assert_eq!(input.text(), "");
    input.insert("two");
    let _ = input.submit();
    input.insert("draft");
    input.older();
    assert_eq!(input.text(), "two");
    input.older();
    input.older();
    assert_eq!(input.text(), "one");
    input.newer();
    input.newer();
    assert_eq!(input.text(), "draft");
    for i in 0..=INPUT_HISTORY_LEN {
        input.insert(&i.to_string());
        let _ = input.submit();
    }
    for _ in 0..=INPUT_HISTORY_LEN {
        input.older();
    }
    assert_eq!(input.text(), "1", "the oldest entry was dropped");
}

/// Wrapping counts display columns: a wide character that does not fit
/// moves to the next row, and the cursor follows.
#[test]
fn layout_wraps_by_display_width() {
    let input = typed("ab界c\nd");
    let layout = input.layout(3);
    let rows: Vec<&str> = layout
        .rows
        .iter()
        .map(|r| &input.text()[r.clone()])
        .collect();
    assert_eq!(rows, ["ab", "界c", "d"]);
    assert_eq!(layout.cursor, (2, 1));
    // A full last row puts the cursor on a new row.
    let full = typed("abc");
    assert_eq!(full.layout(3).rows.len(), 2);
    assert_eq!(full.layout(3).cursor, (1, 0));
    // Width 1 still makes progress with a wide character.
    assert_eq!(typed("界界").layout(1).rows.len(), 3);
}

/// An invisible character takes the columns of its code (decision 0037).
#[test]
fn layout_counts_the_codes_of_invisible_characters() {
    let input = typed("a\u{200B}b");
    assert_eq!(input.layout(40).cursor, (0, 10));
}

#[test]
fn a_box_of_one_line_keeps_line_breaks_out_and_has_a_limit() {
    let mut input = TextInput::default();
    input.insert_line("4/0Af\r\nJoh\n", 9);
    assert_eq!(input.text(), "4/0Af Joh");
    input.insert_line("x", 9);
    assert_eq!(input.text(), "4/0Af Joh");
}

#[test]
fn a_text_that_was_taken_is_nowhere_in_the_box() {
    let mut input = TextInput::default();
    input.insert_line("secret", 9);
    assert_eq!(input.take(), "secret");
    input.older();
    assert_eq!(input, TextInput::default());
}

#[test]
fn one_line_follows_the_cursor_and_hides_what_is_not_readable() {
    let mut input = TextInput::default();
    input.insert("abcdef");
    assert_eq!(input.one_line(10, |_| 2), ("ab••••".to_owned(), 6));
    assert_eq!(input.one_line(10, |all| all), ("abcdef".to_owned(), 6));
    assert_eq!(input.one_line(4, |all| all), ("def".to_owned(), 3));
    input.home();
    assert_eq!(input.one_line(4, |_| 0), ("••••••".to_owned(), 0));
    let mut hidden = TextInput::default();
    hidden.insert("a\u{200B}漢");
    let (text, cursor) = hidden.one_line(40, |all| all);
    assert_eq!(
        cursor,
        crate::visible_text::visible_width("a\u{200B}漢"),
        "{text}"
    );
}
