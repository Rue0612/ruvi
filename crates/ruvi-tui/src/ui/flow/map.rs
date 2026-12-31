//! The map tab (decision 0031 amendment): the flow's title and layer filter
//! pills on the first row, then the map laid out by
//! [`ruvi_core::flow::map`], drawn with theme colors only (AGENTS.md
//! rule 4).

use crate::ui::PluginRole;
use ruvi_core::flow::FlowNodeKind;
use ruvi_core::flow::FlowSnapshot;
use ruvi_core::flow::FlowStyle;
use ruvi_core::flow::map::{
    GroupTone, MapBox, MapBoxKind, MapLayout, MapLink, MapPlacement, MapView, hidden_label,
    text_width,
};
use ruvi_core::layout::Rect;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::render::UiTheme;
use crate::ui::sanitize::sanitize_text;

use super::card_ink::{BLOCK_BAR, Ink, Paint};
use super::card_more::draw_more;
use super::kind_color;
use super::layers::{FlowMapHit, hit_test_filter_bar, render_filter_bar, style_color};

/// Rows of the tab above the map: the title and the filter pills.
pub const MAP_HEADER_ROWS: u16 = 1;
/// The solid line on the left edge of every active box.
const BOX_LINE: &str = "┃";
/// The dashed line on the left edge of a dimmed box (non-color cue).
const BOX_LINE_DIMMED: &str = "┆";
/// Where a link reaches a box.
const LINK_ARROW: &str = "▸";
/// Columns left of a box where the vertical part of its link runs.
const LINK_ELBOW_OFFSET: usize = 3;
/// Columns between the title and the first filter pill.
const TITLE_PILLS_GAP: usize = 2;
/// Between the steps of the breadcrumb trail on a group's own map.
const TRAIL_SEPARATOR: &str = " › ";
/// Columns from a box's left line to its text.
const TEXT_INSET: usize = 3;
/// The same for boxes drawn as blocks, as in the cards of a board.
const BLOCK_TEXT_INSET: usize = 2;

/// The part of `area` the map itself takes, under the header.
#[must_use]
pub const fn map_canvas(area: Rect) -> Rect {
    Rect {
        row: area.row + MAP_HEADER_ROWS,
        col: area.col,
        width: area.width,
        height: area.height.saturating_sub(MAP_HEADER_ROWS),
    }
}

pub(super) type Style = (Color, Color, CellModifiers);

/// Where the map draws on screen.
#[derive(Clone, Copy)]
pub(super) struct Canvas {
    pub(super) rect: Rect,
    pub(super) placement: MapPlacement,
}

impl Canvas {
    /// The column and row of the view where the map starts, which is
    /// negative once it scrolled.
    pub(super) const fn origin(self) -> (isize, isize) {
        let at = self.placement;
        (
            at.pad_cols.cast_signed() - at.scroll_x.cast_signed(),
            at.pad_rows.cast_signed() - at.scroll_y.cast_signed(),
        )
    }

    pub(super) fn cell(self, x: usize, y: usize) -> Option<(u16, u16)> {
        let size = (usize::from(self.rect.width), usize::from(self.rect.height));
        let (col, row) = self.placement.to_view((x, y), size)?;
        Some((
            self.rect.row + u16::try_from(row).ok()?,
            self.rect.col + u16::try_from(col).ok()?,
        ))
    }
}

/// Blanks `area`.
pub(super) fn clear(grid: &mut CellGrid, area: Rect, theme: &UiTheme) {
    for row in area.row..area.row + area.height {
        for col in area.col..area.col + area.width {
            grid.set_cell(row, col, " ", theme.fg, theme.bg, None, CellModifiers::NONE);
        }
    }
}

/// Draws the map tab of `snapshot` in `area`, with `map` placed as
/// `placement` says.
pub fn render_map_tab(
    snapshot: &FlowSnapshot,
    map: &MapLayout,
    placement: MapPlacement,
    area: Rect,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    clear(grid, area, theme);
    let title = heading_text(snapshot, map);
    let heading = (heading_fg(theme), theme.bg, CellModifiers::BOLD);
    let title_w = put_text(grid, (area.row, area.col), &title, area.width, heading);
    if let Ok(offset) = u16::try_from(title_w + TITLE_PILLS_GAP)
        && offset < area.width
    {
        let width = usize::from(area.width - offset);
        render_filter_bar(snapshot, grid, area.row, area.col + offset, width, theme);
    }
    let canvas = Canvas {
        rect: map_canvas(area),
        placement,
    };
    for link in map.links.iter().filter(|l| l.tree) {
        draw_tree_link(link, map, canvas, grid, theme);
    }
    for b in &map.boxes {
        draw_box(b, canvas, grid, theme);
    }
    draw_more(map, canvas, grid, theme);
}

