//! What a board ([`FlowLayout::Columns`]) shows around its cards: the
//! heading of each column, which stays on screen, and how many cards are off
//! it. And the switch between a flow's map and its board.

use ruvi_core::flow::map::{BOARD_HEAD_ROWS, MapBox, MapColumn, MapLayout, MapPlacement};
use ruvi_core::flow::{FlowLayout, FlowStyle};
use ruvi_core::layout::Rect;
use unicode_width::UnicodeWidthStr;

use crate::ui::PluginRole;
use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::render::UiTheme;

use super::card_pen::Pen;
use super::cards::{BAR, EDGE, text_color};
use super::map::{Canvas, clear, put_text};

/// The row of the headings, from the top of the board. Their line is under it.
const HEADING_ROW: usize = 1;
/// The line under a heading.
const RULE: &str = "─";
/// Empty columns between two texts of the first row.
const GAP: usize = 1;

/// The user's keys that go between a flow's map and its board.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ViewKeys {
    /// Shows the map.
    pub map: String,
    /// Shows the board.
    pub board: String,
}

impl ViewKeys {
    /// Each view with its key and name, in the order they show.
    fn views(&self) -> [(FlowLayout, &str, &str); 2] {
        [
            (FlowLayout::Around, &self.map, "Map"),
            (FlowLayout::Columns, &self.board, "Board"),
        ]
    }

    /// Where each view is in the first row of `area`, from the left: its
    /// first column and its width. Empty when there is no room for both.
    fn places(&self, area: Rect) -> Vec<(FlowLayout, u16, u16)> {
        let mut end = area.col + area.width;
        let mut places = Vec::new();
        for (layout, key, name) in self.views().into_iter().rev() {
            // The bar, the key, the name, and a gap after each.
            let gaps = if key.is_empty() { 1 } else { 2 };
            let wide = BAR.width() + key.width() + name.width() + gaps;
            let wide = u16::try_from(wide).unwrap_or(u16::MAX);
            let Some(start) = end.checked_sub(wide).filter(|start| *start >= area.col) else {
                return Vec::new();
            };
            places.push((layout, start, wide));
            end = start;
        }
        places.reverse();
        places
    }
}

/// The view whose name is at screen `(col, row)`.
#[must_use]
pub fn hit_test_views(keys: &ViewKeys, area: Rect, (col, row): (u16, u16)) -> Option<FlowLayout> {
    let mut places = keys.places(area).into_iter();
    let hit = places.find(|(_, start, wide)| (*start..start + wide).contains(&col));
    hit.filter(|_| row == area.row).map(|(layout, ..)| layout)
}

/// Draws the switch at the right end of the first row, with the view `shown`
/// as the selected one. Returns the first column it takes.
fn draw_views(
    keys: &ViewKeys,
    shown: FlowLayout,
    area: Rect,
    grid: &mut CellGrid,
    theme: &UiTheme,
) -> u16 {
    let places = keys.places(area);
    for ((layout, key, name), (_, start, wide)) in keys.views().into_iter().zip(&places) {
        let on = layout == shown;
        let (bg, name_fg, bar, weight) = if on {
            let weight = CellModifiers::BOLD | CellModifiers::MARKED;
            (theme.map.selected_bg, theme.fg, BAR, weight)
        } else {
            let muted = theme.plugin_fg(PluginRole::Muted);
            (theme.bg, muted, " ", CellModifiers::NONE)
        };
        let accent = text_color(FlowStyle::Info, theme);
        let key_fg = theme.plugin_fg(PluginRole::Key);
        let space = if key.is_empty() { "" } else { " " };
        let mut col = *start;
        for (text, fg, weight) in [
            (bar, accent, CellModifiers::NONE),
            (key, key_fg, CellModifiers::NONE),
            (space, key_fg, CellModifiers::NONE),
            (name, name_fg, weight),
            (" ", name_fg, CellModifiers::NONE),
        ] {
            let left = (start + wide).saturating_sub(col);
            let used = put_text(grid, (area.row, col), text, left, (fg, bg, weight));
            col += u16::try_from(used).unwrap_or(0);
        }
    }
    places
        .first()
        .map_or(area.col + area.width, |place| place.1)
}

