//! The cards of a map on their way from one view to another, or in and out of
//! a card that opens its own map. It guides the eye: a card on both sides
//! goes from its old place to its new one, one that is only on the new side
//! comes out of the card that held it, and one that is only on the old side
//! goes into the card that holds it. One with neither is just there, under an
//! open folder that grows or shrinks over it. A closed folder that stays on
//! screen around the open one holds the cards of its map.

use std::sync::Arc;
use std::time::Duration;

use ruvi_core::flow::map::{FoldersPlace, MapBox, MapBoxKind, MapLayout, MapPlacement};
use ruvi_core::flow::{FlowLayout, FlowNodeState, FlowSession};
use ruvi_tui::ui::flow::MovingCard;

/// Rows of the tabs over an open folder that are in it, down to the line.
const LINE_ROWS: isize = 2;

/// The whole way, in thousandths.
const WHOLE: i64 = 1000;

/// What a tab showed of a map of cards.
#[derive(Clone, Debug)]
pub(super) struct Scene {
    layout: FlowLayout,
    /// The map the user is in.
    level: Option<String>,
    map: Arc<MapLayout>,
    origin: (isize, isize),
}

/// The left column, the top row, the width and the height of a card.
type Place = [isize; 4];

impl Scene {
    pub(super) fn new(
        layout: FlowLayout,
        level: Option<String>,
        map: Arc<MapLayout>,
        at: MapPlacement,
    ) -> Self {
        Self {
            layout,
            level,
            map,
            origin: at.origin(),
        }
    }

    /// Whether the cards are arranged in another way than in `other`.
    pub(super) fn is_another(&self, other: &Self) -> bool {
        let seen = |scene: &Self| (scene.layout, scene.level.clone(), scene.open_folder());
        seen(self) != seen(other)
    }

    /// The folder whose cards show, on a timeline that has folders.
    fn open_folder(&self) -> Option<String> {
        self.map.folders.open().map(|folder| folder.id.clone())
    }

    /// Where the folder of `node` is, when it is on screen. The folders don't
    /// move with the view.
    fn folder_of(&self, node: &FlowNodeState) -> Option<Place> {
        let id = node.card.as_ref()?.folder.as_ref()?;
        let b = self.map.folders.boxes.iter().find(|b| b.id == *id)?;
        Some(in_view(b))
    }

    /// The closed folders and the tabs around the open one.
    fn around(&self) -> &[MapBox] {
        match self.map.folders.place {
            FoldersPlace::Timeline => &[],
            FoldersPlace::Tabs | FoldersPlace::Side => &self.map.folders.boxes,
        }
    }

    fn has_tabs(&self) -> bool {
        self.map.folders.place == FoldersPlace::Tabs && !self.around().is_empty()
    }

    /// Where the folder around the open one is whose map `node` is on.
    fn project_of(&self, session: &FlowSession, node: usize) -> Option<Place> {
        let map_of = |node: &FlowNodeState| node.card.as_ref().map(|card| card.map.clone());
        let map = map_of(&session.nodes[node]);
        let is_it = |b: &&MapBox| {
            let folder = session.nodes.iter().find(|n| n.id == b.id);
            folder.is_some_and(|folder| map_of(folder) == map)
        };
        let [x, y, width, height] = self.around().iter().find(is_it).map(in_view)?;
        if self.has_tabs() {
            // Its last row, which the line covers from edge to edge.
            return Some([x, y + height - 1, width, 1]);
        }
        Some([x, y, width, height])
    }

    /// The folder that `node` comes out of, or goes into, on a map of parts:
    /// the open one, or its card.
    fn part_holder(&self, node: &FlowNodeState) -> Option<&MapBox> {
        if !self.layout.is_code() {
            return None;
        }
        let folder = node.card.as_ref()?.folder.as_ref()?;
        self.map.boxes.iter().find(|b| b.id == *folder)
    }

    /// The open folder of a map of parts, and where it is.
    fn block(&self) -> Option<(&MapBox, Place)> {
        let block = self.map.block.as_ref()?;
        Some((block, self.place(block)))
    }

    fn place(&self, b: &MapBox) -> Place {
        [
            b.x.cast_signed() - self.origin.0,
            b.y.cast_signed() - self.origin.1,
            b.width.cast_signed(),
            b.height.cast_signed(),
        ]
    }

