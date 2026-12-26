//! The links between the cards of a map, and the shapes of the map behind
//! it. Links are gathered cell by cell first, so that one that matters
//! (a style, or two cards linked to each other) is drawn whole over the
//! plain ones it shares a line with.

use std::collections::BTreeMap;

use ruvi_core::flow::FlowStyle;
use ruvi_core::flow::map::{CARD_COLUMN_GAP, MapBox, MapLayout, MapLink};
use unicode_width::UnicodeWidthStr;

use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::render::{UiTheme, mix};

use super::layers::style_color;
use super::map::{Canvas, PIPE_DOWN, PIPE_GLYPHS, PIPE_LEFT, PIPE_RIGHT, PIPE_UP, put};

/// How far the shapes behind a map are from its background to a card's, in
/// thousandths.
const SHADOW_STRENGTH: u16 = 560;

/// The pipe glyphs of a link with a style, indexed like [`PIPE_GLYPHS`].
const HEAVY_GLYPHS: [Option<&str>; 16] = [
    None,
    Some("┃"),
    Some("┃"),
    Some("┃"),
    Some("━"),
    Some("┛"),
    Some("┓"),
    Some("┫"),
    Some("━"),
    Some("┗"),
    Some("┏"),
    Some("┣"),
    Some("━"),
    Some("┻"),
    Some("┳"),
    Some("╋"),
];

/// Which link shows where several share a cell.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    Plain,
    Styled,
    BetweenCards,
}

#[derive(Clone, Copy)]
struct Pipe {
    rank: Rank,
    arms: u8,
    color: Color,
}

/// The cells of the links of one map.
#[derive(Default)]
struct Pipes(BTreeMap<(usize, usize), Pipe>);

impl Pipes {
    /// Adds `new` at map cell `at`. Links of one rank join there; else the
    /// higher rank has the cell.
    fn add(&mut self, at: (usize, usize), new: Pipe) {
        let pipe = self.0.entry(at).or_insert(new);
        if new.rank > pipe.rank {
            *pipe = new;
        } else if new.rank == pipe.rank {
            pipe.arms |= new.arms;
            pipe.color = new.color;
        }
    }

    /// The path of one link: straight up or down in one column, behind the
    /// cards between them; else out of a side of `from` and up or down the
    /// gap beside it.
    fn link(&mut self, from: &MapBox, to: &MapBox, rank: Rank, color: Color) {
        let mut put = |at, arms| self.add(at, Pipe { rank, arms, color });
        let (row_from, row_to) = (from.middle_row(), to.middle_row());
        let (top, bottom) = (row_from.min(row_to), row_from.max(row_to));
        if from.x == to.x {
            let x = from.x + from.width / 2;
            for y in top..=bottom {
                put((x, y), PIPE_UP | PIPE_DOWN);
            }
            return;
        }
        let (start, end) = between(from, to);
        let sides = PIPE_LEFT | PIPE_RIGHT;
        if row_from == row_to {
            for x in start..end {
                put((x, row_from), sides);
            }
            return;
        }
        let right = to.x > from.x;
        // One turn for all the links of a side, so they share the line.
        let turn = if right {
            start + CARD_COLUMN_GAP / 2
        } else {
            end - CARD_COLUMN_GAP / 2
        };
        for x in (start..end).filter(|x| *x != turn) {
            let beside_from = (x < turn) == right;
            put((x, if beside_from { row_from } else { row_to }), sides);
        }
        let (from_arm, to_arm) = if right {
            (PIPE_LEFT, PIPE_RIGHT)
        } else {
            (PIPE_RIGHT, PIPE_LEFT)
        };
        for y in top..=bottom {
            let arm = |has: bool, arm: u8| if has { arm } else { 0 };
            let arms = arm(y > top, PIPE_UP)
                | arm(y < bottom, PIPE_DOWN)
                | arm(y == row_from, from_arm)
                | arm(y == row_to, to_arm);
            put((turn, y), arms);
        }
    }
}

/// The columns between two cards, from the end of the left one to the start
/// of the right one.
fn between(a: &MapBox, b: &MapBox) -> (usize, usize) {
    let (left, right) = if a.x < b.x { (a, b) } else { (b, a) };
    (left.x + left.width, right.x)
}

