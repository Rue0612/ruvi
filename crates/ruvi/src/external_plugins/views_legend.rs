//! The keys at the bottom of a plugin's window.

use std::borrow::Cow;

use ruvi_protocols::plugin::View;
use ruvi_tui::ui::{CellGrid, KeyHint, PluginRole, UiTheme, put_keys};

use super::super::key_name::key_name;
use super::super::views::copy::copy_legend;
use super::super::views::field::{choice_legend, field_legend};
use super::super::views::{CLOSE_DESC, CLOSE_KEY, LEGEND_GAP};
use super::{Layout, put_text};
use crate::features::file_tree::display_width;

/// A key as a person reads it, and what it does.
type Named<'a> = (Cow<'a, str>, &'a str);

/// A key Ruvi names itself.
fn own<'a>((key, does): (&'static str, &'static str)) -> Named<'a> {
    (Cow::Borrowed(key), does)
}

/// The keys of `view`, and Ruvi's own, or those of its field when it has the
/// keyboard, in rows of `cols` columns. When there are more than `max_rows`,
/// the last one, which says how to leave, stays.
pub(super) fn layout_legend(
    view: &View,
    in_field: bool,
    cols: usize,
    max_rows: usize,
) -> Vec<Vec<Named<'_>>> {
    let entries: Vec<Named<'_>> = if in_field {
        field_legend(view).into_iter().map(own).collect()
    } else {
        let keys = view.keys.iter();
        keys.map(|k| (key_name(&k.key), k.desc.as_str()))
            .chain(copy_legend(view).into_iter().map(own))
            .chain(choice_legend(view).into_iter().map(own))
            .chain(std::iter::once(own((CLOSE_KEY, CLOSE_DESC))))
            .collect()
    };
    let mut rows: Vec<Vec<Named<'_>>> = Vec::new();
    for entry in entries {
        let mut entry = Some(entry);
        if let Some(row) = rows.last_mut() {
            row.extend(entry.take());
            if row_width(row) > cols {
                entry = row.pop();
            }
        }
        rows.extend(entry.map(|entry| vec![entry]));
    }
    if rows.len() > max_rows {
        let last = rows.pop();
        rows.truncate(max_rows.saturating_sub(1));
        rows.extend(last);
    }
    rows
}

/// Rows of the legend, the same whether the field has the keyboard or not, so
/// that nothing moves when it changes.
pub(super) fn legend_rows(view: &View, cols: usize, max_rows: usize) -> usize {
    let rows = |in_field| layout_legend(view, in_field, cols, max_rows).len();
    let in_field = view.field.as_ref().map_or(0, |_| rows(true));
    rows(false).max(in_field)
}

/// Draws `legend` at the bottom of the window, and `place`, which part of the
/// text shows, at the end of its last row when there is room.
pub(super) fn draw_legend(
    legend: &[Vec<Named<'_>>],
    place: Option<&str>,
    layout: &Layout,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let (col, cols) = (layout.text.col, layout.cols());
    for (row, keys) in (layout.keys..).zip(legend) {
        let keys: Vec<KeyHint<'_>> = keys.iter().map(|(k, does)| (k.as_ref(), *does)).collect();
        put_keys(grid, (row, col), &keys, cols, theme);
    }
    let (Some(place), Some(last)) = (place, legend.last()) else {
        return;
    };
    let width = display_width(place);
    let at = cols.saturating_sub(width);
    if row_width(last) + LEGEND_GAP.len() <= at {
        let rows = u16::try_from(legend.len()).unwrap_or(1);
        let col = col.saturating_add(u16::try_from(at).unwrap_or(u16::MAX));
        let muted = theme.plugin_fg(PluginRole::Muted);
        put_text(
            grid,
            (layout.keys + rows - 1, col),
            width,
            place,
            muted,
            theme,
        );
    }
}

/// Columns of a row of keys.
fn row_width(keys: &[Named<'_>]) -> usize {
    let entry = |(key, desc): &Named<'_>| display_width(key) + 1 + display_width(desc);
    let gaps = keys.len().saturating_sub(1) * LEGEND_GAP.len();
    keys.iter().map(entry).sum::<usize>() + gaps
}
