//! Shared responsive layout helpers: width tiers, a horizontal budget and
//! text wrapping (WCAG 2.2 SC 1.4.10, Reflow).

use ruvi_core::display_map::grapheme_display_width;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::ui::sanitize::sanitize_text;

/// Viewport width breakpoint below which compact/stacked layouts are used.
pub const COMPACT_MAX_COLS: u16 = 60;
/// Viewport width breakpoint at or above which full desktop layouts are used.
pub const WIDE_MIN_COLS: u16 = 120;

/// Coarse viewport width tier for adapting layouts without losing content.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum WidthTier {
    /// Narrow or high-zoom viewports (`< 60` columns).
    Compact,
    /// Medium split-pane viewports (`60..120` columns).
    Medium,
    /// Wide desktop viewports (`>= 120` columns).
    Wide,
}

impl WidthTier {
    /// Classifies `cols` into a responsive width tier.
    #[must_use]
    pub const fn for_cols(cols: u16) -> Self {
        if cols < COMPACT_MAX_COLS {
            Self::Compact
        } else if cols < WIDE_MIN_COLS {
            Self::Medium
        } else {
            Self::Wide
        }
    }

    /// Returns `true` when the viewport is in the narrow/compact tier.
    #[must_use]
    pub const fn is_compact(self) -> bool {
        matches!(self, Self::Compact)
    }

    /// Returns `true` when the viewport is in the wide desktop tier.
    #[must_use]
    pub const fn is_wide(self) -> bool {
        matches!(self, Self::Wide)
    }
}

/// One candidate horizontal segment competing for width on a single row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BudgetItem {
    /// Priority rank: smaller values are kept first when space is tight.
    pub priority: u8,
    /// Display columns required to include this item.
    pub width: usize,
}

impl BudgetItem {
    /// Creates a budget item with `priority` and display `width`.
    #[must_use]
    pub const fn new(priority: u8, width: usize) -> Self {
        Self { priority, width }
    }
}

/// Selects which `items` fit within `total_width`, admitting lower `priority`
/// values first (ties broken by input order).
///
/// Returns `(selected, remaining_width)` where `selected[i]` is `true` iff
/// `items[i]` was admitted.
#[must_use]
pub fn allocate_horizontal_budget<const N: usize>(
    items: &[BudgetItem; N],
    total_width: usize,
) -> ([bool; N], usize) {
    let mut order: [usize; N] = std::array::from_fn(|i| i);
    order.sort_by_key(|&i| (items[i].priority, i));
    let mut selected = [false; N];
    let mut remaining = total_width;
    for idx in order {
        let width = items[idx].width;
        if width <= remaining {
            selected[idx] = true;
            remaining -= width;
        }
    }
    (selected, remaining)
}

