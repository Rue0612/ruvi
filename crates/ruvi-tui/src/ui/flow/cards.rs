//! The [`FlowLayout::Around`](ruvi_core::flow::FlowLayout) map: one line of
//! text on top, the cards and their links, and the keys at the bottom. Every
//! color comes from the theme (AGENTS.md rule 4).

use ruvi_core::flow::map::{MapBox, MapLayout, MapPlacement, wrap_text};
use ruvi_core::flow::{FlowBorder, FlowCardState, FlowSpan, FlowStyle};
use ruvi_core::layout::Rect;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::ui::PluginRole;
use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::render::UiTheme;
use crate::ui::sanitize::sanitize_text;
use crate::ui::selection::SELECTION_MARKER;

use super::card_folder::{draw_tab, folder_tint};
use super::card_links::{draw_labels, draw_links, draw_shapes, faint};
use super::card_more::draw_more;
use super::layers::style_color;
use super::map::{Canvas, MAP_HEADER_ROWS, Style, clear, put, put_text};

/// Rows of the tab below the cards: the keys.
const KEYS_ROWS: u16 = 1;
/// Empty columns at both ends of the first and last row.
pub(super) const EDGE: u16 = 1;
/// Empty columns between two keys.
pub(super) const KEY_GAP: usize = 3;
/// The bar on the left of a card with no border.
const BAR: &str = "▎";
/// One filled cell of a progress bar.
const PROGRESS_FILLED: &str = "━";
/// One unfilled cell of a progress bar.
const PROGRESS_EMPTY: &str = "─";
/// Between the steps of the trail to a hub's own map.
const TRAIL_SEPARATOR: &str = " › ";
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
}

/// A card's id, and how many columns and rows from its place it shows.
pub type GlidingCard = (String, (isize, isize));

fn text_color(style: FlowStyle, theme: &UiTheme) -> Color {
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
    draw_header(map, frame, area, grid, theme);
    let canvas = Canvas {
        rect: cards_canvas(area),
        placement,
    };
    draw_shapes(map, canvas, grid, theme);
    let joints = frame.gliding.is_empty().then(|| {
        let joints = draw_links(map, canvas, grid, theme);
        draw_labels(map, canvas, grid, theme);
        joints
    });
    for b in &map.boxes {
        draw_card(b, on_the_way(&b.id, frame.gliding, canvas), grid, theme);
    }
    if let Some(joints) = joints {
        joints.draw(canvas, grid);
    }
    draw_more(map, canvas, grid, theme);
    draw_keys(frame.keys, area, grid, theme);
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
    let (x, y) = placement.to_map((usize::from(at.0), usize::from(at.1)))?;
    map.hit_test(x, y)
}

/// The steps of a trail, the last one bright.
pub(super) fn trail_runs<'a>(trail: &'a [String], theme: &UiTheme) -> Vec<(&'a str, Color)> {
    let muted = theme.plugin_fg(PluginRole::Muted);
    let mut runs = Vec::new();
    if let Some((here, before)) = trail.split_last() {
        for title in before {
            runs.extend([(title.as_str(), muted), (TRAIL_SEPARATOR, muted)]);
        }
        runs.push((here.as_str(), theme.fg));
    }
    runs
}

/// The summary, or the trail to the hub whose map this is.
fn draw_header(
    map: &MapLayout,
    frame: CardsFrame<'_>,
    area: Rect,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let muted = theme.plugin_fg(PluginRole::Muted);
    let mut runs: Vec<(&str, Color)> = Vec::new();
    if map.trail.len() > 1 {
        runs = trail_runs(&map.trail, theme);
    } else if let Some(level) = &map.level {
        runs.extend([(frame.title, muted), (TRAIL_SEPARATOR, muted)]);
        runs.push((level, theme.fg));
    } else {
        let summary = frame.summary.iter();
        runs.extend(summary.map(|s| (s.text.as_str(), text_color(s.style, theme))));
    }
    let mut col = area.col + EDGE;
    let end = area.col + area.width.saturating_sub(EDGE);
    for (text, fg) in runs {
        let style = (fg, theme.bg, CellModifiers::NONE);
        let used = put_text(grid, (area.row, col), text, end.saturating_sub(col), style);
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

/// The keys at the right end of the last row. When they don't all fit, the
/// first ones go.
fn draw_keys(keys: &[(String, String)], area: Rect, grid: &mut CellGrid, theme: &UiTheme) {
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
        }
    }
}

/// Text inside a card, cut with `…` at its end.
struct Pen<'a> {
    grid: &'a mut CellGrid,
    canvas: Canvas,
    at: (usize, usize),
    /// The column after the last one it may use.
    end: usize,
    bg: Color,
}