/// Draws minimap `map` in `area` (a corner over the code): `header` on its
/// first row, then the boxes and links, kept around the selected box.
pub fn render_minimap(
    map: &MapLayout,
    area: Rect,
    header: &str,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    if area.width == 0 || area.height <= MAP_HEADER_ROWS {
        return;
    }
    for row in area.row..area.row + area.height {
        for col in area.col..area.col + area.width {
            grid.set_cell(
                row,
                col,
                " ",
                theme.fg,
                theme.float_bg,
                None,
                CellModifiers::NONE,
            );
        }
    }
    let heading = (theme.float_title_fg, theme.float_bg, CellModifiers::BOLD);
    let _ = put_text(grid, (area.row, area.col), header, area.width, heading);
    let rect = map_canvas(area);
    let size = (usize::from(rect.width), usize::from(rect.height));
    let canvas = Canvas {
        rect,
        placement: MapView::minimap_placement(map, size),
    };
    for link in map.links.iter().filter(|l| l.tree) {
        draw_tree_link(link, map, canvas, grid, theme);
    }
    for b in &map.boxes {
        draw_box(b, canvas, grid, theme);
    }
}

/// The tab's heading: the flow's title, then, on a group's own map, the
/// breadcrumb trail down to that group.
fn heading_text(snapshot: &FlowSnapshot, map: &MapLayout) -> String {
    let mut text = snapshot.display_title();
    if let Some(level) = &map.level {
        text.push_str(TRAIL_SEPARATOR);
        text.push_str(level);
    }
    text
}

/// What a click at screen `(col, row)` in the map tab hits.
#[must_use]
pub fn hit_test_map_tab<'a>(
    snapshot: &'a FlowSnapshot,
    map: &'a MapLayout,
    placement: MapPlacement,
    area: Rect,
    (col, row): (u16, u16),
) -> Option<FlowMapHit<'a>> {
    let rel_col = usize::from(col.checked_sub(area.col)?);
    if rel_col >= usize::from(area.width) {
        return None;
    }
    if row == area.row {
        let title_w = text_width(&heading_text(snapshot, map));
        let start = title_w + TITLE_PILLS_GAP;
        let width = usize::from(area.width).saturating_sub(start);
        return hit_test_filter_bar(snapshot, rel_col.checked_sub(start)?, width);
    }
    let canvas = map_canvas(area);
    let rel_row = usize::from(row.checked_sub(canvas.row)?);
    if rel_row >= usize::from(canvas.height) {
        return None;
    }
    let (x, y) = placement.to_map((rel_col, rel_row))?;
    map.hit_test(x, y).map(FlowMapHit::Node)
}

/// The color of the tab's title. The selected box's isn't for the map's own
/// background when boxes are blocks.
const fn heading_fg(theme: &UiTheme) -> Color {
    if theme.map.blocks {
        theme.fg
    } else {
        theme.map.selected_fg
    }
}

fn box_styles(b: &MapBox, paint: Paint, theme: &UiTheme) -> (Style, Style, Style) {
    let bg = paint.bg;
    let mut base_mods = CellModifiers::NONE;
    if b.selected {
        base_mods.insert(CellModifiers::MARKED);
    } else if b.dimmed {
        base_mods.insert(CellModifiers::DIM);
    }
    // Most nodes only explain, so theirs is gray and a color means something.
    // The line keeps the kind's color when the box is selected, so a risk
    // or a proof keeps its color while it is read.
    let line_fg = match b.kind {
        _ if b.dimmed => theme.plugin_fg(PluginRole::Muted),
        MapBoxKind::Group { tone, .. } => match tone {
            GroupTone::Plain => theme.map.group_fg,
            GroupTone::Ok => kind_color(FlowNodeKind::Tip, theme),
            GroupTone::Risk => kind_color(FlowNodeKind::Risk, theme),
        },
        MapBoxKind::More | MapBoxKind::Open | MapBoxKind::Node(FlowNodeKind::Explain) => {
            theme.plugin_fg(PluginRole::Muted)
        }
        MapBoxKind::Node(kind) => kind_color(kind, theme),
    };
    let title = if b.selected {
        (
            theme.map.selected_fg,
            bg,
            CellModifiers::BOLD | CellModifiers::MARKED,
        )
    } else {
        // Bold tells the title from the line under it.
        let bold = if b.note.is_empty() {
            CellModifiers::NONE
        } else {
            CellModifiers::BOLD
        };
        (theme.fg, bg, base_mods | bold)
    };
    let body = (paint.ink.plain(theme), bg, base_mods);
    ((line_fg, bg, base_mods), title, body)
}

