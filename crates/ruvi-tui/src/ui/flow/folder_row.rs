//! The folders around an open one that stay on screen (decision 0145): the
//! tabs over it, joined to its ground by a line, or the closed ones in a
//! column beside it. Every color comes from the theme (AGENTS.md rule 4).

use ruvi_core::flow::map::{FoldersPlace, MapBox, MapBoxKind, MapLayout, MapPlacement};
use ruvi_core::flow::{FlowCardState, FlowSpan};
use ruvi_core::layout::Rect;
use unicode_width::UnicodeWidthStr;

use crate::ui::grid::{CellGrid, CellModifiers};
use crate::ui::render::UiTheme;
use crate::ui::sanitize::sanitize_text;

use super::card_ink::Ink;
use super::card_open_folder::{LINE, color_of, inside};
use super::card_pen::Pen;
use super::cards::{CardPlace, EDGE, draw_card};
use super::folders::draw_names;
use super::map::{Canvas, put};

/// Empty columns at both sides of the text of a tab.
const TAB_PAD: usize = 2;
/// Between two lines of a card, which a tab has in one row.
const BETWEEN_LINES: &str = "  ";
/// Non-color active indicator for an unfocused open folder tab.
pub(super) const OPEN_TAB_MARK: &str = "●";

/// The part of `canvas` where the open folder scrolls, which nothing around
/// it covers.
pub(super) fn around(map: &MapLayout, canvas: Canvas) -> Canvas {
    if map.folders.boxes.is_empty() {
        return canvas;
    }
    let cells = |cells: usize| u16::try_from(cells).unwrap_or(u16::MAX);
    let edge = usize::from(EDGE);
    let (rect, place) = (canvas.rect, map.folders.place);
    let down = match place {
        FoldersPlace::Side => 0,
        _ => map.folders.rows().min(rect.height.into()),
    };
    let (left, width) = match &map.block {
        Some(block) if place == FoldersPlace::Side => {
            let left = block.x.saturating_sub(edge).min(rect.width.into());
            let width = (block.width + 2 * edge).min(usize::from(rect.width) - left);
            (left, width)
        }
        _ => (0, rect.width.into()),
    };
    let (x, y) = canvas.placement.origin();
    Canvas {
        rect: Rect {
            row: rect.row + cells(down),
            col: rect.col + cells(left),
            width: cells(width),
            height: rect.height - cells(down),
        },
        placement: MapPlacement::at((x + left.cast_signed(), y + down.cast_signed())),
    }
}

/// Draws the folders around the open one, which don't scroll with it.
pub(super) fn draw_around(map: &MapLayout, canvas: Canvas, grid: &mut CellGrid, theme: &UiTheme) {
    let Some(folder) = map.open_folder().filter(|_| !map.folders.boxes.is_empty()) else {
        return;
    };
    let canvas = Canvas {
        placement: MapPlacement::at((0, 0)),
        ..canvas
    };
    draw_names(&map.folders, canvas, grid, theme);
    for b in &map.folders.boxes {
        draw_card((b, CardPlace::Map), canvas, grid, theme);
    }
    let is_row = map.folders.place == FoldersPlace::Tabs;
    let Some(card) = folder.card.as_ref().filter(|_| is_row) else {
        return;
    };
    let ground = inside(folder, theme).bg;
    let line = (color_of(card, theme), ground, CellModifiers::NONE);
    let row = map.folders.rows().saturating_sub(1);
    for x in folder.x..folder.x + folder.width {
        put(grid, canvas, (x, row), LINE, line);
    }
}

/// Draws the folder `b` as a tab. The open one has the color of the line
/// under it.
pub(super) fn draw_tab_of_row(
    b: &MapBox,
    card: &FlowCardState,
    canvas: Canvas,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let (ink, bg) = if b.selected {
        (Ink::Block(theme.map.selected_fg), theme.map.selected_bg)
    } else if b.kind == MapBoxKind::OpenTab {
        let (ink, bg) = theme.block(color_of(card, theme));
        (Ink::Block(ink), bg)
    } else if theme.map.blocks {
        (Ink::Calm, theme.map.node_bg)
    } else {
        (Ink::Styled, theme.map.node_bg)
    };
    let plain = ink.plain(theme);
    for y in b.y..b.y + b.height {
        for x in b.x..b.x + b.width {
            put(grid, canvas, (x, y), " ", (plain, bg, CellModifiers::NONE));
        }
    }
    let mut pen = Pen {
        grid,
        canvas,
        at: (b.x + TAB_PAD, b.y),
        end: (b.x + b.width).saturating_sub(TAB_PAD),
        bg,
        ink,
    };
    let is_unfocused_open = !b.selected && b.kind == MapBoxKind::OpenTab;
    let marked = if b.selected {
        CellModifiers::BOLD | CellModifiers::MARKED
    } else if is_unfocused_open {
        CellModifiers::BOLD | CellModifiers::UNDERLINE | CellModifiers::MARKED_SUBTLE
    } else {
        CellModifiers::BOLD
    };
    if is_unfocused_open {
        pen.write(&format!("{OPEN_TAB_MARK} {}", b.title), plain, marked);
    } else {
        pen.write(&b.title, plain, marked);
    }
    pen.at = (b.x + TAB_PAD, b.y + 1);
    draw_lines(&mut pen, card, theme);
}

/// The lines of `card` one after the other, up to the first text that has no
/// room. Only the very first one is cut.
fn draw_lines(pen: &mut Pen<'_>, card: &FlowCardState, theme: &UiTheme) {
    let wide = |span: &FlowSpan| sanitize_text(&span.text).as_ref().width();
    let lines = card.lines.iter().filter(|line| !line.is_empty());
    for (row, line) in lines.enumerate() {
        for (at, span) in line.iter().enumerate() {
            let gap = if row > 0 && at == 0 {
                BETWEEN_LINES
            } else {
                ""
            };
            let is_first = row == 0 && at == 0;
            if !is_first && pen.at.0 + gap.len() + wide(span) > pen.end {
                return;
            }
            pen.write_as(gap, span.style, theme);
            pen.write_as(&span.text, span.style, theme);
        }
    }
}

#[cfg(test)]
#[path = "folder_row_tests.rs"]
mod tests;