/// Splits `text` into lines at most `max` display columns wide, breaking at
/// spaces where possible and inside a word (such as a long path) where needed.
#[must_use]
pub fn wrap_text(text: &str, max: usize) -> Vec<String> {
    if max == 0 {
        return vec![text.to_owned()];
    }
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split(' ') {
        let sep = usize::from(!line.is_empty());
        if !line.is_empty()
            && UnicodeWidthStr::width(line.as_str()) + sep + UnicodeWidthStr::width(word) > max
        {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        for g in word.graphemes(true) {
            if !line.is_empty()
                && UnicodeWidthStr::width(line.as_str()) + UnicodeWidthStr::width(g) > max
            {
                lines.push(std::mem::take(&mut line));
            }
            line.push_str(g);
        }
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    lines
}

/// Appends `text` with `style` onto `row`, merging into the previous segment
/// when styles match.
fn push_styled<S: Copy + Eq>(row: &mut Vec<(String, S)>, text: &str, style: S) {
    if text.is_empty() {
        return;
    }
    if let Some((last_text, last_style)) = row.last_mut()
        && *last_style == style
    {
        last_text.push_str(text);
        return;
    }
    row.push((text.to_owned(), style));
}

/// Places a single non-space `word` (possibly spanning multiple styles) into
/// `rows`, breaking grapheme-by-grapheme if the word exceeds `max_cols`.
#[expect(
    clippy::too_many_arguments,
    reason = "word placement updates the wrapping accumulator in place"
)]
fn place_styled_word<S: Copy + Eq>(
    rows: &mut Vec<Vec<(String, S)>>,
    cur: &mut Vec<(String, S)>,
    cur_w: &mut usize,
    pending_spaces: &mut Vec<S>,
    word: &[(String, S)],
    word_w: usize,
    max_cols: usize,
    indent_only: bool,
) {
    let space_w = pending_spaces.len();
    if *cur_w > 0 && cur_w.saturating_add(space_w).saturating_add(word_w) <= max_cols {
        for &style in pending_spaces.iter() {
            push_styled(cur, " ", style);
        }
        *cur_w += space_w;
        pending_spaces.clear();
        for (text, style) in word {
            push_styled(cur, text, *style);
        }
        *cur_w += word_w;
        return;
    }
    pending_spaces.clear();
    if *cur_w > 0 && !(indent_only && word_w > max_cols) {
        rows.push(std::mem::take(cur));
        *cur_w = 0;
    }
    if word_w <= max_cols && cur_w.saturating_add(word_w) <= max_cols {
        for (text, style) in word {
            push_styled(cur, text, *style);
        }
        *cur_w += word_w;
        return;
    }
    for (text, style) in word {
        for g in text.graphemes(true) {
            let gw = grapheme_display_width(g, 0, 8);
            if gw == 0 {
                continue;
            }
            if *cur_w > 0 && cur_w.saturating_add(gw) > max_cols {
                rows.push(std::mem::take(cur));
                *cur_w = 0;
            }
            push_styled(cur, g, *style);
            *cur_w += gw;
        }
    }
}

/// Soft-wraps a line of styled spans to at most `max_cols` display columns.
///
/// Control characters are sanitized before width measurement. Leading spaces on
/// the first row are preserved; spaces between words break cleanly across rows,
/// and words wider than `max_cols` break on grapheme boundaries. Always returns
/// at least one row.
#[must_use]
pub fn wrap_styled_spans<S: Copy + Eq>(
    spans: &[(&str, S)],
    max_cols: usize,
) -> Vec<Vec<(String, S)>> {
    let limit = max_cols.max(1);
    let mut rows: Vec<Vec<(String, S)>> = Vec::new();
    let mut cur: Vec<(String, S)> = Vec::new();
    let mut cur_w: usize = 0;
    let mut seen_word = false;
    let mut pending_spaces: Vec<S> = Vec::new();
    let mut word: Vec<(String, S)> = Vec::new();
    let mut word_w: usize = 0;

    for &(raw, style) in spans {
        let clean = sanitize_text(raw);
        for g in clean.graphemes(true) {
            let gw = grapheme_display_width(g, 0, 8);
            if gw == 0 {
                continue;
            }
            if g == " " {
                if word_w > 0 {
                    place_styled_word(
                        &mut rows,
                        &mut cur,
                        &mut cur_w,
                        &mut pending_spaces,
                        &word,
                        word_w,
                        limit,
                        !seen_word,
                    );
                    seen_word = true;
                    word.clear();
                    word_w = 0;
                }
                if !seen_word && rows.is_empty() && cur_w + 1 < limit {
                    push_styled(&mut cur, " ", style);
                    cur_w += 1;
                } else if cur_w > 0 {
                    pending_spaces.push(style);
                }
            } else {
                push_styled(&mut word, g, style);
                word_w += gw;
            }
        }
    }
    if word_w > 0 {
        place_styled_word(
            &mut rows,
            &mut cur,
            &mut cur_w,
            &mut pending_spaces,
            &word,
            word_w,
            limit,
            !seen_word,
        );
    }
    // Spaces after the last word are kept when they fit: a span's background shows there.
    if cur_w + pending_spaces.len() <= limit {
        for style in pending_spaces {
            push_styled(&mut cur, " ", style);
        }
    }
    if !cur.is_empty() || rows.is_empty() {
        rows.push(cur);
    }
    rows
}

