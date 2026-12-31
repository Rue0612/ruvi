//! One part of a program ([`FlowLayout::Modules`]): its card at the left of
//! the middle row with what it is in a wide box beside it, the parts that use
//! it over the two and those it uses under them. Nothing depends on how long
//! the texts are or how many parts there are, so going from one part to
//! another moves only cards.
//!
//! [`FlowLayout::Modules`]: crate::flow::FlowLayout::Modules

use super::super::card::{FlowCardState, FlowDetail, FlowSpan};
use super::super::session::FlowSession;
use super::around::card_box;
use super::modules::part_box;
use super::nav::MapDirection;
use super::{MapBox, MapBoxKind, MapLayout, MapSizes, wrap_text};
use crate::flow::FlowStyle;

/// Cards beside each other in a row, the one that counts the rest included.
const COLUMNS: usize = 4;
/// Columns between two cards.
const COLUMN_GAP: usize = 3;
/// Columns before the first card.
const LEFT: usize = 2;
/// The narrowest and the widest a card gets.
const CARD_WIDTH: (usize, usize) = (16, 30);
/// Rows of a card.
const CARD_ROWS: usize = 3;
/// Rows of the explanation, the empty ones at its top and bottom included, as
/// many as fit.
const DETAIL_ROWS: (usize, usize) = (5, 9);
/// Rows between the explanation and the cards over and under it, where the
/// links run, as many as fit.
const GAPS: (usize, usize) = (1, 3);
/// Rows a caption takes.
const CAPTION_ROWS: usize = 1;
/// Columns of the box beside its text, on each side.
const MARGIN: usize = 2;
const ELLIPSIS: char = '…';
/// On the cards that count those a row has no room for.
const BEFORE: &str = "◂";
const AFTER: &str = "▸";

/// The explanation beside a card, in map cells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapDetail {
    /// Left column.
    pub x: usize,
    /// Top row.
    pub y: usize,
    /// Width in cells, the bar on its left included.
    pub width: usize,
    /// Height in rows.
    pub height: usize,
    /// Its texts, wrapped, from its second row and [`Self::text_x`] on.
    pub rows: Vec<FlowSpan>,
}

impl MapDetail {
    /// The column where its texts start.
    #[must_use]
    pub const fn text_x(&self) -> usize {
        self.x + MARGIN
    }
}

/// What a row of cards is, over or under it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapCaption {
    /// Left column.
    pub x: usize,
    /// Row.
    pub y: usize,
    /// The text, on one line.
    pub text: String,
}

/// Which card of the map of one part the user is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum At {
    /// The part itself.
    Middle,
    /// The one at this place among those that use it.
    Over(usize),
    /// The one at this place among those it uses.
    Under(usize),
}

/// The part on screen and those linked to it, as indexes of the flow's nodes.
struct Linked {
    users: Vec<usize>,
    used: Vec<usize>,
    at: At,
}

impl Linked {
    /// `is_under` tells the two cards of a part linked both ways apart.
    fn new(session: &FlowSession, part: usize, selected: Option<&str>, is_under: bool) -> Self {
        let id = &session.nodes[part].id;
        let of = |other: &str| {
            let at = session.node_index(other)?;
            (at != part && !session.folders.iter().any(|f| f == other)).then_some(at)
        };
        let edges = || session.edges.iter();
        let users = edges().filter(|e| e.to == *id).filter_map(|e| of(&e.from));
        let used = edges().filter(|e| e.from == *id).filter_map(|e| of(&e.to));
        let (users, used): (Vec<_>, Vec<_>) = (users.collect(), used.collect());
        let selected = selected.and_then(|id| session.node_index(id));
        let place = |row: &[usize]| row.iter().position(|node| Some(*node) == selected);
        let (over, under) = (place(&users).map(At::Over), place(&used).map(At::Under));
        let at = if is_under {
            under.or(over)
        } else {
            over.or(under)
        };
        Self {
            users,
            used,
            at: at.unwrap_or(At::Middle),
        }
    }
}

