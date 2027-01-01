//! The links between the cards of a map, and the shapes of the map behind
//! it. Links are gathered cell by cell first, so that one that matters
//! (a style, or two cards linked to each other) is drawn whole over the
//! plain ones it shares a line with.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use ruvi_core::flow::map::{CARD_COLUMN_GAP, MapBox, MapLayout, MapLink, MapShape};
use ruvi_core::flow::{FlowBorder, FlowStyle};
use unicode_width::UnicodeWidthStr;

use crate::ui::grid::{CellGrapheme, CellGrid, CellModifiers, Color};
use crate::ui::render::{UiTheme, mix};

use super::card_joints::{Joints, Side};
use super::card_links_cache::resolve_links;
use super::card_route::ALL_LOOKS;
use super::layers::style_color;
use super::map::{Canvas, PIPE_DOWN, PIPE_GLYPHS, PIPE_LEFT, PIPE_RIGHT, PIPE_UP, put};

/// How far the shapes behind a map are from its background to a card's, in
/// thousandths.
pub(super) const SHADOW_STRENGTH: u16 = 560;

/// How many rows a label may move down to be clear of lines.
const LABEL_ROWS: usize = 3;

/// The pipe glyphs of a link with a style, indexed like [`PIPE_GLYPHS`].
pub(super) const HEAVY_GLYPHS: [Option<&str>; 16] = [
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
pub(super) enum Rank {
    Plain,
    Styled,
    BetweenCards,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Pipe {
    pub(super) rank: Rank,
    pub(super) arms: u8,
    pub(super) color: Color,
    /// The arms of a plain line this one covers.
    pub(super) under: u8,
}

/// Where the columns of cards of a map start and end.
#[derive(Clone)]
pub(super) struct Gaps {
    starts: BTreeSet<usize>,
    ends: BTreeSet<usize>,
}

impl Gaps {
    fn new(map: &MapLayout) -> Self {
        Self {
            starts: map.boxes.iter().map(|b| b.x).collect(),
            ends: map.boxes.iter().map(|b| b.x + b.width).collect(),
        }
    }

    /// The column where links that go `right` (or left) to `to` turn up or
    /// down: the same one for all of them, so they share the line. It is in
    /// the gap beside `to`, since columns before that may have cards in its
    /// row.
    fn turn(&self, to: &MapBox, right: bool) -> usize {
        let end = to.x + to.width;
        let gap = if right {
            let before = self.ends.range(..=to.x).next_back();
            to.x - before.unwrap_or(&to.x)
        } else {
            let after = self.starts.range(end..).next();
            after.unwrap_or(&end) - end
        };
        let gap = gap.min(CARD_COLUMN_GAP);
        if right {
            to.x - gap.div_ceil(2)
        } else {
            end + gap.saturating_sub(1) / 2
        }
    }
}

/// The cells of the links of one map.
pub(super) struct Pipes<'a> {
    pub(super) cells: BTreeMap<(usize, usize), Pipe>,
    gaps: Gaps,
    pub(super) boxes: &'a [MapBox],
    /// The columns and rows of the map.
    pub(super) size: (usize, usize),
    /// [`MapLayout::line_detour`].
    pub(super) detour: usize,
    /// Where a link meets a card.
    pub(super) joints: Joints,
    /// How much more searching for paths there is time for.
    pub(super) looks: usize,
}

impl<'a> Pipes<'a> {
    /// The same lines, to try a group on.
    pub(super) fn copy(&self) -> Self {
        Self {
            cells: self.cells.clone(),
            gaps: self.gaps.clone(),
            boxes: self.boxes,
            size: self.size,
            detour: self.detour,
            joints: self.joints.clone(),
            looks: self.looks,
        }
    }

    pub(super) fn new(map: &'a MapLayout) -> Self {
        Self {
            cells: BTreeMap::new(),
            gaps: Gaps::new(map),
            boxes: &map.boxes,
            size: (map.width, map.height),
            detour: map.line_detour,
            joints: Joints::default(),
            looks: ALL_LOOKS,
        }
    }

    /// Rebuilds a [`Pipes`] handle from cached base state for routing
    /// selected-card overlays without rescanning boxes or column gaps.
    pub(super) fn from_cached(
        map: &'a MapLayout,
        cells: BTreeMap<(usize, usize), Pipe>,
        joints: Joints,
        gaps: Gaps,
    ) -> Self {
        Self {
            cells,
            gaps,
            boxes: &map.boxes,
            size: (map.width, map.height),
            detour: map.line_detour,
            joints,
            looks: ALL_LOOKS,
        }
    }

    /// Splits a populated [`Pipes`] into its reusable cached parts.
    pub(super) fn into_parts(self) -> (BTreeMap<(usize, usize), Pipe>, Joints, Gaps) {
        (self.cells, self.joints, self.gaps)
    }

    /// Adds `new` at map cell `at`. Links of one rank join there; else the
    /// higher rank has the cell.
    pub(super) fn add(&mut self, at: (usize, usize), new: Pipe) {
        let pipe = self.cells.entry(at).or_insert(new);
        if new.rank > pipe.rank {
            let under = if pipe.rank == Rank::Plain {
                pipe.arms
            } else {
                pipe.under
            };
            *pipe = Pipe { under, ..new };
        } else if new.rank == pipe.rank {
            pipe.arms |= new.arms;
            pipe.color = new.color;
        }
    }

    /// The path of one link: straight up or down in one column, behind the
    /// cards between them. Between cards on a diagonal, one corner, unless a
    /// card is in the way. Else out of a side of `from` and up or down the
    /// gap beside it.
    pub(super) fn link(&mut self, from: &MapBox, to: &MapBox, rank: Rank, color: Color) {
        if from.x != to.x && self.one_corner(from, to, rank, color) {
            return;
        }
        let right = to.x > from.x;
        let turn = self.gaps.turn(to, right);
        if from.x != to.x {
            let (left, after) = if right { (from, to) } else { (to, from) };
            let (left_row, after_row) = side_rows(left, after);
            self.joints.add(left, left_row, Side::Right, rank, color);
            self.joints.add(after, after_row, Side::Left, rank, color);
        }
        let under = 0;
        let mut put = |at, arms| {
            let pipe = Pipe {
                rank,
                arms,
                color,
                under,
            };
            self.add(at, pipe);
        };
        let (row_from, row_to) = side_rows(from, to);
        let (top, bottom) = (row_from.min(row_to), row_from.max(row_to));
        if from.x == to.x {
            let x = from.x + from.width / 2;
            for y in top..=bottom {
                put((x, y), PIPE_UP | PIPE_DOWN);
            }
            let (upper, lower) = if row_from < row_to {
                (from, to)
            } else {
                (to, from)
            };
            self.joints.add(upper, x, Side::Below, rank, color);
            self.joints.add(lower, x, Side::Above, rank, color);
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

/// Whether card `b` has a cell in these columns and rows.
pub(super) fn covers(
    b: &MapBox,
    (left, right): (usize, usize),
    (top, bottom): (usize, usize),
) -> bool {
    b.x <= right && left < b.x + b.width && b.y <= bottom && top < b.y + b.height
}

impl Pipes<'_> {
    /// Draws the link with one corner: out of the top or bottom of one card
    /// and into the side of the other, which is the folder if one of them
    /// is, else `to`. Says whether it could.
    fn one_corner(&mut self, from: &MapBox, to: &MapBox, rank: Rank, color: Color) -> bool {
        let folder = |b: &MapBox| {
            let card = b.card.as_ref();
            card.is_some_and(|c| c.border == FlowBorder::Folder)
        };
        let (out, into) = if folder(from) && !folder(to) {
            (to, from)
        } else {
            (from, to)
        };
        let x = out.x + out.width / 2;
        let row = into.middle_row();
        let right = x < into.x;
        let up = row < out.y;
        if (!right && x < into.x + into.width) || (!up && row < out.y + out.height) {
            return false;
        }
        let columns = if right {
            (x, into.x - 1)
        } else {
            (into.x + into.width, x)
        };
        let rows = if up {
            (row, out.y - 1)
        } else {
            (out.y + out.height, row)
        };
        let blocked = self.boxes.iter().any(|b| {
            b.id != out.id
                && b.id != into.id
                && (covers(b, (x, x), rows) || covers(b, columns, (row, row)))
        });
        if blocked {
            return false;
        }
        let pipe = |arms| Pipe {
            rank,
            arms,
            color,
            under: 0,
        };
        for y in rows.0..=rows.1 {
            if y != row {
                self.add((x, y), pipe(PIPE_UP | PIPE_DOWN));
            }
        }
        let back = if up { PIPE_DOWN } else { PIPE_UP };
        let ahead = if right { PIPE_RIGHT } else { PIPE_LEFT };
        self.add((x, row), pipe(back | ahead));
        for at in columns.0..=columns.1 {
            if at != x {
                self.add((at, row), pipe(PIPE_LEFT | PIPE_RIGHT));
            }
        }
        let (leaves, enters) = match (up, right) {
            (true, true) => (Side::Above, Side::Left),
            (true, false) => (Side::Above, Side::Right),
            (false, true) => (Side::Below, Side::Left),
            (false, false) => (Side::Below, Side::Right),
        };
        self.joints.add(out, x, leaves, rank, color);
        self.joints.add(into, row, enters, rank, color);
        true
    }
}

/// The rows where a link leaves `a` and meets `b` by their sides: their
/// middles, or one row for both when the middle of one is beside the other,
/// so that the line is straight.
fn side_rows(a: &MapBox, b: &MapBox) -> (usize, usize) {
    let beside = |row: usize, card: &MapBox| (card.y..card.y + card.height).contains(&row);
    let (first, second) = (a.middle_row(), b.middle_row());
    let (short, long) = if a.height <= b.height {
        (first, b)
    } else {
        (second, a)
    };
    if a.x != b.x && beside(short, long) {
        (short, short)
    } else {
        (first, second)
    }
}

/// The columns between two cards, from the end of the left one to the start
/// of the right one.
fn between(a: &MapBox, b: &MapBox) -> (usize, usize) {
    let (left, right) = if a.x < b.x { (a, b) } else { (b, a) };
    (left.x + left.width, right.x)
}

/// The two cards of `link`.
pub(super) fn ends<'a>(map: &'a MapLayout, link: &MapLink) -> Option<(&'a MapBox, &'a MapBox)> {
    Some((map.boxes.get(link.from)?, map.boxes.get(link.to)?))
}

pub(super) const fn link_color(style: FlowStyle, theme: &UiTheme) -> Color {
    match style {
        FlowStyle::Default | FlowStyle::Muted => theme.map.link_fg,
        style => style_color(style, theme),
    }
}

const fn link_label_color(style: FlowStyle, theme: &UiTheme) -> Color {
    match style {
        FlowStyle::Default => theme.fg,
        FlowStyle::Muted => theme.indent_scope_fg,
        style => style_color(style, theme),
    }
}

/// The background under map cell `at`, which a link keeps.
fn background(grid: &CellGrid, canvas: Canvas, (x, y): (usize, usize), theme: &UiTheme) -> Color {
    let cell = canvas.cell(x, y).and_then(|(row, col)| grid.get(row, col));
    cell.map_or(theme.bg, |cell| cell.bg)
}

/// Draws the links of `map`.
pub(super) fn draw_links(
    map: &MapLayout,
    canvas: Canvas,
    grid: &mut CellGrid,
    theme: &UiTheme,
) -> Rc<Joints> {
    let (cells, joints) = resolve_links(map, theme);
    for (&at, &pipe) in cells.as_ref() {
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
    joints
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
        let style = (
            link_label_color(link.style, theme),
            theme.bg,
            CellModifiers::NONE,
        );
        // Under a line that runs where the label would go.
        let free = |y: usize| {
            (x..x + wide).all(|x| {
                let cell = canvas.cell(x, y).and_then(|(row, col)| grid.get(row, col));
                let along =
                    |g: &CellGrapheme| matches!(g, CellGrapheme::Inline(g) if matches!(g.as_str(), "━" | "─"));
                cell.is_none_or(|cell| !along(&cell.grapheme))
            })
        };
        let y = (y..y + LABEL_ROWS).find(|&y| free(y)).unwrap_or(y);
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

/// Whether `card` hides a part of `shape`. The rest of it would look like a
/// piece of the card.
fn is_under(shape: &MapShape, card: &MapBox) -> bool {
    let (x, y) = (card.x.cast_signed(), card.y.cast_signed());
    x < shape.x + shape.width.cast_signed()
        && y < shape.y + shape.height.cast_signed()
        && shape.x < x + card.width.cast_signed()
        && shape.y < y + card.height.cast_signed()
}

/// Draws the cards of the map behind this one as faint shapes, without those
/// that a card of this one is on.
pub(super) fn draw_shapes(map: &MapLayout, canvas: Canvas, grid: &mut CellGrid, theme: &UiTheme) {
    let bg = faint(theme, SHADOW_STRENGTH);
    let (left, top) = canvas.origin();
    let rect = canvas.rect;
    let is_free = |shape: &&MapShape| !map.boxes.iter().any(|b| is_under(shape, b));
    for shape in map.behind.iter().filter(is_free) {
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
