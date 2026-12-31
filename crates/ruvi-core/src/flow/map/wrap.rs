//! Word wrapping in display cells, for the explanation inside a box.

use unicode_width::UnicodeWidthStr;

use crate::visible_text::visible_text;
use crate::word_wrap::{WhitespacePolicy, WidthMode, WrapOptions, wrap_line};

/// Display width of `text` in cells, with invisible characters as codes.
#[must_use]
pub fn width(text: &str) -> usize {
    UnicodeWidthStr::width(visible_text(text).as_ref())
}

/// `text` wrapped at `max` cells: words stay whole unless one alone is
/// wider than `max`. A line of the text starts a new one, and an empty line
/// stays between two others. Empty text gives no lines.
#[must_use]
pub fn wrap(text: &str, max: usize) -> Vec<String> {
    let options = WrapOptions {
        width_mode: WidthMode::VisibleText,
        whitespace: WhitespacePolicy::Collapse,
        ..WrapOptions::default()
    };
    let mut lines: Vec<String> = Vec::new();
    for paragraph in text.trim().lines() {
        let wrapped = wrap_line(paragraph, max.max(1), options);
        if !wrapped.is_empty() {
            lines.extend(wrapped);
        } else if lines.last().is_some_and(|line| !line.is_empty()) {
            lines.push(String::new());
        }
    }
    lines
}
