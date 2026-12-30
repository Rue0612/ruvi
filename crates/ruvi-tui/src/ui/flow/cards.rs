//! The [`FlowLayout::Around`](ruvi_core::flow::FlowLayout) map: one line of
//! text on top, the cards and their links, and the keys at the bottom. Every
//! color comes from the theme (AGENTS.md rule 4).

use ruvi_core::flow::map::{MapBox, MapBoxKind, MapLayout, MapPlacement, has_top_row};
use ruvi_core::flow::{FlowBorder, FlowCardState, FlowLayout, FlowSpan, FlowStyle};
use ruvi_core::layout::Rect;
use unicode_width::UnicodeWidthStr;

use crate::ui::PluginRole;
use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::render::UiTheme;

use super::board::draw_headings;
use super::card_contrast::muted_on;
use super::card_detail::{draw_captions, draw_detail};
use super::card_folder::{draw_plain, draw_tab, folder_tint};
use super::card_keys::{draw_keys, draw_legend};
use super::card_links::{draw_labels, draw_links, draw_shapes, faint};
use super::card_more::draw_more;
use super::card_moving::{MovingCard, draw_moving};
use super::card_pen::Pen;
use super::card_text::{draw_line, title_rows};
use super::grid_links::{draw_grid_links, draw_line_key, draw_part_links};
use super::layers::style_color;
use super::map::{Canvas, MAP_HEADER_ROWS, Style, clear, put};
use super::views::{ViewNames, WaitingCards, draw_first_row};

/// Rows of the tab below the cards: the keys.
pub(super) const KEYS_ROWS: u16 = 1;
/// Empty columns at both ends of the first and last row.
pub(super) const EDGE: u16 = 1;
/// Empty columns between two keys.
pub(super) const KEY_GAP: usize = 3;
/// The bar on the left of a card with no border.
pub(super) const BAR: &str = "▎";
/// Between the steps of the trail to a hub's own map.
pub(super) const TRAIL_SEPARATOR: &str = " › ";
/// Empty columns between a title and the status at its right end.
const STATUS_GAP: usize = 1;
/// How far the background of a muted card is from the map's to a card's, in
/// thousandths.
const FAINT_CARD: u16 = 800;
/// Column of the label in the top border.
const LABEL_COL: usize = 2;

/// Corners from the top left, clockwise, then the horizontal and vertical
/// line of a border.
const fn glyphs(border: FlowBorder) -> Option<[&'static str; 6]> {
    match border {
        FlowBorder::None | FlowBorder::Folder => None,
        FlowBorder::Double => Some(["╔", "╗", "╝", "╚", "═", "║"]),
        FlowBorder::Rounded => Some(["╭", "╮", "╯", "╰", "─", "│"]),
        FlowBorder::Dashed => Some(["┌", "┐", "┘", "└", "╌", "┆"]),
        FlowBorder::Square => Some(["┌", "┐", "┘", "└", "─", "│"]),
    }
}

/// The part of `area` the cards take.
#[must_use]
pub const fn cards_canvas(area: Rect) -> Rect {
    Rect {
        row: area.row + MAP_HEADER_ROWS,
        height: area.height.saturating_sub(MAP_HEADER_ROWS + KEYS_ROWS),
        ..area
    }
}

/// What the tab shows around the cards.
#[derive(Clone, Copy, Debug)]
pub struct CardsFrame<'a> {
    /// The map's title, first step of the trail to a hub's own map.
    pub title: &'a str,
    /// The line on top of the whole map.
    pub summary: &'a [FlowSpan],
    /// Keys and what they do.
    pub keys: &'a [(String, String)],
    /// Cards on their way to their places, with how many columns and rows
    /// from them they show. No line is drawn until they arrive.
    pub gliding: &'a [GlidingCard],
    /// The cards on their way from one view of the flow to another, which
    /// show in place of the map's own.
    pub moving: Option<&'a [MovingCard]>,
    /// The ways to see the flow, when it has several.
    pub views: Option<&'a ViewNames>,
    /// The cards that wait for the user.
    pub waiting: Option<&'a WaitingCards>,
}

/// A card's id, and how many columns and rows from its place it shows.
pub type GlidingCard = (String, (isize, isize));