/// Draws what the first row has at its right end: the columns that are off
/// the screen and the switch. Returns the column where that starts.
pub(super) fn draw_right_end(
    (map, canvas): (&MapLayout, Canvas),
    views: Option<&ViewKeys>,
    area: Rect,
    grid: &mut CellGrid,
    theme: &UiTheme,
) -> u16 {
    let end = views.map_or(area.col + area.width, |keys| {
        draw_views(keys, map.shape, area, grid, theme)
    });
    let text = off_screen(map, canvas);
    if text.is_empty() {
        return end;
    }
    let wide = u16::try_from(text.width() + GAP).unwrap_or(u16::MAX);
    let start = end.saturating_sub(wide).max(area.col + EDGE);
    let style = (
        text_color(FlowStyle::Ok, theme),
        theme.bg,
        CellModifiers::BOLD,
    );
    let _ = put_text(grid, (area.row, start), &text, end - start, style);
    start
}

/// The names of the columns off the screen, each with how many cards it has.
fn off_screen(map: &MapLayout, canvas: Canvas) -> String {
    let (left, _) = canvas.origin();
    let middle = |c: &MapColumn| (c.x + c.width / 2).cast_signed() + left;
    let names = |off: &dyn Fn(isize) -> bool| {
        let columns = map.columns.iter().filter(|c| off(middle(c)));
        let names = columns.map(|c| format!("{} {}", c.label, c.cards));
        names.collect::<Vec<_>>().join("  ")
    };
    let mut parts = Vec::new();
    let before = names(&|at| at < 0);
    if !before.is_empty() {
        parts.push(format!("◂ {before}"));
    }
    let after = names(&|at| at >= isize::from(canvas.rect.width.cast_signed()));
    if !after.is_empty() {
        parts.push(format!("{after} ▸"));
    }
    parts.join("  ")
}

/// How many cards of `column` are above and below the part on screen.
fn hidden_in(column: &MapColumn, map: &MapLayout, canvas: Canvas) -> (usize, usize) {
    let (_, top) = canvas.origin();
    let row = |b: &MapBox| b.middle_row().cast_signed() + top;
    let cards = || map.boxes.iter().filter(|b| b.x == column.x);
    let above = cards().filter(|b| row(b) < BOARD_HEAD_ROWS.cast_signed());
    let rows = isize::from(canvas.rect.height.cast_signed());
    let below = cards().filter(|b| row(b) >= rows);
    (above.count(), below.count())
}

/// Draws the heading of each column at the top of `canvas`, over the cards
/// that scrolled under it.
pub(super) fn draw_headings(map: &MapLayout, canvas: Canvas, grid: &mut CellGrid, theme: &UiTheme) {
    let rows = u16::try_from(BOARD_HEAD_ROWS).unwrap_or(u16::MAX);
    let head = Rect {
        height: rows.min(canvas.rect.height),
        ..canvas.rect
    };
    clear(grid, head, theme);
    let (x, _) = canvas.placement.origin();
    let canvas_of_head = Canvas {
        rect: head,
        placement: MapPlacement::at((x, 0)),
    };
    let muted = theme.plugin_fg(PluginRole::Muted);
    for column in &map.columns {
        let mut pen = Pen {
            grid,
            canvas: canvas_of_head,
            at: (column.x, HEADING_ROW),
            end: column.x + column.width,
            bg: theme.bg,
        };
        let color = text_color(column.style, theme);
        pen.write(&column.label, color, CellModifiers::BOLD);
        pen.write(&format!(" {}", column.cards), muted, CellModifiers::NONE);
        let more = more_text(hidden_in(column, map, canvas));
        pen.at = (column.x, HEADING_ROW + 1);
        let rule = column.width.saturating_sub(more.width());
        let line: Color = theme.indent_scope_fg;
        pen.write(&RULE.repeat(rule), line, CellModifiers::NONE);
        let green = text_color(FlowStyle::Ok, theme);
        pen.write(&more, green, CellModifiers::BOLD);
    }
}

/// `▴ 2 ▾ 3`, for the cards of a column off the screen.
fn more_text((above, below): (usize, usize)) -> String {
    let part = |arrow: char, count: usize| match count {
        0 => String::new(),
        count => format!(" {arrow} {count}"),
    };
    part('▴', above) + &part('▾', below)
}

#[cfg(test)]
#[path = "board_tests.rs"]
mod tests;