fn draw_box(b: &MapBox, canvas: Canvas, grid: &mut CellGrid, theme: &UiTheme) {
    let paint = Paint::new(b.selected, false, theme.map.node_bg, theme);
    let (line, title, body) = box_styles(b, paint, theme);
    let (bar, inset) = match paint.ink {
        Ink::Styled => (BOX_LINE, TEXT_INSET),
        Ink::Calm | Ink::Block(_) => (BLOCK_BAR, BLOCK_TEXT_INSET),
    };
    let border = if b.dimmed { BOX_LINE_DIMMED } else { bar };
    for dy in 0..b.height {
        for dx in 0..b.width {
            put(grid, canvas, (b.x + dx, b.y + dy), " ", line);
        }
        put(
            grid,
            canvas,
            (b.x, b.y + dy),
            border,
            (line.0, paint.bar_bg, line.2),
        );
    }
    let text_x = b.x + inset;
    let end = put_map_text(grid, canvas, (text_x, b.y), &b.title, title);
    if let MapBoxKind::Group { hidden, .. } = b.kind
        && hidden > 0
    {
        let mut count_mods = CellModifiers::BOLD;
        if b.selected {
            count_mods.insert(CellModifiers::MARKED);
        } else if b.dimmed {
            count_mods.insert(CellModifiers::DIM);
        }
        let count_fg = match paint.ink {
            Ink::Styled => theme.map.group_fg,
            ink => ink.plain(theme),
        };
        let count = (count_fg, line.1, count_mods);
        let _ = put_map_text(grid, canvas, (end, b.y), &hidden_label(hidden), count);
    }
    let mut at = text_x;
    for span in &b.note {
        let (fg, weight) = match (paint.ink, span.style) {
            (Ink::Styled, FlowStyle::Default) => (body.0, CellModifiers::NONE),
            (Ink::Styled, style) => (style_color(style, theme), CellModifiers::NONE),
            (ink, style) => ink.of(style, paint.bg, theme),
        };
        at = put_map_text(
            grid,
            canvas,
            (at, b.y + 1),
            &span.text,
            (fg, body.1, body.2 | weight),
        );
    }
    let first = b.y + 1 + usize::from(!b.note.is_empty());
    for (i, text) in b.body.iter().enumerate() {
        let _ = put_map_text(grid, canvas, (text_x, first + i), text, body);
    }
}

/// A tree link: right from the parent's middle row, along the column just
/// left of the child, then into the child with an arrow.
fn draw_tree_link(
    link: &MapLink,
    map: &MapLayout,
    canvas: Canvas,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let (Some(from), Some(to)) = (map.boxes.get(link.from), map.boxes.get(link.to)) else {
        return;
    };
    let (fg, mods) = if link.dimmed {
        (theme.plugin_fg(PluginRole::Muted), CellModifiers::DIM)
    } else {
        (theme.map.link_fg, CellModifiers::NONE)
    };
    let style = (fg, theme.bg, mods);
    let (start, row_from, row_to) = (from.x + from.width, from.middle_row(), to.middle_row());
    let Some(elbow) = to.x.checked_sub(LINK_ELBOW_OFFSET).filter(|&x| x >= start) else {
        return;
    };
    for x in start..elbow {
        put_pipe(grid, canvas, (x, row_from), PIPE_LEFT | PIPE_RIGHT, style);
    }
    let (top, bottom) = (row_from.min(row_to), row_from.max(row_to));
    for y in top..=bottom {
        let mut arms = 0;
        if y > top {
            arms |= PIPE_UP;
        }
        if y < bottom {
            arms |= PIPE_DOWN;
        }
        if y == row_from {
            arms |= PIPE_LEFT;
        }
        if y == row_to {
            arms |= PIPE_RIGHT;
        }
        put_pipe(grid, canvas, (elbow, y), arms, style);
    }
    for x in elbow + 1..to.x - 1 {
        put_pipe(grid, canvas, (x, row_to), PIPE_LEFT | PIPE_RIGHT, style);
    }
    put(grid, canvas, (to.x - 1, row_to), LINK_ARROW, style);
}