pub(super) fn text_color(style: FlowStyle, theme: &UiTheme) -> Color {
    match style {
        FlowStyle::Default => theme.fg,
        style => style_color(style, theme),
    }
}

/// Draws the cards of `map` in `area`, placed as `placement` says.
pub fn render_cards(
    map: &MapLayout,
    placement: MapPlacement,
    frame: CardsFrame<'_>,
    area: Rect,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    clear(grid, area, theme);
    let canvas = Canvas {
        rect: cards_canvas(area),
        placement,
    };
    draw_first_row(map, frame, area, grid, theme);
    let is_board = map.shape.is_board();
    if let Some(moving) = frame.moving {
        if is_board {
            draw_headings(map, canvas, grid, theme);
        }
        draw_moving(moving, CardPlace::on(map), canvas, grid, theme);
    } else {
        draw_at_rest(map, frame, (canvas, area), grid, theme);
    }
    draw_keys(frame.keys, area, grid, theme);
}

/// Draws the cards in their places, with what goes between and around them.
fn draw_at_rest(
    map: &MapLayout,
    frame: CardsFrame<'_>,
    (canvas, area): (Canvas, Rect),
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    match map.shape {
        FlowLayout::Grid => return draw_grid(map, frame, (canvas, area), grid, theme),
        FlowLayout::Modules => return draw_modules(map, frame, canvas, grid, theme),
        _ => {}
    }
    draw_shapes(map, canvas, grid, theme);
    let joints = frame.gliding.is_empty().then(|| {
        let joints = draw_links(map, canvas, grid, theme);
        draw_labels(map, canvas, grid, theme);
        joints
    });
    let is_board = map.shape.is_board();
    for b in &map.boxes {
        let canvas = on_the_way(&b.id, frame.gliding, canvas);
        draw_card((b, CardPlace::on(map)), canvas, grid, theme);
    }
    if let Some(joints) = joints {
        joints.draw(canvas, grid);
        if is_board {
            joints.draw_heads(canvas, grid, theme.bg);
        }
    }
    if is_board {
        draw_headings(map, canvas, grid, theme);
        draw_legend(map, frame.keys, area, grid, theme);
    } else {
        draw_more(map, canvas, grid, theme);
    }
}

/// Draws the cards of a [`FlowLayout::Grid`] map with the links of one.
fn draw_grid(
    map: &MapLayout,
    frame: CardsFrame<'_>,
    (canvas, area): (Canvas, Rect),
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    if frame.gliding.is_empty() {
        draw_grid_links(map, canvas, grid, theme);
    }
    for b in &map.boxes {
        let canvas = on_the_way(&b.id, frame.gliding, canvas);
        draw_card((b, CardPlace::Code), canvas, grid, theme);
    }
    draw_line_key(map, frame.keys, (canvas, area), grid, theme);
}

/// Draws the cards of a [`FlowLayout::Modules`] map: the open folder around
/// them, or the links and the explanation of one part.
fn draw_modules(
    map: &MapLayout,
    frame: CardsFrame<'_>,
    canvas: Canvas,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    if let Some(block) = &map.block {
        draw_card((block, CardPlace::Code), canvas, grid, theme);
    }
    let is_still = frame.gliding.is_empty();
    if !map.captions.is_empty() {
        if is_still {
            draw_part_links(map, canvas, grid, theme);
        }
        draw_detail(map, is_still, canvas, grid, theme);
        draw_captions(map, canvas, grid, theme);
    }
    for b in &map.boxes {
        let canvas = on_the_way(&b.id, frame.gliding, canvas);
        draw_card((b, CardPlace::Code), canvas, grid, theme);
    }
    draw_more(map, canvas, grid, theme);
}

/// `canvas` as card `id` sees it while it glides.
fn on_the_way(id: &str, gliding: &[GlidingCard], canvas: Canvas) -> Canvas {
    let Some((_, way)) = gliding.iter().find(|(card, _)| card == id) else {
        return canvas;
    };
    let (x, y) = canvas.placement.origin();
    Canvas {
        placement: MapPlacement::at((x - way.0, y - way.1)),
        ..canvas
    }
}

