//! The keys at the bottom of a plugin's window.

use ruvi_protocols::plugin::View;
use ruvi_tui::ui::{CellGrid, KeyHint, PluginRole, UiTheme, put_keys};

use super::super::views::copy::copy_legend;
use super::super::views::field::{choice_legend, field_legend};
use super::super::views::{CLOSE_DESC, CLOSE_KEY, LEGEND_GAP};
use super::{Layout, put_text};
use crate::features::file_tree::display_width;

/// Keys whose notation reads better as a word.
const KEY_NAMES: [(&str, &str); 5] = [
    ("<CR>", "Enter"),
    ("<BS>", "Backspace"),
    ("<Space>", "Space"),
    ("<Tab>", "Tab"),
    ("<Del>", "Del"),
];

/// The key a plugin declared as `notation`, as a person reads it.
fn key_name(notation: &str) -> &str {
    let named = |(key, _): &&(&str, &str)| key.eq_ignore_ascii_case(notation);
    KEY_NAMES
        .iter()
        .find(named)
        .map_or(notation, |&(_, name)| name)
}

/// The keys of `view`, and Ruvi's own, or those of its field when it has the
/// keyboard, in rows of `cols` columns. When there are more than `max_rows`,
/// the last one, which says how to leave, stays.
pub(super) fn layout_legend(
    view: &View,
    in_field: bool,
    cols: usize,
    max_rows: usize,
) -> Vec<Vec<KeyHint<'_>>> {
    let entries: Vec<KeyHint<'_>> = if in_field {
        field_legend(view)
    } else {
        let keys = view.keys.iter();
        keys.map(|k| (key_name(&k.key), k.desc.as_str()))
            .chain(copy_legend(view))
            .chain(choice_legend(view))
            .chain(std::iter::once((CLOSE_KEY, CLOSE_DESC)))
            .collect()
    };
    let mut rows: Vec<Vec<KeyHint<'_>>> = Vec::new();
    for entry in entries {
        if let Some(row) = rows.last_mut() {
            row.push(entry);
            if row_width(row) <= cols {
                continue;
            }
            row.pop();
        }
        rows.push(vec![entry]);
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
    legend: &[Vec<KeyHint<'_>>],
    place: Option<&str>,
    layout: &Layout,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let (col, cols) = (layout.text.col, layout.cols());
    for (row, keys) in (layout.keys..).zip(legend) {
        put_keys(grid, (row, col), keys, cols, theme);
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
fn row_width(keys: &[KeyHint<'_>]) -> usize {
    let entry = |(key, desc): &KeyHint<'_>| display_width(key) + 1 + display_width(desc);
    let gaps = keys.len().saturating_sub(1) * LEGEND_GAP.len();
    keys.iter().map(entry).sum::<usize>() + gaps
}
