//! The key legend at the bottom of a plugin view.

use ruvi_protocols::plugin::{Style, View};
use ruvi_tui::ui::{CellGrid, CellModifiers, UiTheme};

use super::super::view_style::style_color;
use super::super::views::copy::copy_legend;
use super::super::views::field::{choice_legend, field_legend};
use super::super::views::{CLOSE_DESC, CLOSE_KEY, LEGEND_GAP, Rect, TEXT_PADDING};
use super::fill_row;
use crate::features::file_tree::{display_width, write_sanitized_graphemes};

/// Packs legend entries (`view.keys` plus `q close`, or the keys of the field
/// when it has the keyboard) into rows that fit within `inner_cols`, capped to leave at least one content row while prioritizing
/// `q close` when vertical space is tight.
pub(super) fn layout_legend(
    view: &View,
    in_field: bool,
    inner_cols: usize,
    inner_rows: usize,
) -> Vec<Vec<(&str, &str)>> {
    let budget = inner_cols.saturating_sub(2 * TEXT_PADDING).max(1);
    let gap_w = LEGEND_GAP.len();
    let entries: Vec<(&str, &str)> = if in_field {
        field_legend(view)
    } else {
        let keys = view.keys.iter().map(|k| (k.key.as_str(), k.desc.as_str()));
        keys.chain(copy_legend(view))
            .chain(choice_legend(view))
            .chain(std::iter::once((CLOSE_KEY, CLOSE_DESC)))
            .collect()
    };

    let mut rows: Vec<Vec<(&str, &str)>> = Vec::new();
    let mut current: Vec<(&str, &str)> = Vec::new();
    let mut current_w = 0usize;

    for (key, desc) in entries {
        let entry_w = display_width(key) + 1 + display_width(desc);
        let needed = if current.is_empty() {
            entry_w
        } else {
            gap_w + entry_w
        };
        if !current.is_empty() && current_w.saturating_add(needed) > budget {
            rows.push(std::mem::take(&mut current));
            current_w = 0;
        }
        current_w = current_w.saturating_add(if current.is_empty() {
            entry_w
        } else {
            gap_w + entry_w
        });
        current.push((key, desc));
    }
    if !current.is_empty() {
        rows.push(current);
    }

    let max_legend_rows = inner_rows.saturating_sub(1).max(1);
    if rows.len() > max_legend_rows {
        let close_row = rows.pop().unwrap_or_else(|| vec![(CLOSE_KEY, CLOSE_DESC)]);
        rows.truncate(max_legend_rows.saturating_sub(1));
        rows.push(close_row);
    }
    rows
}

/// Rows of the legend, the same whether the field has the keyboard or not, so
/// that nothing moves when it changes.
pub(in crate::external_plugins) fn legend_rows(
    view: &View,
    inner_cols: usize,
    inner_rows: usize,
) -> usize {
    let rows = |in_field| layout_legend(view, in_field, inner_cols, inner_rows).len();
    let in_field = view.field.as_ref().map_or(0, |_| rows(true));
    rows(false).max(in_field)
}

pub(super) fn draw_legend(
    legend: &[Vec<(&str, &str)>],
    rect: Rect,
    base_col: u16,
    inner_cols: usize,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let legend_count = u16::try_from(legend.len()).unwrap_or(0);
    let legend_top = rect.top + rect.height - 1 - legend_count;
    let limit = inner_cols.saturating_sub(TEXT_PADDING);
    let key_fg = style_color(Style::Key, theme);
    let muted_fg = style_color(Style::Muted, theme);

    for (i, row_entries) in legend.iter().enumerate() {
        let legend_row = legend_top + u16::try_from(i).unwrap_or(0);
        fill_row(
            grid,
            legend_row,
            base_col,
            inner_cols,
            theme.float_bg,
            theme,
        );
        let mut off = TEXT_PADDING;
        for (idx, &(key, desc)) in row_entries.iter().enumerate() {
            if idx > 0 {
                off = write_sanitized_graphemes(
                    grid,
                    legend_row,
                    base_col,
                    off,
                    limit,
                    LEGEND_GAP,
                    muted_fg,
                    theme.float_bg,
                    CellModifiers::NONE,
                );
            }
            off = write_sanitized_graphemes(
                grid,
                legend_row,
                base_col,
                off,
                limit,
                key,
                key_fg,
                theme.float_bg,
                CellModifiers::BOLD,
            );
            let desc_text = format!(" {desc}");
            off = write_sanitized_graphemes(
                grid,
                legend_row,
                base_col,
                off,
                limit,
                &desc_text,
                muted_fg,
                theme.float_bg,
                CellModifiers::NONE,
            );
            if off >= limit {
                break;
            }
        }
    }
}
