//! The columns of a map whose cards say where they go: how wide each one is
//! and where it starts.

use std::collections::BTreeSet;

use super::super::card::FlowPlace;
use super::afar;
use super::around::{CARD_COLUMN_GAP, MAX_CARD_WIDTH, MIN_CARD_WIDTH};

/// Columns of cards that share the view: the middle and one on each side.
const COLUMNS: usize = 3;
/// Width of a further column whose cards link to no more than the cards
/// before them, such as the other team of a goal, when room is short.
pub(super) const BEYOND_WIDTH: usize = 13;
/// The least width that fits an agent's name beside what it is doing.
pub(super) const COMFORTABLE_WIDTH: usize = 24;
/// The gaps between columns, and beside a narrow one, when room is short.
const TIGHT_GAP: usize = 2;
const BEYOND_GAP: usize = 1;

/// How wide the columns of a map and the gaps between them are.
struct Widths {
    middle: usize,
    card: usize,
    beyond: usize,
    gap: usize,
    beyond_gap: usize,
}

impl Widths {
    /// For a map seen from afar, whose columns are all alike.
    fn from_afar(view: usize) -> Self {
        let room = view.saturating_sub(afar::COLUMN_GAP * (afar::COLUMNS - 1));
        let card = (room / afar::COLUMNS).clamp(afar::WIDTHS.0, afar::WIDTHS.1);
        Self {
            middle: card,
            card,
            beyond: card,
            gap: afar::COLUMN_GAP,
            beyond_gap: afar::COLUMN_GAP,
        }
    }

    /// For `beyond` columns around the three that share the view. All are
    /// alike when that leaves enough for what an agent's card says; else the
    /// ones beyond are narrow. When even that leaves the three too thin, the
    /// gaps and the middle give their room to the cards.
    fn new(beyond: usize, view: usize) -> Self {
        let columns = COLUMNS + beyond;
        let alike = view.saturating_sub(CARD_COLUMN_GAP * (columns - 1)) / columns;
        if beyond > 0 && alike >= COMFORTABLE_WIDTH {
            let card = alike.min(MAX_CARD_WIDTH);
            return Self {
                middle: card,
                card,
                beyond: card,
                gap: CARD_COLUMN_GAP,
                beyond_gap: CARD_COLUMN_GAP,
            };
        }
        let taken = CARD_COLUMN_GAP * (COLUMNS - 1) + beyond * (BEYOND_WIDTH + CARD_COLUMN_GAP);
        let card = view.saturating_sub(taken) / COLUMNS;
        if beyond == 0 || card >= COMFORTABLE_WIDTH {
            let card = card.clamp(MIN_CARD_WIDTH, MAX_CARD_WIDTH);
            return Self {
                middle: card,
                card,
                beyond: BEYOND_WIDTH,
                gap: CARD_COLUMN_GAP,
                beyond_gap: CARD_COLUMN_GAP,
            };
        }
        let sides = COLUMNS - 1;
        let taken = MIN_CARD_WIDTH + TIGHT_GAP * sides + beyond * (BEYOND_WIDTH + BEYOND_GAP);
        let card = view.saturating_sub(taken) / sides;
        Self {
            middle: MIN_CARD_WIDTH,
            card: card.clamp(MIN_CARD_WIDTH, MAX_CARD_WIDTH),
            beyond: BEYOND_WIDTH,
            gap: TIGHT_GAP,
            beyond_gap: BEYOND_GAP,
        }
    }
}

/// Where each column of a map starts and how wide it is.
pub(super) struct Columns {
    first: i16,
    /// Free columns and rows round the cards.
    pub(super) lane: usize,
    /// The columns whose cards all reach the middle only through others.
    beyond: BTreeSet<i16>,
    /// Start and width, from the leftmost column.
    at: Vec<(usize, usize)>,
}

impl Columns {
    pub(super) fn new(
        cards: &[(usize, FlowPlace)],
        beyond: &BTreeSet<usize>,
        view: usize,
        from_afar: bool,
        lane: usize,
    ) -> Self {
        let columns = || cards.iter().map(|(_, at)| at.column);
        let first = columns().min().unwrap_or(0).min(-1);
        let last = columns().max().unwrap_or(0).max(1);
        let is_beyond = |column: i16| {
            let mut here = cards
                .iter()
                .filter(|(_, at)| at.column == column)
                .peekable();
            !from_afar
                && column.abs() > 1
                && here.peek().is_some()
                && here.all(|(n, _)| beyond.contains(n))
        };
        let far: BTreeSet<i16> = (first..=last).filter(|c| is_beyond(*c)).collect();
        // Columns beyond the three may leave no room for a lane.
        let with_lane = Widths::new(far.len(), view.saturating_sub(2 * lane));
        let lane = if far.is_empty() || with_lane.gap == CARD_COLUMN_GAP {
            lane
        } else {
            0
        };
        let view = view.saturating_sub(2 * lane);
        let widths = if from_afar {
            Widths::from_afar(view)
        } else {
            Widths::new(far.len(), view)
        };
        let mut x = lane;
        let mut before = None;
        let at = (first..=last).map(|column| {
            let beyond = far.contains(&column);
            if let Some(before) = before.replace(beyond) {
                x += if before || beyond {
                    widths.beyond_gap
                } else {
                    widths.gap
                };
            }
            let start = x;
            let width = match column {
                _ if beyond => widths.beyond,
                0 => widths.middle,
                _ => widths.card,
            };
            x += width;
            (start, width)
        });
        let at = at.collect();
        Self {
            first,
            lane,
            beyond: far,
            at,
        }
    }

    /// The middle of the columns that show together: the middle one, one on
    /// each side, and the ones beyond next to those.
    pub(super) fn view_middle(&self) -> usize {
        let first = if self.beyond.contains(&-2) { -2 } else { -1 };
        let last = if self.beyond.contains(&2) { 2 } else { 1 };
        let (start, _) = self.of(first);
        let (end, width) = self.of(last);
        usize::midpoint(start, end + width)
    }

    pub(super) fn of(&self, column: i16) -> (usize, usize) {
        let index = usize::try_from(column - self.first).unwrap_or(0);
        self.at.get(index).copied().unwrap_or_default()
    }

    pub(super) fn width(&self) -> usize {
        self.at.last().map_or(0, |(start, width)| start + width)
    }
}