/// The cards of a row of `count` that show while the user is on the one at
/// `at`: the first and the one after the last. A row with more has a card at
/// its end, and at its start, that counts the others.
fn shown(count: usize, at: Option<usize>) -> (usize, usize) {
    let page = COLUMNS - 1;
    let at = at.unwrap_or(0);
    if count <= COLUMNS {
        (0, count)
    } else if at < page {
        (0, page)
    } else if at + page >= count {
        (count - page, count)
    } else {
        // Between the two cards that count.
        let inner = COLUMNS - 2;
        let start = page + (at - page) / inner * inner;
        (start, start + inner)
    }
}

/// Where the rows of the map are.
struct Rows {
    /// Rows between the explanation and the cards.
    gap: usize,
    detail: usize,
}

impl Rows {
    /// As much room as `view` rows leave: first for the explanation, then
    /// for the gaps.
    fn new(view: usize) -> Self {
        let room = view.saturating_sub(2 * (CAPTION_ROWS + CARD_ROWS));
        let detail = room.saturating_sub(2 * GAPS.0);
        let detail = detail.clamp(DETAIL_ROWS.0, DETAIL_ROWS.1);
        let gap = room.saturating_sub(detail) / 2;
        Self {
            gap: gap.clamp(GAPS.0, GAPS.1),
            detail,
        }
    }

    /// The first row of the explanation.
    const fn middle(&self) -> usize {
        CAPTION_ROWS + CARD_ROWS + self.gap
    }

    /// The first row of the cards under it.
    const fn under(&self) -> usize {
        self.middle() + self.detail + self.gap
    }

    const fn height(&self) -> usize {
        self.under() + CARD_ROWS + CAPTION_ROWS
    }
}

/// `count` parts, in words.
fn parts(count: usize) -> String {
    match count {
        0 => "no parts".to_owned(),
        1 => "1 part".to_owned(),
        count => format!("{count} parts"),
    }
}

/// The rows of `detail` in `width` columns, cut to `room` rows.
fn wrapped(detail: &[FlowDetail], width: usize, room: usize) -> Vec<FlowSpan> {
    let row = |text: String, style| FlowSpan {
        text,
        style,
        ..FlowSpan::default()
    };
    let mut rows = Vec::new();
    for part in detail {
        if !part.label.is_empty() {
            if !rows.is_empty() {
                rows.push(FlowSpan::default());
            }
            rows.push(row(part.label.clone(), part.style));
        }
        let lines = wrap_text(&part.text, width).into_iter();
        rows.extend(lines.map(|line| row(line, FlowStyle::Default)));
    }
    if rows.len() > room {
        rows.truncate(room);
        if let Some(last) = rows.last_mut() {
            while super::text_width(&last.text) >= width {
                last.text.pop();
            }
            last.text.push(ELLIPSIS);
        }
    }
    rows
}

/// The columns of the cards.
struct Columns {
    width: usize,
}

impl Columns {
    fn new(view: usize) -> Self {
        let room = view.saturating_sub(LEFT + COLUMNS * COLUMN_GAP);
        Self {
            width: (room / COLUMNS).clamp(CARD_WIDTH.0, CARD_WIDTH.1),
        }
    }

    const fn x(&self, column: usize) -> usize {
        LEFT + column * (self.width + COLUMN_GAP)
    }
}

/// A row of cards, with those that count what has no room.
fn row(
    session: &FlowSession,
    nodes: &[usize],
    at: Option<usize>,
    y: usize,
    columns: &Columns,
) -> Vec<MapBox> {
    let (from, to) = shown(nodes.len(), at);
    let more = |hidden: usize, next: usize, card: FlowCardState| {
        let mut b = card_box(session, nodes[next], (0, y), columns.width);
        // Going to it is going to the first card it counts.
        b.kind = MapBoxKind::More;
        b.title = format!("{hidden} more");
        b.card = Some(FlowCardState {
            style: FlowStyle::Muted,
            ..card
        });
        b
    };
    let before = (from > 0).then(|| {
        let card = FlowCardState {
            label: BEFORE.to_owned(),
            ..FlowCardState::default()
        };
        more(from, from - 1, card)
    });
    let after = (to < nodes.len()).then(|| {
        let status = FlowSpan {
            text: AFTER.to_owned(),
            style: FlowStyle::Muted,
            ..FlowSpan::default()
        };
        let card = FlowCardState {
            status: Some(status),
            ..FlowCardState::default()
        };
        more(nodes.len() - to, to, card)
    });
    let cards = (from..to).map(|place| {
        let mut b = part_box(session, nodes[place], (0, y), columns.width);
        b.selected = Some(place) == at;
        b
    });
    let all = before.into_iter().chain(cards).chain(after);
    let mut all: Vec<_> = all.collect();
    for (column, b) in all.iter_mut().enumerate() {
        (b.x, b.height) = (columns.x(column), CARD_ROWS);
    }
    all
}