    /// Where the closest card of this scene that holds `id` is.
    fn holder(&self, session: &FlowSession, id: &str) -> Option<Place> {
        let node = session.nodes.iter().position(|n| n.id == id)?;
        if let Some(b) = self.part_holder(&session.nodes[node]) {
            return Some(self.place(b));
        }
        let mut holders = session.holders(node).skip(1);
        let holder = holders.find_map(|at| self.map.find(&session.nodes[at].id));
        holder
            .map(|b| self.place(b))
            .or_else(|| self.folder_of(&session.nodes[node]))
            .or_else(|| {
                let mut holders = session.holders(node);
                holders.find_map(|at| self.project_of(session, at))
            })
    }
}

/// The place of a box that doesn't move with the view.
fn in_view(b: &MapBox) -> Place {
    [b.x, b.y, b.width, b.height].map(usize::cast_signed)
}

/// One card and its way.
#[derive(Clone, Debug)]
struct Traveller {
    card: MapBox,
    from: Place,
    to: Place,
}

impl Traveller {
    /// `b`, which stays in `place`.
    fn still(b: &MapBox, place: Place) -> Self {
        Self {
            card: b.clone(),
            from: place,
            to: place,
        }
    }
}

/// All the cards on their way, the one the user is on last.
#[derive(Clone, Debug)]
pub(super) struct Travel(Vec<Traveller>);

impl Travel {
    /// The way from `before` to `after`.
    pub(super) fn new(before: &Scene, after: &Scene, session: &FlowSession) -> Self {
        let top = top(before, after, session);
        let mut cards = Vec::new();
        // What an open folder covers as it grows, and uncovers as it shrinks.
        let (mut under, over) = folders(before, after, session);
        let moves = |scene: &Scene| scene.map.open_folder().is_some() && !over.is_empty();
        for b in &before.map.boxes {
            if after.map.find(&b.id).is_some() {
                continue;
            }
            if let Some(to) = after.holder(session, &b.id) {
                cards.push(Traveller {
                    card: MovingCard::plain(b),
                    from: before.place(b),
                    to,
                });
            } else if moves(after) {
                under.push(Traveller::still(b, before.place(b)));
            }
        }
        let same_rows = before.layout.is_board() == after.layout.is_board();
        for b in &after.map.boxes {
            let to = after.place(b);
            let was = before.map.find(&b.id);
            let from = was.map(|was| before.place(was));
            let from = from.or_else(|| before.holder(session, &b.id));
            if from.is_none() && moves(before) {
                under.push(Traveller::still(b, to));
                continue;
            }
            // The same card on both sides goes whole.
            let whole = match (was, from) {
                (Some(was), Some(from)) => from[2..] == to[2..] && was.card == b.card && same_rows,
                (None, Some(_)) => false,
                (_, None) => true,
            };
            cards.push(Traveller {
                card: if whole {
                    b.clone()
                } else {
                    MovingCard::plain(b)
                },
                from: from.unwrap_or(to),
                to,
            });
        }
        cards.splice(0..0, under.into_iter().chain(over));
        for traveller in &mut cards {
            let is_open = traveller.card.kind == MapBoxKind::Open;
            traveller.card.selected = !is_open && Some(&traveller.card.id) == top.as_ref();
        }
        cards.sort_by_key(|traveller| traveller.card.selected);
        if after.has_tabs() {
            // What goes into a tab, or out of it, passes under it and under
            // the line.
            let line = after.block().map(|(b, [x, _, width, _])| {
                let top = after.map.folders.rows().cast_signed() - LINE_ROWS;
                ground(b, [x, top, width, LINE_ROWS])
            });
            cards.extend(line.into_iter().chain(tabs(after)));
        }
        Self(cards)
    }

    /// The cards after `passed` of `total`.
    pub(super) fn at(&self, passed: Duration, total: Duration) -> Vec<MovingCard> {
        let done = eased(passed, total);
        let cards = self.0.iter().map(|traveller| {
            let on_the_way = |side: usize| {
                let (from, to) = (traveller.from[side], traveller.to[side]);
                from + part(to - from, done)
            };
            let size = |side| on_the_way(side).max(1).unsigned_abs();
            MovingCard {
                card: MapBox {
                    width: size(2),
                    height: size(3),
                    ..traveller.card.clone()
                },
                at: (on_the_way(0), on_the_way(1)),
            }
        });
        cards.collect()
    }
}

