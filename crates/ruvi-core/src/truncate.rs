//! Grapheme-safe, terminal display-width string truncation helpers.
//!
//! All helpers operate on Unicode extended grapheme clusters in linear time so
//! double-width CJK characters, combining marks, and multi-codepoint emoji are
//! never split mid-cluster and never exceed the requested column budget.

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// Default ellipsis marker (`…`, 1 display column).
pub const ELLIPSIS: &str = "…";

/// Terminal display width of `text` in columns, summed across extended grapheme
/// clusters.
#[must_use]
pub fn display_width(text: &str) -> usize {
    text.graphemes(true).map(UnicodeWidthStr::width).sum()
}

/// Truncates `text` from the end to at most `max_cols` display columns,
/// appending `…` when truncated.
///
/// Returns an empty string when `max_cols == 0` and `"…"` when `max_cols == 1`
/// and `text` does not fit.
#[must_use]
pub fn truncate_end(text: &str, max_cols: usize) -> String {
    truncate_end_with(text, max_cols, ELLIPSIS)
}

/// Truncates `text` from the end to at most `max_cols` display columns,
/// appending `marker` when truncated.
///
/// Returns an empty string when `max_cols == 0` or `max_cols` cannot fit
/// `marker`, and returns `marker` alone when `max_cols == display_width(marker)`
/// and `text` does not fit.
#[must_use]
pub fn truncate_end_with(text: &str, max_cols: usize, marker: &str) -> String {
    if display_width(text) <= max_cols {
        return text.to_owned();
    }
    let marker_width = display_width(marker);
    if max_cols == 0 || max_cols < marker_width {
        return String::new();
    }
    if max_cols == marker_width {
        return marker.to_owned();
    }
    let limit = max_cols - marker_width;
    let mut end = 0;
    let mut used = 0;
    for (idx, g) in text.grapheme_indices(true) {
        let w = g.width();
        if used + w > limit {
            break;
        }
        used += w;
        if w > 0 {
            end = idx + g.len();
        }
    }
    let mut out = String::with_capacity(end + marker.len());
    out.push_str(&text[..end]);
    out.push_str(marker);
    out
}

/// Truncates `text` from the start to at most `max_cols` display columns,
/// prepending `…` when truncated.
///
/// Returns an empty string when `max_cols == 0` and `"…"` when `max_cols == 1`
/// and `text` does not fit.
#[must_use]
pub fn truncate_start(text: &str, max_cols: usize) -> String {
    truncate_start_with(text, max_cols, ELLIPSIS)
}

/// Truncates `text` from the start to at most `max_cols` display columns,
/// prepending `marker` when truncated.
///
/// Returns an empty string when `max_cols == 0` or `max_cols` cannot fit
/// `marker`, and returns `marker` alone when `max_cols == display_width(marker)`
/// and `text` does not fit.
#[must_use]
pub fn truncate_start_with(text: &str, max_cols: usize, marker: &str) -> String {
    let marker_width = display_width(marker);
    let (truncated, tail) = truncate_start_slice(text, max_cols, marker_width);
    if !truncated {
        return tail.to_owned();
    }
    let mut out = String::with_capacity(marker.len() + tail.len());
    out.push_str(marker);
    out.push_str(tail);
    out
}

