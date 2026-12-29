//! Which display rows each line of a plugin view takes.

use ruvi_protocols::plugin::{Span, View};
use ruvi_tui::ui::responsive::wrapped_styled_row_count;

use super::SpanStyle;
use super::{FIELD_ROWS, line_width, lines_above};

/// Where each line of a view starts, in display rows, at one width. Wrapping
/// every line costs as much as the view is long, so it is done once per view
/// and width, not on each frame or key press.
pub(in crate::external_plugins) struct RowIndex {
    /// Columns inside the border.
    inner_cols: usize,
    /// One entry per line, then the total.
    starts: Vec<usize>,
    /// First row of the view's field.
    field: Option<usize>,
}

impl RowIndex {
    fn new(view: &View, inner_cols: usize) -> Self {
        let lines = &view.lines;
        let above = lines_above(view);
        let mut starts = Vec::with_capacity(lines.len() + 1);
        let mut total = 0usize;
        let mut field = None;
        for (idx, line) in lines.iter().enumerate() {
            if above == Some(idx) {
                field = Some(total);
                total += FIELD_ROWS;
            }
            starts.push(total);
            let width = line_width(view, idx, inner_cols);
            total = total.saturating_add(line_wrapped_count(line, width));
        }
        if above == Some(lines.len()) {
            field = Some(total);
            total += FIELD_ROWS;
        }
        starts.push(total);
        Self {
            inner_cols,
            starts,
            field,
        }
    }

    /// `(first_row, height)` of the field.
    pub(in crate::external_plugins) fn field(&self) -> Option<(usize, usize)> {
        self.field.map(|start| (start, FIELD_ROWS))
    }

    pub(in crate::external_plugins) fn total(&self) -> usize {
        self.starts.last().copied().unwrap_or(0)
    }

    /// `(first_row, height)` of line `idx`.
    pub(in crate::external_plugins) fn span(&self, idx: usize) -> (usize, usize) {
        match self.starts.get(idx..=idx + 1) {
            Some(&[start, end]) => {
                // The field is between this line and the next one.
                let gap = self.field.is_some_and(|f| start < f && f < end);
                (start, end - start - if gap { FIELD_ROWS } else { 0 })
            }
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

/// The row index of `view` with `inner_cols` columns inside its border, kept
/// in `cache` until they change.
pub(in crate::external_plugins) fn row_index<'a>(
    cache: &'a mut Option<RowIndex>,
    view: &View,
    inner_cols: usize,
) -> &'a RowIndex {
    if cache
        .as_ref()
        .is_some_and(|index| index.inner_cols != inner_cols)
    {
        *cache = None;
    }
    cache.get_or_insert_with(|| RowIndex::new(view, inner_cols))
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

    /// A view of `texts`. One column of its border's inside is empty on each
    /// side.
    fn view(texts: &[&str]) -> View {
        let line = |text: &&str| serde_json::json!([{ "text": text }]);
        let lines: Vec<_> = texts.iter().map(line).collect();
        serde_json::from_value(serde_json::json!({ "lines": lines })).unwrap()
    }

    #[test]
    fn rows_follow_wrapped_lines_and_a_new_width_wraps_again() {
        let view = view(&["one two three", "four"]);
        let mut cache = None;
        let index = row_index(&mut cache, &view, 5 + 2);
        assert_eq!((index.total(), index.span(1)), (4, (3, 1)));
        assert_eq!((index.line_at(2), index.line_at(3)), (0, 1));
        assert_eq!(row_index(&mut cache, &view, 80).total(), 2);
    }

    #[test]
    fn a_field_takes_rows_of_its_own_between_the_lines() {
        let mut view = view(&["a", "b", "c"]);
        for (at, rows, field) in [
            (Some(0), [2, 3, 4], 0),
            (Some(2), [0, 1, 4], 2),
            (None, [0, 1, 2], 3),
        ] {
            view.field = Some(ruvi_protocols::plugin::ViewField {
                at,
                ..Default::default()
            });
            let index = RowIndex::new(&view, 80);
            assert_eq!([0, 1, 2].map(|line| index.span(line)), rows.map(|r| (r, 1)));
            assert_eq!(index.field(), Some((field, FIELD_ROWS)));
            assert_eq!(index.total(), 5);
        }
    }
}
