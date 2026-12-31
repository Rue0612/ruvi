//! What a board or a timeline shows around its cards: the heading of each
//! column, which stays on screen, and how many cards are off it.

use ruvi_core::flow::FlowStyle;
use ruvi_core::flow::map::{MapBox, MapColumn, MapLayout, MapPlacement};
use ruvi_core::layout::Rect;
use unicode_width::UnicodeWidthStr;

use crate::ui::PluginRole;
use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::render::UiTheme;

use super::card_folder::TAB_LINE;
use super::card_ink::Ink;
use super::card_pen::Pen;
use super::cards::{EDGE, text_color};
use super::folders::draw_folders;
use super::map::{Canvas, clear, put_text};

/// The row of the headings, from the top of the board. Their line is under it.
const HEADING_ROW: usize = 1;
/// The line under a heading.
const RULE: &str = "─";

/// Writes the columns that are off the screen at the right end of the empty
/// row over the headings, which is the first of `canvas`.
fn draw_off_screen(map: &MapLayout, canvas: Canvas, grid: &mut CellGrid, theme: &UiTheme) {
    let text = off_screen(map, canvas);
    let wide = u16::try_from(text.width()).unwrap_or(u16::MAX);
    let room = canvas.rect.width.saturating_sub(2 * EDGE);
    if canvas.rect.height == 0 || room == 0 {
        return;
    }
    let style = (
        text_color(FlowStyle::Ok, theme),
        theme.bg,
        CellModifiers::BOLD,
    );
    let start = canvas.rect.col + EDGE + room.saturating_sub(wide);
    let _ = put_text(grid, (canvas.rect.row, start), &text, room, style);
}

/// The names of the columns whose heading isn't whole on the screen, each with
/// how many cards it has.
fn off_screen(map: &MapLayout, canvas: Canvas) -> String {
    let (left, _) = canvas.origin();
    let start = |c: &MapColumn| c.x.cast_signed() + left;
    let name = |c: &MapColumn| format!("{} {}", c.label, c.cards);
    let end = |c: &MapColumn| start(c) + name(c).width().min(c.width).cast_signed();
    let names = |off: &dyn Fn(&MapColumn) -> bool| {
        let columns = map.columns.iter().filter(|c| off(c));
        columns.map(name).collect::<Vec<_>>().join("  ")
    };
    let mut parts = Vec::new();
    let before = names(&|c| start(c) < 0);
    if !before.is_empty() {
        parts.push(format!("◂ {before}"));
    }
    let after = names(&|c| end(c) > isize::from(canvas.rect.width.cast_signed()));
    if !after.is_empty() {
        parts.push(format!("{after} ▸"));
    }
    parts.join("  ")
}

/// How many cards of `column` are above and below the part on screen.
fn hidden_in(column: &MapColumn, map: &MapLayout, canvas: Canvas) -> (usize, usize) {
    let (_, top) = canvas.origin();
    let row = |b: &MapBox| b.middle_row().cast_signed() + top;
    let columns = column.x..column.x + column.width;
    let cards = || map.boxes.iter().filter(|b| columns.contains(&b.x));
    let above = cards().filter(|b| row(b) < map.head_rows().cast_signed());
    let rows = isize::from(canvas.rect.height.cast_signed());
    let below = cards().filter(|b| row(b) >= rows);
    (above.count(), below.count())
}

/// Draws the heading of each column at the top of `canvas`, over the cards
/// that scrolled under it.
pub(super) fn draw_headings(map: &MapLayout, canvas: Canvas, grid: &mut CellGrid, theme: &UiTheme) {
    let rows = |rows: usize| u16::try_from(rows).unwrap_or(u16::MAX);
    let whole = Rect {
        height: rows(map.head_rows()).min(canvas.rect.height),
        ..canvas.rect
    };
    clear(grid, whole, theme);
    let folders = rows(map.folders.rows()).min(whole.height);
    draw_folders(
        &map.folders,
        Canvas {
            rect: whole,
            ..canvas
        },
        grid,
        theme,
    );
    let head = Rect {
        row: whole.row + folders,
        height: whole.height - folders,
        ..whole
    };
    let over = Canvas {
        rect: head,
        ..canvas
    };
    draw_off_screen(map, over, grid, theme);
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
            ink: Ink::Styled,
        };
        let more = more_text(hidden_in(column, map, canvas));
        let rule = column.width.saturating_sub(more.width());
        if theme.map.blocks {
            draw_tab(&mut pen, column, theme);
            pen.at = (column.x + rule, HEADING_ROW + 1);
        } else {
            let color = text_color(column.style, theme);
            pen.write(&column.label, color, CellModifiers::BOLD);
            pen.write(&format!(" {}", column.cards), muted, CellModifiers::NONE);
            pen.at = (column.x, HEADING_ROW + 1);
            let line: Color = theme.indent_scope_fg;
            pen.write(&RULE.repeat(rule), line, CellModifiers::NONE);
        }
        let green = text_color(FlowStyle::Ok, theme);
        pen.write(&more, green, CellModifiers::BOLD);
    }
}

/// The heading of `column` as a tab in the color of its style, with a line to
/// the column's end.
fn draw_tab(pen: &mut Pen<'_>, column: &MapColumn, theme: &UiTheme) {
    let color = match column.style {
        FlowStyle::Default => theme.plugin_fg(PluginRole::Muted),
        style => text_color(style, theme),
    };
    let (ink, fill) = theme.block(color);
    let ground = std::mem::replace(&mut pen.bg, fill);
    let heading = format!(" {} {} ", column.label, column.cards);
    pen.write(&heading, ink, CellModifiers::BOLD);
    pen.bg = ground;
    let rest = pen.end.saturating_sub(pen.at.0);
    pen.write(&TAB_LINE.repeat(rest), color, CellModifiers::NONE);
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
