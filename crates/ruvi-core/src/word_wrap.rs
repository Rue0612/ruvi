//! Shared grapheme-based single-line word wrapping engine.
//!
//! All plain-text wrapping in Ruvi delegates to [`wrap_line_ranges_into`],
//! which returns zero-copy `(start, end)` byte ranges into a single line
//! without allocating per row. Owned-string callers can use the thin
//! [`wrap_line`] and [`wrap_line_into`] adapters.

use std::borrow::Cow;

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::visible_text::visible_width;

/// How display width of each grapheme cluster is measured.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WidthMode {
    /// Raw Unicode display width (`UnicodeWidthStr::width`).
    #[default]
    Raw,
    /// Visible screen width via [`crate::visible_text::visible_width`]
    /// (tabs count as `<U+0009>` = 8 columns; invisible chars as `<U+XXXX>`).
    Visible,
    /// Visible screen width matching [`crate::visible_text::visible_text`]
    /// (tabs count as 1 space; invisible chars as `<U+XXXX>`).
    VisibleText,
}

/// How whitespace is handled during wrapping.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WhitespacePolicy {
    /// Preserve leading indentation and internal space runs. An empty line
    /// yields one empty row.
    #[default]
    Preserve,
    /// Collapse runs of Unicode whitespace into single ASCII spaces and drop
    /// leading/trailing whitespace. A blank line yields no rows.
    Collapse,
}

/// How trailing spaces before a wrap break are handled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TrailingSpacePolicy {
    /// Strip trailing spaces at the end of wrapped rows.
    #[default]
    Trim,
    /// Keep the trailing space at the end of a wrapped row.
    Retain,
}

/// How words wider than the wrap width are handled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LongWordPolicy {
    /// Break overflowing words at grapheme cluster boundaries.
    #[default]
    BreakGrapheme,
    /// Keep overflowing words intact on their own row.
    KeepWhole,
}

/// Options controlling single-line word wrapping.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WrapOptions {
    /// How grapheme display width is measured.
    pub width_mode: WidthMode,
    /// How leading, trailing, and internal whitespace are treated.
    pub whitespace: WhitespacePolicy,
    /// Whether trailing spaces at wrap breaks are trimmed or retained.
    pub trailing_spaces: TrailingSpacePolicy,
    /// Whether words wider than `max_width` break by grapheme or stay whole.
    pub long_words: LongWordPolicy,
    /// Optional cap on the number of rows emitted for this call.
    pub max_lines: Option<usize>,
}

/// Wraps a single `line` (containing no newlines) into `(start, end)` byte
/// ranges according to `options`.
#[must_use]
pub fn wrap_line_ranges(line: &str, max_width: usize, options: WrapOptions) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    wrap_line_ranges_into(line, max_width, options, 0, &mut out);
    out
}

/// Appends `(offset + start, offset + end)` byte ranges for a single `line`
/// into `out`, stopping early once `options.max_lines` rows have been pushed.
pub fn wrap_line_ranges_into(
    line: &str,
    max_width: usize,
    options: WrapOptions,
    offset: usize,
    out: &mut Vec<(usize, usize)>,
) {
    if options.max_lines == Some(0) {
        return;
    }
    let max_width = max_width.max(1);
    let start_len = out.len();
    let limit = options.max_lines.map(|n| start_len.saturating_add(n));
    let collapse = options.whitespace == WhitespacePolicy::Collapse;

    let (slice, base_offset) = if collapse {
        let trimmed_start = line.len() - line.trim_start().len();
        let trimmed = line[trimmed_start..].trim_end();
        if trimmed.is_empty() {
            return;
        }
        (trimmed, offset + trimmed_start)
    } else {
        if line.is_empty() {
            out.push((offset, offset));
            return;
        }
        (line, offset)
    };

    let mut state = WrapState::new(base_offset, max_width, options, limit);
    state.scan(slice, out);
    if !state.at_limit(out) && (state.row_start < slice.len() || out.len() == start_len) {
        out.push((base_offset + state.row_start, base_offset + slice.len()));
    }
}

/// Wraps a single `line` into owned `String` rows according to `options`.
#[must_use]
pub fn wrap_line(line: &str, max_width: usize, options: WrapOptions) -> Vec<String> {
    let mut out = Vec::new();
    wrap_line_into(line, max_width, options, &mut out);
    out
}

/// Appends wrapped owned `String` rows for a single `line` into `out`.
pub fn wrap_line_into(line: &str, max_width: usize, options: WrapOptions, out: &mut Vec<String>) {
    if options.max_lines == Some(0) {
        return;
    }
    let normalized = if options.whitespace == WhitespacePolicy::Collapse {
        collapse_whitespace(line)
    } else {
        Cow::Borrowed(line)
    };
    let ranges = wrap_line_ranges(&normalized, max_width, options);
    out.extend(
        ranges
            .into_iter()
            .map(|(start, end)| normalized[start..end].to_owned()),
    );
}

struct WrapState {
    offset: usize,
    max_width: usize,
    options: WrapOptions,
    limit: Option<usize>,
    row_start: usize,
    width: usize,
    seen_non_space: bool,
    /// `(start, end)` byte range of the last breakable space run after
    /// `seen_non_space` became true.
    last_space: Option<(usize, usize)>,
}