/// Counts how many display rows [`wrap_styled_spans`] produces for `spans` at
/// `max_cols`, using a zero-allocation fast path when printable ASCII fits.
#[must_use]
pub fn wrapped_styled_row_count<S: Copy + Eq>(spans: &[(&str, S)], max_cols: usize) -> usize {
    let limit = max_cols.max(1);
    let mut ascii_len = 0usize;
    let mut all_printable_ascii = true;
    for &(raw, _) in spans {
        if raw.bytes().all(|b| (0x20..=0x7E).contains(&b)) {
            ascii_len = ascii_len.saturating_add(raw.len());
        } else {
            all_printable_ascii = false;
            break;
        }
    }
    if all_printable_ascii && ascii_len <= limit {
        return 1;
    }
    wrap_styled_spans(spans, limit).len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn width_tiers_follow_breakpoints() {
        assert_eq!(WidthTier::for_cols(20), WidthTier::Compact);
        assert_eq!(WidthTier::for_cols(59), WidthTier::Compact);
        assert_eq!(WidthTier::for_cols(60), WidthTier::Medium);
        assert_eq!(WidthTier::for_cols(119), WidthTier::Medium);
        assert_eq!(WidthTier::for_cols(120), WidthTier::Wide);
        assert!(WidthTier::for_cols(30).is_compact());
        assert!(WidthTier::for_cols(140).is_wide());
    }

    #[test]
    fn horizontal_budget_admits_by_priority_then_order() {
        let items = [
            BudgetItem {
                priority: 2,
                width: 8,
            },
            BudgetItem {
                priority: 0,
                width: 6,
            },
            BudgetItem {
                priority: 1,
                width: 5,
            },
            BudgetItem {
                priority: 1,
                width: 4,
            },
        ];
        let (picked, rem) = allocate_horizontal_budget(&items, 12);
        assert_eq!(picked, [false, true, true, false]);
        assert_eq!(rem, 1);

        let (picked, rem) = allocate_horizontal_budget(&items, 15);
        assert_eq!(picked, [false, true, true, true]);
        assert_eq!(rem, 0);
    }

    #[test]
    fn wrap_text_breaks_on_spaces_and_inside_long_words() {
        assert_eq!(wrap_text("one two three", 7), ["one two", "three"]);
        assert_eq!(wrap_text("", 10), [""]);
        let long = format!("/{}", "a".repeat(25));
        let wrapped = wrap_text(&long, 10);
        assert!(
            wrapped
                .iter()
                .all(|l| UnicodeWidthStr::width(l.as_str()) <= 10)
        );
        assert_eq!(wrapped.concat(), long);
    }

    #[test]
    fn wrap_styled_spans_preserves_indent_styles_and_row_count() {
        let spans = [
            ("  Generic JSON: ", 1u8),
            (
                "\"ruvi\": { \"command\": \"/usr/local/bin/ruvi-mcp\" }",
                2u8,
            ),
        ];
        let wrapped = wrap_styled_spans(&spans, 24);
        assert!(wrapped.len() >= 3);
        assert!(wrapped[0][0].0.starts_with("  Generic"));
        assert_eq!(wrapped_styled_row_count(&spans, 24), wrapped.len());

        for row in &wrapped {
            let row_w: usize = row
                .iter()
                .map(|(text, _)| UnicodeWidthStr::width(text.as_str()))
                .sum();
            assert!(row_w <= 24, "row exceeded 24 cols: {row:?}");
        }

        // Empty line yields one empty row.
        assert_eq!(wrap_styled_spans::<u8>(&[], 20), vec![Vec::new()]);
        assert_eq!(wrapped_styled_row_count::<u8>(&[], 20), 1);

        // Narrow width with wide CJK graphemes does not panic or loop.
        let wide = [("日本語テスト", 1u8)];
        let wide_rows = wrap_styled_spans(&wide, 1);
        assert_eq!(wide_rows.len(), 6);
        assert_eq!(wrapped_styled_row_count(&wide, 1), 6);
    }
}