/// The open folders: those that stay where they are, and over them those on
/// their way, the lowest one first. One grows out of its card, or of the card
/// that opens its map, and shrinks back into it. One with no such card stays:
/// the one the cards end up in, or the open folder that another grows over.
fn folders(
    before: &Scene,
    after: &Scene,
    session: &FlowSession,
) -> (Vec<Traveller>, Vec<Traveller>) {
    let card_in = |scene: &Scene, id: &str| {
        let card = scene.map.find(id).map(|b| scene.place(b));
        card.or_else(|| scene.holder(session, id))
    };
    let traveller = |block: &MapBox, from, to| Traveller {
        card: block.clone(),
        from,
        to,
    };
    if before.has_tabs() && after.has_tabs() {
        // One ground for all of them.
        let ground = after.block().map(|(b, place)| ground(b, place));
        return (ground.into_iter().collect(), Vec::new());
    }
    let is = after.block();
    let left = before.block();
    let left = left.filter(|(was, _)| is.is_none_or(|(is, _)| is.id != was.id));
    let (mut still, mut moving) = (Vec::new(), Vec::new());
    if let Some((block, place)) = is {
        match card_in(before, &block.id) {
            Some(from) => moving.push(traveller(block, from, place)),
            None => still.push(Traveller::still(block, place)),
        }
    }
    if let Some((block, place)) = left {
        if let Some(to) = card_in(after, &block.id) {
            moving.push(traveller(block, place, to));
        } else if before.map.open_folder().is_some() && !moving.is_empty() {
            still.push(Traveller::still(block, place));
        }
    }
    for traveller in still.iter_mut().chain(&mut moving) {
        let has_tabs = |scene: &Scene| {
            let block = scene.map.open_folder().filter(|_| scene.has_tabs());
            block.is_some_and(|block| block.id == traveller.card.id)
        };
        if has_tabs(before) || has_tabs(after) {
            *traveller = Traveller {
                card: ground(&traveller.card, traveller.to).card,
                ..traveller.clone()
            };
        }
    }
    if before.has_tabs() {
        still.extend(tabs(before));
    }
    let mut beside = beside(before, after);
    beside.append(&mut still);
    (beside, moving)
}

/// The tabs of `scene`, which don't move.
fn tabs(scene: &Scene) -> impl Iterator<Item = Traveller> {
    let tabs = scene.around().iter();
    tabs.map(|b| Traveller::still(b, in_view(b)))
}

/// The open folder `b` without its name, which its tab has.
fn ground(b: &MapBox, place: Place) -> Traveller {
    let mut ground = MovingCard::plain(b);
    ground.title.clear();
    ground.selected = false;
    Traveller::still(&ground, place)
}

/// The folders that are closed beside the open one before and after.
fn beside(before: &Scene, after: &Scene) -> Vec<Traveller> {
    if before.has_tabs() || after.has_tabs() {
        return Vec::new();
    }
    let was = before.around().iter();
    let gone = was.filter(|b| after.map.folders.boxes.iter().all(|is| is.id != b.id));
    let is_open = |b: &MapBox, scene: &Scene| scene.map.open_folder().is_some_and(|o| o.id == b.id);
    let gone = gone.filter(|b| !is_open(b, after));
    let gone = gone.map(|b| Traveller::still(b, in_view(b)));
    let stay = after.around().iter().filter(|b| !is_open(b, before));
    let stay = stay.map(|b| {
        let was = before.around().iter().find(|was| was.id == b.id);
        Traveller {
            card: b.clone(),
            from: was.map_or_else(|| in_view(b), in_view),
            to: in_view(b),
        }
    });
    gone.chain(stay).collect()
}

/// The one card that shows as selected on the way: the one the user was on
/// while it goes into another, else the one they are going to.
fn top(before: &Scene, after: &Scene, session: &FlowSession) -> Option<String> {
    let was = before.map.selected().map(|b| b.id.clone());
    let goes_in = |id: &String| after.map.find(id).is_none() && after.holder(session, id).is_some();
    was.filter(goes_in)
        .or_else(|| after.map.selected().map(|b| b.id.clone()))
}

/// How much of the way is done after `passed` of `total`, in thousandths:
/// slow at both ends.
fn eased(passed: Duration, total: Duration) -> i64 {
    let share = passed.as_micros() * u128::from(WHOLE.unsigned_abs()) / total.as_micros().max(1);
    let time = i64::try_from(share).unwrap_or(WHOLE).min(WHOLE);
    let square = WHOLE * WHOLE;
    if time * 2 < WHOLE {
        4 * time * time * time / square
    } else {
        let left = 2 * (WHOLE - time);
        WHOLE - left * left * left / (2 * square)
    }
}

/// `done` thousandths of `way`, to the nearest cell.
fn part(way: isize, done: i64) -> isize {
    let way = i64::try_from(way).unwrap_or(0) * done;
    let cells = (way.abs() + WHOLE / 2) / WHOLE * way.signum();
    isize::try_from(cells).unwrap_or(0)
}

#[cfg(test)]
#[path = "map_travel_tests.rs"]
mod tests;