/// Lays out the map of node `part`. Its card is the first one.
pub(super) fn layout(
    session: &FlowSession,
    part: usize,
    selected: Option<&str>,
    is_under: bool,
    sizes: MapSizes,
) -> MapLayout {
    let linked = Linked::new(session, part, selected, is_under);
    let (columns, rows) = (Columns::new(sizes.view.0), Rows::new(sizes.view.1));
    let y = rows.middle() + (rows.detail - CARD_ROWS) / 2;
    let mut middle = part_box(session, part, (columns.x(0), y), columns.width);
    middle.selected = linked.at == At::Middle;
    let place = |is_row: fn(At) -> Option<usize>| is_row(linked.at);
    let over = place(|at| match at {
        At::Over(at) => Some(at),
        _ => None,
    });
    let under = place(|at| match at {
        At::Under(at) => Some(at),
        _ => None,
    });
    let title = &session.nodes[part].title;
    let verb = if linked.users.len() == 1 {
        "uses"
    } else {
        "use"
    };
    let captions = [
        (0, format!("{} {verb} {title}", parts(linked.users.len()))),
        (
            rows.height() - CAPTION_ROWS,
            format!("{title} uses {}", parts(linked.used.len())),
        ),
    ];
    let captions = captions.map(|(y, text)| MapCaption {
        x: columns.x(0),
        y,
        text,
    });
    let mut boxes = vec![middle];
    boxes.extend(row(session, &linked.users, over, CAPTION_ROWS, &columns));
    boxes.extend(row(session, &linked.used, under, rows.under(), &columns));
    let end = columns.x(COLUMNS) - COLUMN_GAP;
    let width = end - columns.x(1);
    let detail = session.nodes[part].card.as_ref().map(|c| &c.detail);
    let detail = detail.filter(|detail| !detail.is_empty());
    MapLayout {
        width: end + 1,
        height: rows.height(),
        boxes,
        detail: detail.map(|detail| MapDetail {
            x: columns.x(1),
            y: rows.middle(),
            width,
            height: rows.detail,
            rows: wrapped(detail, width - 2 * MARGIN, rows.detail - 2),
        }),
        captions: captions.into(),
        ..MapLayout::default()
    }
}

/// The card toward `direction`, and whether it is under the part.
pub(super) fn toward(
    session: &FlowSession,
    part: usize,
    selected: Option<&str>,
    is_under: bool,
    direction: MapDirection,
) -> Option<(usize, bool)> {
    let linked = Linked::new(session, part, selected, is_under);
    let step = |row: &[usize], at: usize| {
        let next = match direction {
            MapDirection::Left => at.checked_sub(1),
            _ => Some(at + 1),
        };
        next.and_then(|next| row.get(next)).copied()
    };
    match (linked.at, direction) {
        (At::Middle, MapDirection::Up) => Some((*linked.users.first()?, false)),
        (At::Middle, MapDirection::Down) => Some((*linked.used.first()?, true)),
        (At::Over(_), MapDirection::Down) | (At::Under(_), MapDirection::Up) => Some((part, false)),
        (At::Middle, _) | (At::Over(_), MapDirection::Up) | (At::Under(_), MapDirection::Down) => {
            None
        }
        (At::Over(at), _) => Some((step(&linked.users, at)?, false)),
        (At::Under(at), _) => Some((step(&linked.used, at)?, true)),
    }
}

#[cfg(test)]
#[path = "one_part_tests.rs"]
mod tests;