/// The two cards of `link`.
fn ends<'a>(map: &'a MapLayout, link: &MapLink) -> Option<(&'a MapBox, &'a MapBox)> {
    Some((map.boxes.get(link.from)?, map.boxes.get(link.to)?))
}

const fn link_color(style: FlowStyle, theme: &UiTheme) -> Color {
    match style {
        FlowStyle::Default | FlowStyle::Muted => theme.map.link_fg,
        style => style_color(style, theme),
    }
}

/// The background under map cell `at`, which a link keeps.
fn background(grid: &CellGrid, canvas: Canvas, (x, y): (usize, usize), theme: &UiTheme) -> Color {
    let cell = canvas.cell(x, y).and_then(|(row, col)| grid.get(row, col));
    cell.map_or(theme.bg, |cell| cell.bg)
}

/// Draws the links of `map`.
pub(super) fn draw_links(map: &MapLayout, canvas: Canvas, grid: &mut CellGrid, theme: &UiTheme) {
    let mut pipes = Pipes::default();
    for link in &map.links {
        let Some((from, to)) = ends(map, link) else {
            continue;
        };
        let rank = match link.style {
            _ if !link.tree => Rank::BetweenCards,
            FlowStyle::Default | FlowStyle::Muted => Rank::Plain,
            _ => Rank::Styled,
        };
        pipes.link(from, to, rank, link_color(link.style, theme));
    }
    for (at, pipe) in pipes.0 {
        let glyphs = if pipe.rank == Rank::Plain {
            PIPE_GLYPHS
        } else {
            HEAVY_GLYPHS
        };
        if let Some(glyph) = glyphs[usize::from(pipe.arms)] {
            let bg = background(grid, canvas, at, theme);
            put(
                grid,
                canvas,
                at,
                glyph,
                (pipe.color, bg, CellModifiers::NONE),
            );
        }
    }
}

/// Writes the label of each link between two cards under its line, clear of
/// both.
pub(super) fn draw_labels(map: &MapLayout, canvas: Canvas, grid: &mut CellGrid, theme: &UiTheme) {
    for link in map.links.iter().filter(|l| !l.tree) {
        let (Some(label), Some((from, to))) = (&link.label, ends(map, link)) else {
            continue;
        };
        let (start, end) = if from.x == to.x {
            (from.x, from.x + from.width)
        } else {
            between(from, to)
        };
        let upper = if from.y <= to.y { from } else { to };
        let y = upper.y + upper.height + usize::from(from.y == to.y);
        let wide = label.as_str().width();
        let last = map.width.saturating_sub(wide);
        let x = usize::midpoint(start, end)
            .saturating_sub(wide / 2)
            .min(last);
        let style = (link_color(link.style, theme), theme.bg, CellModifiers::NONE);
        super::map::put_map_text(grid, canvas, (x, y), label, style);
    }
}

/// A color `permille` thousandths of the way from the map's background to a
/// card's. The background can be the terminal's own, which has no known
/// color; a float's stands for it then.
pub(super) const fn faint(theme: &UiTheme, permille: u16) -> Color {
    let from = match theme.bg {
        Color::Rgb(..) => theme.bg,
        _ => theme.float_bg,
    };
    mix(from, theme.map.node_bg, permille)
}

/// Draws the cards of the map behind this one as faint shapes.
pub(super) fn draw_shapes(map: &MapLayout, canvas: Canvas, grid: &mut CellGrid, theme: &UiTheme) {
    let bg = faint(theme, SHADOW_STRENGTH);
    let (left, top) = canvas.origin();
    let rect = canvas.rect;
    for shape in &map.behind {
        for row in 0..rect.height {
            for col in 0..rect.width {
                let x = isize::from(col.cast_signed()) - left;
                let y = isize::from(row.cast_signed()) - top;
                if shape.holds(x, y) {
                    let at = (rect.row + row, rect.col + col);
                    grid.set_cell(at.0, at.1, " ", theme.fg, bg, None, CellModifiers::NONE);
                }
            }
        }
    }
}
