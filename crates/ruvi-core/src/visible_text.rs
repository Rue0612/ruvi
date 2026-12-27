//! Text as the screen shows it: a character that would draw nothing, or
//! reorder the text around it, is written as its code (`<U+200B>`), so what
//! you read is what the file holds.

use std::borrow::Cow;
use std::fmt::Write as _;

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// Characters that draw nothing or reorder their neighbors: Unicode's
/// `Default_Ignorable_Code_Point`, the line and paragraph separators and the
/// interlinear annotation marks. Control characters are checked apart.
const INVISIBLE_CHARS: &[(char, char)] = &[
    ('\u{AD}', '\u{AD}'),
    ('\u{34F}', '\u{34F}'),
    ('\u{61C}', '\u{61C}'),
    ('\u{115F}', '\u{1160}'),
    ('\u{17B4}', '\u{17B5}'),
    ('\u{180B}', '\u{180F}'),
    ('\u{200B}', '\u{200F}'),
    ('\u{2028}', '\u{202E}'),
    ('\u{2060}', '\u{206F}'),
    ('\u{3164}', '\u{3164}'),
    ('\u{FE00}', '\u{FE0F}'),
    ('\u{FEFF}', '\u{FEFF}'),
    ('\u{FFA0}', '\u{FFA0}'),
    ('\u{FFF0}', '\u{FFFB}'),
    ('\u{1BCA0}', '\u{1BCA3}'),
    ('\u{1D173}', '\u{1D17A}'),
    ('\u{E0000}', '\u{E0FFF}'),
];

/// Joins two emoji into one.
const ZERO_WIDTH_JOINER: char = '\u{200D}';
/// Asks for the plain drawing of the symbol before it.
const TEXT_STYLE: char = '\u{FE0E}';
/// Asks for the emoji drawing of the symbol before it.
const EMOJI_STYLE: char = '\u{FE0F}';
/// Draws a key around the digit before it, as in `1️⃣`.
const KEYCAP: char = '\u{20E3}';

/// Letters that are also emoji.
const LETTER_EMOJI: &[char] = &['ℹ', 'Ⓜ', '🅰', '🅱', '🅾', '🅿'];

/// Whether `ch` draws nothing, or changes how its neighbors are drawn.
#[must_use]
pub fn is_invisible(ch: char) -> bool {
    ch.is_control()
        || (!ch.is_ascii()
            && INVISIBLE_CHARS
                .iter()
                .any(|&(first, last)| (first..=last).contains(&ch)))
}

/// `grapheme` as the screen shows it: its invisible characters as codes, or
/// all of them when it would take no column. Only what makes an emoji stays.
#[must_use]
pub fn visible_grapheme(grapheme: &str) -> Cow<'_, str> {
    if is_printable_ascii(grapheme) {
        return Cow::Borrowed(grapheme);
    }
    let takes_no_column = grapheme.width() == 0;
    let mut out = String::new();
    let mut escaped = false;
    let mut before = None;
    let mut chars = grapheme.chars().peekable();
    while let Some(ch) = chars.next() {
        let hidden = is_invisible(ch) && !makes_an_emoji(before, ch, chars.peek().copied());
        if hidden || takes_no_column {
            escaped = true;
            let _ = write!(out, "<U+{:04X}>", u32::from(ch));
        } else {
            out.push(ch);
        }
        before = Some(ch);
    }
    if escaped {
        Cow::Owned(out)
    } else {
        Cow::Borrowed(grapheme)
    }
}

/// `text`, one line, cut into rows of at most `cols` columns as the screen
/// shows it, so that none of it is past the edge. A tab may take `tabstop`.
#[must_use]
pub fn cut_text(text: &str, cols: usize, tabstop: usize) -> Vec<String> {
    let mut rows = vec![String::new()];
    let mut used = 0;
    for grapheme in text.graphemes(true) {
        let width = if grapheme == "\t" {
            tabstop.max(1)
        } else {
            visible_grapheme(grapheme).width()
        };
        if used > 0 && used + width > cols {
            rows.push(String::new());
            used = 0;
        }
        if let Some(row) = rows.last_mut() {
            row.push_str(grapheme);
        }
        used += width;
    }
    rows
}

/// `text`, one line, as the screen shows it; a tab becomes a space.
#[must_use]
pub fn visible_text(text: &str) -> Cow<'_, str> {
    if is_printable_ascii(text) {
        return Cow::Borrowed(text);
    }
    let shown = |g| {
        if g == "\t" {
            Cow::Borrowed(" ")
        } else {
            visible_grapheme(g)
        }
    };
    if text.graphemes(true).all(|g| shown(g) == g) {
        return Cow::Borrowed(text);
    }
    Cow::Owned(text.graphemes(true).map(shown).collect())
}

/// Columns `text`, one line, takes as the screen shows it.
#[must_use]
pub fn visible_width(text: &str) -> usize {
    if is_printable_ascii(text) {
        return text.len();
    }
    let shown = text.graphemes(true).map(visible_grapheme);
    shown.map(|g| g.width()).sum()
}

fn is_printable_ascii(text: &str) -> bool {
    text.bytes().all(|b| matches!(b, b' '..=b'~'))
}

/// Whether the invisible `ch` is part of an emoji, between `before` and
/// `after` in its cluster. Next to a letter it never is: there it would make
/// two names that look the same.
fn makes_an_emoji(before: Option<char>, ch: char, after: Option<char>) -> bool {
    let Some(before) = before else {
        return false;
    };
    match ch {
        ZERO_WIDTH_JOINER => {
            is_symbol(before) && after.is_some_and(|c| is_symbol(c) && !is_invisible(c))
        }
        EMOJI_STYLE if before.is_ascii() => after == Some(KEYCAP),
        TEXT_STYLE | EMOJI_STYLE => {
            !is_invisible(before) && (is_symbol(before) || LETTER_EMOJI.contains(&before))
        }
        _ => false,
    }
}

/// Neither ASCII nor part of a word. An emoji style counts as its symbol.
fn is_symbol(ch: char) -> bool {
    !ch.is_ascii() && !ch.is_alphanumeric() && (ch == EMOJI_STYLE || !is_invisible(ch))
}

#[cfg(test)]
#[path = "visible_text_tests.rs"]
mod tests;
