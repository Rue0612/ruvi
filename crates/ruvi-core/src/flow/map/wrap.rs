//! Word wrapping in display cells, for the explanation inside a box.

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::visible_text::visible_text;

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
    let mut lines: Vec<String> = Vec::new();
    for paragraph in text.trim().lines() {
        let wrapped = wrap_line(paragraph, max.max(1));
        if !wrapped.is_empty() {
            lines.extend(wrapped);
        } else if lines.last().is_some_and(|line| !line.is_empty()) {
            lines.push(String::new());
        }
    }
    lines
}

fn wrap_line(text: &str, max: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && width(&line) + 1 + width(word) > max {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        for g in word.graphemes(true) {
            if !line.is_empty() && width(&line) + width(g) > max {
                lines.push(std::mem::take(&mut line));
            }
            line.push_str(g);
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}