/// The id of the card at screen `(col, row)`.
#[must_use]
pub fn hit_test_cards(
    map: &MapLayout,
    placement: MapPlacement,
    area: Rect,
    (col, row): (u16, u16),
) -> Option<&str> {
    let canvas = cards_canvas(area);
    let at = (col.checked_sub(canvas.col)?, row.checked_sub(canvas.row)?);
    if at.0 >= canvas.width || at.1 >= canvas.height {
        return None;
    }
    let at = (usize::from(at.0), usize::from(at.1));
    if map.shape.is_board() && at.1 < map.head_rows() {
        return map.folders.hit_test(at.0, at.1);
    }
    let (x, y) = placement.to_map(at)?;
    map.hit_test(x, y)
}

/// The steps of a trail, the last one bright.
pub(super) fn trail_runs<'a>(trail: &'a [String], theme: &UiTheme) -> Vec<(&'a str, Color)> {
    let muted = muted_on(theme.bg, theme);
    let mut runs = Vec::new();
    if let Some((here, before)) = trail.split_last() {
        for title in before {
            runs.extend([(title.as_str(), muted), (TRAIL_SEPARATOR, muted)]);
        }
        runs.push((here.as_str(), theme.fg));
    }
    runs
}

/// The kind of map a card is drawn on.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CardPlace {
    Map,
    /// Its label and status have a row over its title.
    Board,
    /// The parts of a program. Without a style, their bar has no color: only
    /// where the user is has one.
    Code,
}

impl CardPlace {
    pub(super) const fn on(map: &MapLayout) -> Self {
        if map.has_top_rows() {
            Self::Board
        } else if map.shape.is_code() {
            Self::Code
        } else {
            Self::Map
        }
    }
}

/// Draws card `b`.
pub(super) fn draw_card(
    (b, place): (&MapBox, CardPlace),
    canvas: Canvas,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let Some(card) = &b.card else {
        return;
    };
    let is_board = place == CardPlace::Board;
    let border = glyphs(card.border);
    let folder = card.border == FlowBorder::Folder;
    let plain = folder && card.label.is_empty();
    let muted_card = b.dimmed || card.style == FlowStyle::Muted;
    // A folder holds things, as a group box does: without a style it has
    // that box's color.
    let color = match card.style {
        FlowStyle::Default if folder => theme.map.group_fg,
        FlowStyle::Default if place == CardPlace::Code => theme.plugin_fg(PluginRole::Muted),
        style => style_color(style, theme),
    };
    let bg = match (b.selected, border) {
        (true, _) => theme.map.selected_bg,
        (false, None) if b.kind == MapBoxKind::Open => faint(theme, FAINT_CARD),
        (false, None) if folder && !plain => folder_tint(color, theme),
        (false, None) if muted_card => faint(theme, FAINT_CARD),
        (false, None) => theme.map.node_bg,
        (false, Some(_)) => theme.bg,
    };
    let line = (color, bg, CellModifiers::NONE);
    if plain {
        draw_plain(b, bg, canvas, grid, theme);
        if b.kind == MapBoxKind::Open {
            return;
        }
    } else {
        fill(b, line, canvas, grid);
    }
    // Columns before the text and rows above it.
    // A card with more rows than it needs has its text in the middle ones.
    let under = b.height.saturating_sub(1 + card.lines.len());
    let spare = (b.height.saturating_sub(1) / 2).min(under);
    let is_tall = spare > 0 && border.is_none() && !folder && !is_board;
    let (indent, mut top) = if let Some(glyphs) = border {
        draw_border(b, glyphs, canvas, grid, line);
        (2, 1)
    } else if plain {
        // In the middle of what is under the tab.
        (2, 1 + b.height.saturating_sub(2) / 2)
    } else if folder {
        draw_tab(b, card, color, canvas, grid, theme);
        (2, 1)
    } else {
        let has_bar = b.kind != MapBoxKind::More;
        for dy in (0..b.height).filter(|_| has_bar) {
            put(grid, canvas, (b.x, b.y + dy), BAR, line);
        }
        if is_tall { (2, spare) } else { (1, 0) }
    };
    let left = b.x + indent;
    let mut pen = Pen {
        grid,
        canvas,
        at: (left, b.y + top),
        end: b.x + b.width
            - if border.is_some() || is_tall || plain {
                2
            } else {
                1
            },
        bg,
    };
    let end = pen.end;
    let has_top_row = is_board && has_top_row(b);
    if border.is_some() {
        draw_on_border(&mut pen, b, card, line.0, theme);
    } else {
        let label = if folder { "" } else { &card.label };
        let label_fg = if has_top_row {
            muted_on(bg, theme)
        } else {
            theme.fg
        };
        draw_beside_title(&mut pen, card, (label, label_fg), theme);
    }
    if has_top_row {
        top += 1;
        (pen.at, pen.end) = ((left, b.y + top), end);
    }
    let title_fg = if muted_card {
        muted_on(bg, theme)
    } else {
        theme.fg
    };
    // No marker: the card's background shows the selection, and without
    // colors its title is in reverse video.
    let title_weight = if b.selected {
        CellModifiers::BOLD | CellModifiers::MARKED
    } else {
        CellModifiers::NONE
    };
    let title = title_rows(&b.title, card, end - left, pen.end.saturating_sub(pen.at.0));
    for (row, text) in (b.y + top..).zip(&title) {
        pen.write(text, title_fg, title_weight);
        pen.at = (left, row + 1);
        pen.end = end;
    }
    for (row, spans) in (b.y + top + 1..).zip(&card.lines) {
        pen.at = (left, row);
        draw_line(&mut pen, spans, theme);
    }
}