/// Returns `(truncated, tail)` where `tail` is a grapheme-aligned suffix of
/// `text` that fits within `max_cols` display columns, reserving `marker_width`
/// columns for a caller-rendered leading marker whenever `truncated` is `true`.
///
/// When `text` does not fit and `max_cols == 0` or `max_cols < marker_width`,
/// returns `(false, "")`. When `max_cols == marker_width`, returns `(true, "")`.
#[must_use]
pub fn truncate_start_slice(text: &str, max_cols: usize, marker_width: usize) -> (bool, &str) {
    if display_width(text) <= max_cols {
        return (false, text);
    }
    if max_cols == 0 || max_cols < marker_width {
        return (false, "");
    }
    if max_cols == marker_width {
        return (true, "");
    }
    let limit = max_cols - marker_width;
    let mut start = text.len();
    let mut used = 0;
    for (idx, g) in text.grapheme_indices(true).rev() {
        let w = g.width();
        if used + w > limit {
            break;
        }
        used += w;
        if w > 0 {
            start = idx;
        }
    }
    (true, &text[start..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_end_and_start() {
        assert_eq!(truncate_end("hello", 5), "hello");
        assert_eq!(truncate_end("hello", 10), "hello");
        assert_eq!(truncate_end("hello", 4), "hel…");
        assert_eq!(truncate_end("hello", 2), "h…");

        assert_eq!(truncate_start("hello", 5), "hello");
        assert_eq!(truncate_start("hello", 10), "hello");
        assert_eq!(truncate_start("hello", 4), "…llo");
        assert_eq!(truncate_start("hello", 2), "…o");
    }

    #[test]
    fn zero_and_one_column_budgets() {
        assert_eq!(truncate_end("", 0), "");
        assert_eq!(truncate_end("hello", 0), "");
        assert_eq!(truncate_end("hello", 1), "…");
        assert_eq!(truncate_end("a", 1), "a");

        assert_eq!(truncate_start("", 0), "");
        assert_eq!(truncate_start("hello", 0), "");
        assert_eq!(truncate_start("hello", 1), "…");
        assert_eq!(truncate_start("a", 1), "a");

        assert_eq!(truncate_start_slice("", 0, 1), (false, ""));
        assert_eq!(truncate_start_slice("hello", 0, 1), (false, ""));
        assert_eq!(truncate_start_slice("hello", 1, 1), (true, ""));
        assert_eq!(truncate_start_slice("a", 1, 1), (false, "a"));
    }

    #[test]
    fn double_width_cjk_respects_column_budget() {
        // Each CJK char is 2 columns; "日本語" is 6 columns.
        assert_eq!(truncate_end("日本語", 6), "日本語");
        assert_eq!(truncate_end("日本語", 5), "日本…");
        assert_eq!(truncate_end("日本語", 4), "日…");
        assert_eq!(truncate_end("日本語", 3), "日…");
        assert_eq!(truncate_end("日本語", 2), "…");
        assert_eq!(truncate_end("日本語", 1), "…");
        assert_eq!(truncate_end("日本語", 0), "");

        assert_eq!(truncate_start("日本語", 6), "日本語");
        assert_eq!(truncate_start("日本語", 5), "…本語");
        assert_eq!(truncate_start("日本語", 4), "…語");
        assert_eq!(truncate_start("日本語", 3), "…語");
        assert_eq!(truncate_start("日本語", 2), "…");
        assert_eq!(truncate_start("日本語", 1), "…");
        assert_eq!(truncate_start("日本語", 0), "");

        for max in 0..=7 {
            assert!(display_width(&truncate_end("a日本b語c", max)) <= max);
            assert!(display_width(&truncate_start("a日本b語c", max)) <= max);
        }
    }

    #[test]
    fn combining_marks_are_not_split_or_counted_as_extra_columns() {
        // "e\u{0301}" is a single grapheme cluster of width 1.
        let accented = "e\u{0301}a\u{0301}o\u{0301}";
        assert_eq!(display_width(accented), 3);
        assert_eq!(truncate_end(accented, 3), accented);
        assert_eq!(truncate_end(accented, 2), "e\u{0301}…");
        assert_eq!(truncate_start(accented, 3), accented);
        assert_eq!(truncate_start(accented, 2), "…o\u{0301}");
        assert_eq!(truncate_start_slice(accented, 2, 1), (true, "o\u{0301}"));
    }

    #[test]
    fn zero_width_graphemes_do_not_overflow_or_dangling_lead() {
        let text = "ab\u{200b}cd";
        assert_eq!(display_width(text), 4);
        assert_eq!(truncate_end(text, 3), "ab…");
        assert_eq!(truncate_start(text, 3), "…cd");
        assert_eq!(truncate_start_slice(text, 3, 1), (true, "cd"));
    }

    #[test]
    fn multi_codepoint_emoji_clusters_stay_intact() {
        // Family ZWJ emoji + skin-tone emoji + ASCII.
        let text = "a👨‍👩‍👧‍👦👍🏽z";
        let full_w = display_width(text);
        assert_eq!(truncate_end(text, full_w), text);
        assert_eq!(truncate_start(text, full_w), text);

        for max in 0..=full_w {
            let end = truncate_end(text, max);
            let start = truncate_start(text, max);
            assert!(display_width(&end) <= max, "end({max}) = {end:?}");
            assert!(display_width(&start) <= max, "start({max}) = {start:?}");
            // No lone ZWJ or skin-tone modifier at the cut boundary.
            assert!(!end.contains("\u{200d}…"), "split ZWJ in {end:?}");
            assert!(!start.contains("…\u{200d}"), "split ZWJ in {start:?}");
        }
    }

    #[test]
    fn custom_markers_and_wide_markers() {
        assert_eq!(truncate_start_with("src/main.rs", 8, "<"), "<main.rs");
        assert_eq!(truncate_start_with("src/main.rs", 1, "<"), "<");
        assert_eq!(truncate_start_with("src/main.rs", 0, "<"), "");

        assert_eq!(truncate_end_with("abcdef", 5, "..."), "ab...");
        assert_eq!(truncate_end_with("abcdef", 3, "..."), "...");
        assert_eq!(truncate_end_with("abcdef", 2, "..."), "");

        assert_eq!(truncate_start_with("abcdef", 5, "..."), "...ef");
        assert_eq!(truncate_start_with("abcdef", 3, "..."), "...");
        assert_eq!(truncate_start_with("abcdef", 2, "..."), "");

        assert_eq!(truncate_start_slice("abcdef", 2, 3), (false, ""));
        assert_eq!(truncate_start_slice("abcdef", 3, 3), (true, ""));
        assert_eq!(truncate_start_slice("abcdef", 5, 3), (true, "ef"));
    }
}