impl Pen<'_> {
    fn write(&mut self, text: &str, fg: Color, weight: CellModifiers) {
        let clean = sanitize_text(text);
        let style = (fg, self.bg, weight);
        let mut left = clean.as_ref().width();
        for g in clean.graphemes(true) {
            let cells = g.width();
            let room = self.end.saturating_sub(self.at.0);
            if cells == 0 || room == 0 {
                continue;
            }
            if left > room && cells + super::ELLIPSIS.width() > room {
                put(self.grid, self.canvas, self.at, super::ELLIPSIS, style);
                self.at.0 = self.end;
                return;
            }
            put(self.grid, self.canvas, self.at, g, style);
            self.at.0 += cells;
            left -= cells;
        }
    }
}

fn draw_card(b: &MapBox, canvas: Canvas, grid: &mut CellGrid, theme: &UiTheme) {
    let Some(card) = &b.card else {
        return;
    };
    let border = glyphs(card.border);
    let folder = card.border == FlowBorder::Folder;
    let muted_card = card.style == FlowStyle::Muted;
    // A folder holds things, as a group box does: without a style it has
    // that box's color.
    let color = match card.style {
        FlowStyle::Default if folder => theme.map.group_fg,
        style => style_color(style, theme),
    };
    let bg = match (b.selected, border) {
        (true, _) => theme.map.selected_bg,
        (false, None) if folder => folder_tint(color, theme),
        (false, None) if muted_card => faint(theme, FAINT_CARD),
        (false, None) => theme.map.node_bg,
        (false, Some(_)) => theme.bg,
    };
    let line = (color, bg, CellModifiers::NONE);
    for dy in 0..b.height {
        for dx in 0..b.width {
            put(grid, canvas, (b.x + dx, b.y + dy), " ", line);
        }
    }
    // Columns before the text and rows above it.
    let (indent, top) = if let Some(glyphs) = border {
        draw_border(b, glyphs, canvas, grid, line);
        (2, 1)
    } else if folder {
        draw_tab(b, card, color, canvas, grid, theme);
        (2, 1)
    } else {
        for dy in 0..b.height {
            put(grid, canvas, (b.x, b.y + dy), BAR, line);
        }
        (1, 0)
    };
    let left = b.x + indent;
    let mut pen = Pen {
        grid,
        canvas,
        at: (left, b.y + top),
        end: b.x + b.width - if border.is_some() { 2 } else { 1 },
        bg,
    };
    let end = pen.end;
    if border.is_some() {
        draw_on_border(&mut pen, b, card, line.0, theme);
        if b.selected {
            pen.write(SELECTION_MARKER, theme.dialog_key_fg, CellModifiers::BOLD);
        }
    } else {
        let label = if folder { "" } else { &card.label };
        draw_beside_title(&mut pen, card, label, b.selected, theme);
    }
    let title_fg = if muted_card {
        theme.plugin_fg(PluginRole::Muted)
    } else {
        theme.fg
    };
    let title_weight = if b.selected {
        CellModifiers::BOLD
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

/// One line under a title. A bar takes the room the texts after it leave.
fn draw_line(pen: &mut Pen<'_>, spans: &[FlowSpan], theme: &UiTheme) {
    for (at, span) in spans.iter().enumerate() {
        let texts = spans[at..].iter().map(|s| sanitize_text(&s.text));
        let after: usize = texts.map(|text| text.as_ref().width()).sum();
        let free = pen.end.saturating_sub(pen.at.0 + after);
        if let Some(progress) = span.progress {
            let filled = progress.filled(free);
            let done = style_color(FlowStyle::Ok, theme);
            pen.write(&PROGRESS_FILLED.repeat(filled), done, CellModifiers::BOLD);
            let left = PROGRESS_EMPTY.repeat(free - filled);
            pen.write(&left, theme.indent_scope_fg, CellModifiers::NONE);
        } else if span.right {
            pen.at.0 += free;
        }
        pen.write(
            &span.text,
            text_color(span.style, theme),
            CellModifiers::NONE,
        );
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
    label: &str,
    selected: bool,
    theme: &UiTheme,
) {
    let (left, row) = pen.at;
    if let Some(status) = &card.status {
        let start = pen.end.saturating_sub(status.text.as_str().width());
        pen.at.0 = start.max(left);
        let color = text_color(status.style, theme);
        pen.write(&status.text, color, CellModifiers::NONE);
        pen.end = start.saturating_sub(STATUS_GAP).max(left);
        pen.at = (left, row);
    }
    if selected {
        pen.write(SELECTION_MARKER, theme.dialog_key_fg, CellModifiers::BOLD);
    }
    if !label.is_empty() {
        pen.write(&format!("{label} "), theme.fg, CellModifiers::NONE);
    }
}

/// The title of a card with `first` columns beside its label and status, and
/// `room` in the rows under it. One that doesn't fgoes on in the empty
/// lines at the top of the card.
fn title_rows(title: &str, card: &FlowCardState, room: usize, first: usize) -> Vec<String> {
    let empty = card.lines.iter().take_while(|line| line.is_empty()).count();
    let mut rows = wrap_text(title, first.min(room).max(1));
    if rows.len() < 2 || empty == 0 {
        return vec![title.to_owned()];
    }
    // What the last row can't hold is cut there.
    let last = rows.split_off(empty.min(rows.len() - 1)).join(" ");
    rows.push(last);
    rows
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