/// Fills all of `b`.
fn fill(b: &MapBox, style: Style, canvas: Canvas, grid: &mut CellGrid) {
    for dy in 0..b.height {
        for dx in 0..b.width {
            put(grid, canvas, (b.x + dx, b.y + dy), " ", style);
        }
    }
}

/// The kind of a bordered card and its status, at both ends of the top
/// border.
fn draw_on_border(pen: &mut Pen<'_>, b: &MapBox, card: &FlowCardState, fg: Color, theme: &UiTheme) {
    let (title, end) = (pen.at, pen.end);
    pen.end = b.x + b.width - LABEL_COL;
    if let Some(status) = &card.status {
        let text = format!(" {} ", status.text);
        let start = pen.end.saturating_sub(text.as_str().width());
        pen.at = (start.max(b.x + LABEL_COL), b.y);
        let color = text_color(status.style, theme);
        pen.write(&text, color, CellModifiers::NONE);
        pen.end = start;
    }
    if !card.label.is_empty() {
        pen.at = (b.x + LABEL_COL, b.y);
        pen.write(&format!(" {} ", card.label), fg, CellModifiers::NONE);
    }
    (pen.at, pen.end) = (title, end);
}

/// The status of a card with no border at the right end of its first row,
/// and its kind before the title. Leaves the pen where the title goes.
fn draw_beside_title(
    pen: &mut Pen<'_>,
    card: &FlowCardState,
    (label, label_fg): (&str, Color),
    theme: &UiTheme,
) {
    let (left, row) = pen.at;
    if let Some(status) = &card.status {
        let start = pen.end.saturating_sub(status.text.as_str().width());
        pen.at.0 = start.max(left);
        let color = match status.style {
            FlowStyle::Muted => muted_on(pen.bg, theme),
            style => text_color(style, theme),
        };
        pen.write(&status.text, color, CellModifiers::NONE);
        pen.end = start.saturating_sub(STATUS_GAP).max(left);
        pen.at = (left, row);
    }
    if !label.is_empty() {
        pen.write(&format!("{label} "), label_fg, CellModifiers::NONE);
    }
}

fn draw_border(
    b: &MapBox,
    [top_left, top_right, bottom_right, bottom_left, across, down]: [&str; 6],
    canvas: Canvas,
    grid: &mut CellGrid,
    style: Style,
) {
    let (right, bottom) = (b.x + b.width - 1, b.y + b.height - 1);
    for x in b.x + 1..right {
        put(grid, canvas, (x, b.y), across, style);
        put(grid, canvas, (x, bottom), across, style);
    }
    for y in b.y + 1..bottom {
        put(grid, canvas, (b.x, y), down, style);
        put(grid, canvas, (right, y), down, style);
    }
    for (at, glyph) in [
        ((b.x, b.y), top_left),
        ((right, b.y), top_right),
        ((right, bottom), bottom_right),
        ((b.x, bottom), bottom_left),
    ] {
        put(grid, canvas, at, glyph, style);
    }
}

#[cfg(test)]
#[path = "cards_tests.rs"]
mod tests;