impl WrapState {
    const fn new(
        offset: usize,
        max_width: usize,
        options: WrapOptions,
        limit: Option<usize>,
    ) -> Self {
        Self {
            offset,
            max_width,
            options,
            limit,
            row_start: 0,
            width: 0,
            seen_non_space: false,
            last_space: None,
        }
    }

    fn at_limit(&self, out: &[(usize, usize)]) -> bool {
        self.limit.is_some_and(|cap| out.len() >= cap)
    }

    fn emit(&self, start: usize, end: usize, out: &mut Vec<(usize, usize)>) -> bool {
        out.push((self.offset + start, self.offset + end));
        self.at_limit(out)
    }

    fn reset_row(&mut self, next_start: usize) {
        self.row_start = next_start;
        self.width = 0;
        self.seen_non_space = false;
        self.last_space = None;
    }

    fn scan(&mut self, line: &str, out: &mut Vec<(usize, usize)>) {
        let collapse = self.options.whitespace == WhitespacePolicy::Collapse;
        for (at, grapheme) in line.grapheme_indices(true) {
            let is_space = is_break_space(grapheme, collapse);
            let w = self.step_width(grapheme, is_space, at, collapse);

            if self.width + w > self.max_width && at > self.row_start {
                if self.handle_overflow(line, at, grapheme, is_space, w, out) {
                    return;
                }
                if self.row_start > at {
                    continue;
                }
            }

            if is_space {
                if self.seen_non_space {
                    let end = at + grapheme.len();
                    self.last_space = match self.last_space {
                        Some((start, prev_end)) if prev_end == at => Some((start, end)),
                        _ => Some((at, end)),
                    };
                }
            } else {
                self.seen_non_space = true;
            }
            self.width += w;
        }
    }

    fn step_width(&self, grapheme: &str, is_space: bool, at: usize, collapse: bool) -> usize {
        if collapse && is_space {
            // Only the first whitespace grapheme of a run contributes width 1.
            let continues_run = self.last_space.is_some_and(|(_, end)| end == at);
            usize::from(!continues_run)
        } else {
            grapheme_width(grapheme, self.options.width_mode)
        }
    }

    /// Handles a grapheme that would push `self.width` past `self.max_width`.
    /// Returns `true` when `self.limit` has been reached and scanning must stop.
    fn handle_overflow(
        &mut self,
        line: &str,
        at: usize,
        grapheme: &str,
        is_space: bool,
        w: usize,
        out: &mut Vec<(usize, usize)>,
    ) -> bool {
        if is_space {
            if self.options.trailing_spaces == TrailingSpacePolicy::Retain {
                return false;
            }
            let end = match self.last_space {
                Some((space_start, space_end)) if space_end == at => space_start,
                _ => at,
            };
            let done = self.emit(self.row_start, end, out);
            self.reset_row(at + grapheme.len());
            return done;
        }

        if let Some((space_start, space_end)) = self.last_space {
            let cut_end = match self.options.trailing_spaces {
                TrailingSpacePolicy::Trim => space_start,
                TrailingSpacePolicy::Retain => space_end,
            };
            if self.emit(self.row_start, cut_end, out) {
                return true;
            }
            self.row_start = space_end;
            self.width = slice_width(&line[self.row_start..at], self.options.width_mode);
            self.seen_non_space = self.row_start < at;
            self.last_space = None;
            if self.width + w <= self.max_width || at <= self.row_start {
                return false;
            }
        }

        if self.options.long_words == LongWordPolicy::BreakGrapheme {
            let done = self.emit(self.row_start, at, out);
            self.reset_row(at);
            return done;
        }
        false
    }
}

fn is_break_space(grapheme: &str, collapse: bool) -> bool {
    if collapse {
        grapheme.chars().all(char::is_whitespace)
    } else {
        grapheme == " "
    }
}

fn grapheme_width(grapheme: &str, mode: WidthMode) -> usize {
    match mode {
        WidthMode::Raw => grapheme.width(),
        WidthMode::Visible => visible_width(grapheme),
        WidthMode::VisibleText => {
            if grapheme == "\t" {
                1
            } else {
                visible_width(grapheme)
            }
        }
    }
}

fn slice_width(text: &str, mode: WidthMode) -> usize {
    match mode {
        WidthMode::Raw => text.width(),
        WidthMode::Visible => visible_width(text),
        WidthMode::VisibleText => text
            .graphemes(true)
            .map(|g| grapheme_width(g, WidthMode::VisibleText))
            .sum(),
    }
}

/// Collapses runs of Unicode whitespace into single ASCII spaces and trims
/// surrounding whitespace, borrowing `text` when it is already normalized.
fn collapse_whitespace(text: &str) -> Cow<'_, str> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Cow::Borrowed("");
    }
    let mut prev_space = false;
    let already_normal = trimmed.chars().all(|ch| {
        if ch == ' ' {
            let ok = !prev_space;
            prev_space = true;
            ok
        } else if ch.is_whitespace() {
            false
        } else {
            prev_space = false;
            true
        }
    });
    if already_normal {
        return Cow::Borrowed(trimmed);
    }
    let mut out = String::with_capacity(trimmed.len());
    for (idx, word) in trimmed.split_whitespace().enumerate() {
        if idx > 0 {
            out.push(' ');
        }
        out.push_str(word);
    }
    Cow::Owned(out)
}

#[cfg(test)]
#[path = "word_wrap_tests.rs"]
mod tests;