pub(super) const PIPE_UP: u8 = 0b0001;
pub(super) const PIPE_DOWN: u8 = 0b0010;
pub(super) const PIPE_LEFT: u8 = 0b0100;
pub(super) const PIPE_RIGHT: u8 = 0b1000;

/// Box-drawing pipe glyphs indexed by `PIPE_UP | PIPE_DOWN | PIPE_LEFT | PIPE_RIGHT`.
pub(super) const PIPE_GLYPHS: [Option<&str>; 16] = [
    None,
    Some("│"),
    Some("│"),
    Some("│"),
    Some("─"),
    Some("┘"),
    Some("┐"),
    Some("┤"),
    Some("─"),
    Some("└"),
    Some("┌"),
    Some("├"),
    Some("─"),
    Some("┴"),
    Some("┬"),
    Some("┼"),
];

/// The arms of the pipe glyph `glyph`, read back from the grid. A glyph
/// that stands for several masks (`│`, `─`) reads as its full line.
fn pipe_arms(glyph: &str) -> u8 {
    match glyph {
        "│" => PIPE_UP | PIPE_DOWN,
        "─" => PIPE_LEFT | PIPE_RIGHT,
        _ => PIPE_GLYPHS
            .iter()
            .position(|&g| g == Some(glyph))
            .and_then(|i| u8::try_from(i).ok())
            .unwrap_or(0),
    }
}

/// Merges `arms` with the pipe already at map cell `(x, y)`, so tees and
/// crossings stay connected whatever order the links draw in.
pub(super) fn put_pipe(
    grid: &mut CellGrid,
    canvas: Canvas,
    (x, y): (usize, usize),
    arms: u8,
    style: Style,
) {
    let Some((row, col)) = canvas.cell(x, y) else {
        return;
    };
    let existing = grid
        .get(row, col)
        .map_or(0, |cell| pipe_arms(grid.resolve_grapheme(&cell.grapheme)));
    if let Some(glyph) = PIPE_GLYPHS[usize::from(existing | arms)] {
        grid.set_cell(row, col, glyph, style.0, style.1, None, style.2);
    }
}

pub(super) fn put(
    grid: &mut CellGrid,
    canvas: Canvas,
    (x, y): (usize, usize),
    glyph: &str,
    style: Style,
) {
    if let Some((row, col)) = canvas.cell(x, y) {
        grid.set_cell(row, col, glyph, style.0, style.1, None, style.2);
    }
}

/// Puts `text` from map cell `(x, y)`; returns the map column after it.
pub(super) fn put_map_text(
    grid: &mut CellGrid,
    canvas: Canvas,
    (x, y): (usize, usize),
    text: &str,
    style: Style,
) -> usize {
    let mut at = x;
    for g in sanitize_text(text).graphemes(true) {
        let w = UnicodeWidthStr::width(g);
        if w == 0 {
            continue;
        }
        put(grid, canvas, (at, y), g, style);
        at += w;
    }
    at
}

/// Puts `text` at screen `(row, col)`, at most `max` cells; returns its
/// width.
pub(super) fn put_text(
    grid: &mut CellGrid,
    (row, col): (u16, u16),
    text: &str,
    max: u16,
    style: Style,
) -> usize {
    let mut used = 0usize;
    for g in sanitize_text(text).graphemes(true) {
        let w = UnicodeWidthStr::width(g);
        if w == 0 {
            continue;
        }
        if used + w > usize::from(max) {
            break;
        }
        let c = col + u16::try_from(used).unwrap_or(u16::MAX);
        grid.set_cell(row, c, g, style.0, style.1, None, style.2);
        used += w;
    }
    used
}
