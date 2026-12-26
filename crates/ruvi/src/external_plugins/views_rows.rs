//! Which display rows each line of a plugin view takes.

use ruvi_protocols::plugin::Span;
use ruvi_tui::ui::responsive::wrapped_styled_row_count;

use super::SpanStyle;

/// Where each line of a view starts, in display rows, at one width. Wrapping
/// every line costs as much as the view is long, so it is done once per view
/// and width, not on each frame or key press.
pub(in crate::external_plugins) struct RowIndex {
    pub(in crate::external_plugins) width: usize,
    /// One entry per line, then the total.
    starts: Vec<usize>,
}

impl RowIndex {
    fn new(lines: &[Vec<Span>], width: usize) -> Self {
        let mut starts = Vec::with_capacity(lines.len() + 1);
        let mut total = 0usize;
        starts.push(total);
        for line in lines {
            total = total.saturating_add(line_wrapped_count(line, width));
            starts.push(total);
        }
        Self { width, starts }
    }

    pub(in crate::external_plugins) fn total(&self) -> usize {
        self.starts.last().copied().unwrap_or(0)
    }

    /// `(first_row, height)` of line `idx`.
    pub(in crate::external_plugins) fn span(&self, idx: usize) -> (usize, usize) {
        match self.starts.get(idx..=idx + 1) {
            Some(&[start, end]) => (start, end - start),
            _ => (0, 1),
        }
    }

    /// The line that display row `row` belongs to.
    pub(in crate::external_plugins) fn line_at(&self, row: usize) -> usize {
        self.starts
            .partition_point(|&start| start <= row)
            .saturating_sub(1)
    }
}

/// The row index of `lines` at `width`, kept in `cache` until the width changes.
pub(in crate::external_plugins) fn row_index<'a>(
    cache: &'a mut Option<RowIndex>,
    lines: &[Vec<Span>],
    width: usize,
) -> &'a RowIndex {
    if cache.as_ref().is_some_and(|index| index.width != width) {
        *cache = None;
    }
    cache.get_or_insert_with(|| RowIndex::new(lines, width))
}

fn line_wrapped_count(line: &[Span], width: usize) -> usize {
    let borrowed: Vec<(&str, SpanStyle)> = line
        .iter()
        .map(|s| (s.text.as_str(), (s.style, s.bg)))
        .collect();
    wrapped_styled_row_count(&borrowed, width)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(texts: &[&str]) -> Vec<Vec<Span>> {
        texts
            .iter()
            .map(|text| vec![serde_json::from_value(serde_json::json!({ "text": text })).unwrap()])
            .collect()
    }

    #[test]
    fn rows_follow_wrapped_lines_and_a_new_width_wraps_again() {
        let lines = lines(&["one two three", "four"]);
        let mut cache = None;
        let index = row_index(&mut cache, &lines, 5);
        assert_eq!((index.total(), index.span(1)), (4, (3, 1)));
        assert_eq!((index.line_at(2), index.line_at(3)), (0, 1));
        assert_eq!(row_index(&mut cache, &lines, 80).total(), 2);
    }
}
