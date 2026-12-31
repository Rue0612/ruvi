//! The last row of a map of cards: the keys, and what the arrows of a
//! timeline mean.

use ruvi_core::flow::FlowStyle;
use ruvi_core::flow::map::MapLayout;
use ruvi_core::layout::Rect;
use unicode_width::UnicodeWidthStr;

use crate::ui::PluginRole;
use crate::ui::grid::{CellGrid, CellModifiers};
use crate::ui::render::UiTheme;
use crate::ui::sanitize::sanitize_text;

use super::card_ink::beside_cards;
use super::cards::{EDGE, KEY_GAP, KEYS_ROWS, text_color};
use super::map::{MAP_HEADER_ROWS, put_text};

/// The arrow of a timeline, and what it means.
const LEGEND: (&str, &str) = ("━▸", "has to end first");

/// Draws what the arrows of `map` mean at the left end of the last row, when
/// it has some and the keys leave room.
pub(super) fn draw_legend(
    map: &MapLayout,
    keys: &[(String, String)],
    area: Rect,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let (arrow, text) = LEGEND;
    let wide = arrow.width() + 1 + text.width();
    let room = keys_width(area);
    if map.links.is_empty() || area.height <= MAP_HEADER_ROWS {
        return;
    }
    if wide + KEY_GAP + keys_cells(keys) > room {
        return;
    }
    let row = area.row + area.height - KEYS_ROWS;
    let muted = theme.plugin_fg(PluginRole::Muted);
    let mut col = area.col + EDGE;
    for (text, fg) in [
        (arrow, text_color(FlowStyle::Accent, theme)),
        (" ", muted),
        (text, muted),
    ] {
        let style = (fg, theme.bg, CellModifiers::NONE);
        let used = put_text(grid, (row, col), text, area.width, style);
        col += u16::try_from(used).unwrap_or(0);
    }
}

/// Columns the last row has for the keys.
fn keys_width(area: Rect) -> usize {
    usize::from(area.width.saturating_sub(2 * EDGE))
}

/// Columns `keys` take in the last row.
pub(super) fn keys_cells(keys: &[(String, String)]) -> usize {
    let cells = |(key, desc): &(String, String)| {
        key.as_str().width() + 1 + sanitize_text(desc).as_ref().width()
    };
    keys.iter().map(cells).sum::<usize>() + KEY_GAP * keys.len().saturating_sub(1)
}

/// Whether the last row of `area` has room for all of `keys`.
#[must_use]
pub fn keys_fit(keys: &[(String, String)], area: Rect) -> bool {
    keys_cells(keys) <= keys_width(area)
}

/// Marks what changed, on a card and in what a key does.
const CHANGED: &str = "●";

/// Colors the [`CHANGED`] mark of `desc`, written from `(row, col)` on, as
/// the cards do.
fn color_mark(desc: &str, (row, col): (u16, u16), grid: &mut CellGrid, theme: &UiTheme) {
    let desc = sanitize_text(desc);
    let Some(at) = desc.as_ref().find(CHANGED) else {
        return;
    };
    let before = u16::try_from(desc.as_ref()[..at].width()).unwrap_or(0);
    let (fg, weight) = beside_cards(FlowStyle::Warn, theme);
    let style = (fg, theme.bg, weight);
    let _ = put_text(grid, (row, col + before), CHANGED, 1, style);
}

/// The keys at the right end of the last row. When they don't all fit, the
/// first ones go.
pub(super) fn draw_keys(
    keys: &[(String, String)],
    area: Rect,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    if area.height <= MAP_HEADER_ROWS {
        return;
    }
    let row = Rect {
        row: area.row + area.height - KEYS_ROWS,
        height: KEYS_ROWS,
        ..area
    };
    draw_keys_in(keys, row, grid, theme);
}

/// [`draw_keys`], in the only row of `area`.
pub(super) fn draw_keys_in(
    keys: &[(String, String)],
    area: Rect,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let row = area.row;
    let width = keys_width(area);
    let mut shown = keys;
    while !keys_fit(shown, area) {
        shown = &shown[1..];
    }
    let mut used = width - keys_cells(shown);
    let key_fg = (
        theme.plugin_fg(PluginRole::Key),
        theme.bg,
        CellModifiers::NONE,
    );
    let desc_fg = (
        theme.plugin_fg(PluginRole::Muted),
        theme.bg,
        CellModifiers::NONE,
    );
    for (key, desc) in shown {
        for (text, style, gap) in [(key, key_fg, 1), (desc, desc_fg, KEY_GAP)] {
            let col = area.col + EDGE + u16::try_from(used).unwrap_or(0);
            let max = u16::try_from(width.saturating_sub(used)).unwrap_or(0);
            used += put_text(grid, (row, col), text, max, style) + gap;
            if text == desc {
                color_mark(desc, (row, col), grid, theme);
            }
        }
    }
}
