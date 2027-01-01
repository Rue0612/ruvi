//! The mouse on the map tab, and how its view glides: a click selects, a
//! drag on empty space moves the map, and a move the user did not drag
//! (the keys, another card opened) slides there instead of jumping. So
//! does a card that moves among the others (`map_smooth_scroll`,
//! `:help map-tab`).

use std::sync::Arc;
use std::time::{Duration, Instant};

use ruvi_core::editor::{EditorState, TabId};
use ruvi_core::flow::FlowSession;
use ruvi_core::flow::map::{MapLayout, MapPlacement};
use ruvi_tui::ui::flow::{FlowMapHit, GlidingCard, MovingCard, cards_canvas, hit_test_map_tab};

use super::flow::PluginFlows;
use super::map_cards::{self, is_cards};
use super::map_tab::{MapTabs, canvas_size, map_area, sizes};
use super::map_travel::{Scene, Travel};
use crate::config::RuviConfig;

/// The time between two frames of a glide.
const FRAME: Duration = Duration::from_millis(16);

/// A screen cell, or a distance in cells.
type Cells = (isize, isize);

/// How far from its place each gliding card shows.
type CardOffsets = Vec<GlidingCard>;

/// Where each box of the map shows.
#[derive(Clone, Debug)]
struct Shot {
    tab: TabId,
    /// The size of the canvas: a resized one does not glide.
    size: (usize, usize),
    /// Whether it is a map of cards, whose cards glide one by one.
    cards: bool,
    /// The first card is the one in the middle, which stays put.
    boxes: Vec<(String, Cells)>,
    selected: Option<String>,
    scene: Scene,
}

impl Shot {
    fn new(
        (tab, cards): (TabId, bool),
        size: (usize, usize),
        (session, level): (&FlowSession, Option<String>),
        map: &Arc<MapLayout>,
        at: MapPlacement,
    ) -> Self {
        let (x, y) = at.origin();
        let cell =
            |b: &ruvi_core::flow::map::MapBox| (b.x.cast_signed() - x, b.y.cast_signed() - y);
        let boxes = map.boxes.iter().map(|b| (b.id.clone(), cell(b)));
        // On a board, a map of parts or an open folder, it is the map itself,
        // under an id no card has.
        let still = map.shape.is_board() || map.shape.is_code() || map.open_folder().is_some();
        let board = still.then(|| (String::new(), (-x, -y)));
        Self {
            tab,
            size,
            cards,
            boxes: board.into_iter().chain(boxes).collect(),
            selected: map.selected().map(|b| b.id.clone()),
            scene: Scene::new(session.layout, level, Arc::clone(map), at),
        }
    }

    fn cell_of(&self, id: &str) -> Option<Cells> {
        self.boxes.iter().find(|(b, _)| b == id).map(|(_, at)| *at)
    }

    /// How far the screen moved from `before` to `self`: what the card the
    /// user is going to did, else the one they were on, else any card both
    /// show.
    fn moved_from(&self, before: &Self) -> Option<Cells> {
        let both = |id: &String| Some((before.cell_of(id)?, self.cell_of(id)?));
        let (was, is) = (self.selected.as_ref().and_then(both))
            .or_else(|| before.selected.as_ref().and_then(both))
            .or_else(|| self.boxes.iter().find_map(|(id, _)| both(id)))?;
        Some((was.0 - is.0, was.1 - is.1))
    }

    /// The cards that moved among the others since `before`, each with the
    /// way it came, and how far the screen itself moved. Only on the same
    /// map of cards, where the card in the middle tells the two apart.
    fn moved_cards(&self, before: &Self) -> Option<(Cells, CardOffsets)> {
        let (root, is) = self.boxes.first()?;
        if !self.cards || before.boxes.first().map(|(id, _)| id) != Some(root) {
            return None;
        }
        let was = before.cell_of(root)?;
        let by = (was.0 - is.0, was.1 - is.1);
        let moved: CardOffsets = self
            .boxes
            .iter()
            .filter_map(|(id, is)| {
                let was = before.cell_of(id)?;
                let way = (was.0 - is.0 - by.0, was.1 - is.1 - by.1);
                (way != (0, 0)).then(|| (id.clone(), way))
            })
            .collect();
        (!moved.is_empty()).then_some((by, moved))
    }
}

/// A glide under way: where the view and the cards started from, and when.
#[derive(Clone, Debug)]
struct Glide {
    view: Cells,
    cards: CardOffsets,
    start: Instant,
}

/// The glide and the drag of the map on screen.
#[derive(Clone, Debug)]
pub(super) struct Motion {
    /// How long a glide takes; zero jumps.
    duration: Duration,
    /// How long cards take to go to another view; zero jumps.
    travel_duration: Duration,
    last: Option<Shot>,
    /// How far behind its place the map shows now.
    offset: Cells,
    /// How far behind their places the cards that move show now.
    cards: CardOffsets,
    glide: Option<Glide>,
    /// The cards on their way to another view, since when.
    travel: Option<(Travel, Instant)>,
    /// Where those cards show now.
    moving: Option<Vec<MovingCard>>,
    /// The tab, screen cell and view origin where a drag started.
    grab: Option<(TabId, (u16, u16), Cells)>,
}

impl Default for Motion {
    fn default() -> Self {
        Self {
            duration: Duration::ZERO,
            travel_duration: Duration::ZERO,
            last: None,
            offset: (0, 0),
            cards: Vec::new(),
            glide: None,
            travel: None,
            moving: None,
            grab: None,
        }
    }
}

impl Motion {
    pub(super) fn set_options(&mut self, config: &RuviConfig) {
        let smooth = config.map_smooth_scroll;
        let time = |ms| Duration::from_millis(if smooth { ms } else { 0 });
        self.duration = time(config.map_smooth_scroll_duration);
        self.travel_duration = time(config.map_transition_duration);
    }

    /// `at` as the glide shows it now.
    pub(super) fn shown(&self, at: MapPlacement) -> MapPlacement {
        if self.offset == (0, 0) {
            return at;
        }
        let (x, y) = at.origin();
        MapPlacement::at((x - self.offset.0, y - self.offset.1))
    }

    /// The cards that glide now, with how far from their places they show.
    pub(super) fn gliding(&self) -> &[GlidingCard] {
        &self.cards
    }

    /// The cards on their way to another view of the same flow, if any.
    pub(super) fn moving(&self) -> Option<&[MovingCard]> {
        self.moving.as_deref()
    }

    /// Sends the cards on their way when `shot` shows another view than the
    /// frame before did. Else ends that way when the user did something.
    /// Returns whether the cards travel.
    fn travel(&mut self, shot: Option<&Shot>, session: Option<&FlowSession>, now: Instant) -> bool {
        let before = self.last.as_ref().zip(shot).filter(|(before, shot)| {
            shot.cards && before.tab == shot.tab && before.size == shot.size
        });
        let Some((before, shot)) = before.filter(|_| !self.travel_duration.is_zero()) else {
            self.travel = None;
            return false;
        };
        if shot.scene.is_another(&before.scene) {
            let way = session.map(|session| Travel::new(&before.scene, &shot.scene, session));
            self.travel = way.map(|way| (way, now));
        } else if before.selected != shot.selected || before.boxes != shot.boxes {
            self.travel = None;
        }
        let total = self.travel_duration;
        let done = |start: Instant| now.saturating_duration_since(start) + FRAME >= total;
        if self.travel.as_ref().is_some_and(|(_, start)| done(*start)) {
            self.travel = None;
        }
        self.travel.is_some()
    }

    /// Starts a glide from what shows now, toward `shot`.
    fn start(&mut self, before: &Shot, shot: &Shot, now: Instant) {
        let (by, moved) = match shot.moved_cards(before) {
            Some(moved) => moved,
            None => match shot.moved_from(before).filter(|by| *by != (0, 0)) {
                Some(by) => (by, Vec::new()),
                None => return,
            },
        };
        let cap = |way: isize, size: usize| way.clamp(-size.cast_signed(), size.cast_signed());
        let add = |from: Cells, by: Cells| {
            (
                cap(from.0 + by.0, shot.size.0),
                cap(from.1 + by.1, shot.size.1),
            )
        };
        let mut cards = self.cards.clone();
        for (id, way) in moved {
            match cards.iter_mut().find(|(card, _)| *card == id) {
                Some((_, from)) => *from = add(*from, way),
                None => cards.push((id, add((0, 0), way))),
            }
        }
        self.glide = Some(Glide {
            view: add(self.offset, by),
            cards,
            start: now,
        });
    }

    fn step(&mut self, shot: Option<Shot>, session: Option<&FlowSession>, now: Instant) -> bool {
        let travelled = self.moving.is_some();
        let turned = self.last.as_ref().zip(shot.as_ref());
        let turned = turned.is_some_and(|(before, shot)| shot.scene.is_another(&before.scene));
        if self.travel(shot.as_ref(), session, now) {
            self.glide = None;
            (self.offset, self.cards) = ((0, 0), Vec::new());
            self.last = shot;
            let total = self.travel_duration;
            self.moving = self
                .travel
                .as_ref()
                .map(|(way, start)| way.at(now.saturating_duration_since(*start) + FRAME, total));
            return true;
        }
        self.moving = None;
        self.glide_to(shot, turned, now) || travelled
    }

    /// Moves the glide on, starting one when `shot` is somewhere else on the
    /// same view.
    fn glide_to(&mut self, shot: Option<Shot>, turned: bool, now: Instant) -> bool {
        let cards = shot.as_ref().is_some_and(|shot| shot.cards);
        let jumps = self.grab.is_some() || (turned && cards);
        match (&self.last, &shot) {
            (Some(before), Some(shot))
                if !jumps
                    && !self.duration.is_zero()
                    && before.tab == shot.tab
                    && before.size == shot.size =>
            {
                let before = before.clone();
                self.start(&before, shot, now);
            }
            _ => self.glide = None,
        }
        self.last = shot;
        // The frame about to be drawn already moves.
        let (offset, cards) = self.glide.as_ref().map_or_else(Default::default, |glide| {
            let passed = now.saturating_duration_since(glide.start) + FRAME;
            let at = |from| left(from, passed, self.duration);
            let cards = glide.cards.iter().map(|(id, from)| (id.clone(), at(*from)));
            let cards: CardOffsets = cards.filter(|(_, way)| *way != (0, 0)).collect();
            (at(glide.view), cards)
        });
        if offset == (0, 0) && cards.is_empty() {
            self.glide = None;
        }
        let moved = self.offset != offset || self.cards != cards;
        (self.offset, self.cards) = (offset, cards);
        moved
    }

    /// The time until the next frame, while a glide runs.
    pub(super) fn wait(&self) -> Option<Duration> {
        (self.glide.is_some() || self.travel.is_some()).then_some(FRAME)
    }
}

/// What is left of the way `from` after `passed` of `duration`, slowing
/// down toward the end.
fn left(from: Cells, passed: Duration, duration: Duration) -> Cells {
    let (total, passed) = (duration.as_micros(), passed.as_micros());
    if passed >= total {
        return (0, 0);
    }
    // (1 - t)^3 in whole numbers.
    let rest = total - passed;
    let part = |way: isize| {
        let cells = way.unsigned_abs() as u128;
        let scaled =
            (cells * rest * rest * rest + total * total * total / 2) / (total * total * total);
        isize::try_from(scaled).map_or(0, |n| n * way.signum())
    };
    (part(from.0), part(from.1))
}

impl MapTabs {
    /// Takes `map_smooth_scroll`, the durations and `map_folders_layout` from
    /// `config.toml`.
    pub(crate) fn set_options(&mut self, config: &RuviConfig) {
        self.motion.set_options(config);
        self.folders = config.map_folders_layout;
        for tab in &mut self.tabs {
            tab.view.folders = self.folders;
        }
    }

    /// Moves the glide of the map on screen on to `now`, starting one when
    /// its view moved. Returns whether it shows elsewhere now.
    pub(crate) fn animate(
        &mut self,
        flows: &PluginFlows,
        editor: &EditorState,
        now: Instant,
    ) -> bool {
        let here = editor.active_tab_id();
        let tab = self.tabs.iter().find(|t| t.tab == here);
        let tab = tab.filter(|_| self.code_in(here).is_none());
        let session = tab.and_then(|t| flows.sessions().iter().find(|s| s.id == t.flow));
        let shot = tab.zip(session).map(|(tab, session)| {
            let map = tab.view.layout_cached(session, sizes(editor));
            let size = canvas_size(map_area(editor), session);
            let at = tab.view.placement(&map, size);
            let seen = (session, tab.view.level.clone());
            Shot::new((here, is_cards(session)), size, seen, &map, at)
        });
        self.motion.step(shot, session, now)
    }

    /// A click at screen `(col, row)` in the map tab of the active tab:
    /// selects the box or the filter under it, or takes hold of the map on
    /// empty space. Returns whether the click was taken by the map, which it
    /// is not while code shows.
    pub(crate) fn click(
        &mut self,
        flows: &mut PluginFlows,
        editor: &EditorState,
        at: (u16, u16),
    ) -> bool {
        self.motion.grab = None;
        let area = map_area(editor);
        let tab = editor.active_tab_id();
        if self.code_in(tab).is_some() {
            return false;
        }
        if let Some(layout) = self.view_at(flows, editor, at) {
            let _ = self.show_as(layout, flows, editor);
            return true;
        }
        let Some((flow, view)) = self.view_mut(tab) else {
            return false;
        };
        let Some(session) = flows.session_mut(flow) else {
            return true;
        };
        let map = view.layout_cached(session, sizes(editor));
        let placement = view.placement(&map, canvas_size(area, session));
        let inside = area.row <= at.1 && at.1 < area.row + area.height;
        let mut empty = false;
        if is_cards(session) {
            if let Some(id) = map_cards::card_at(&map, placement, editor, at) {
                let _ = view.select(session, &id);
                let screen = usize::from(at.1.saturating_sub(cards_canvas(area).row));
                if let Some((_, row)) = placement.to_map((0, screen)) {
                    view.choose_row(&map, row);
                }
            } else {
                empty = inside;
            }
        } else {
            let snapshot = session.snapshot();
            match hit_test_map_tab(&snapshot, &map, placement, area, at) {
                Some(FlowMapHit::Node(id)) => {
                    let id = id.to_owned();
                    let _ = view.select(session, &id);
                }
                Some(FlowMapHit::Filter(filter)) => {
                    let filter = filter.map(str::to_owned);
                    let _ = session.set_filter(filter.as_deref());
                }
                None => empty = inside,
            }
        }
        if empty {
            self.motion.grab = Some((tab, at, placement.origin()));
        }
        true
    }

    /// The mouse moved to `at` with the button held: moves the map with it,
    /// when the drag started on empty space. Returns whether it did.
    pub(crate) fn drag(
        &mut self,
        flows: &mut PluginFlows,
        editor: &EditorState,
        at: (u16, u16),
    ) -> bool {
        let here = editor.active_tab_id();
        let Some((_, press, origin)) = self.motion.grab.filter(|g| g.0 == here) else {
            return false;
        };
        let Some((flow, view)) = self.view_mut(here) else {
            return false;
        };
        let Some(session) = flows.session_mut(flow) else {
            return false;
        };
        let map = view.layout_cached(session, sizes(editor));
        let size = canvas_size(map_area(editor), session);
        let by =
            |from: u16, to: u16| isize::from(to.cast_signed()) - isize::from(from.cast_signed());
        let to = (origin.0 - by(press.0, at.0), origin.1 - by(press.1, at.1));
        view.drag_to(&map, size, to);
        true
    }

    /// The time until the next frame of the glide, while one runs.
    pub(crate) fn motion_wait(&self) -> Option<Duration> {
        self.motion.wait()
    }

    /// The button was let go.
    pub(crate) fn release(&mut self) -> bool {
        self.motion.grab.take().is_some()
    }
}

#[cfg(test)]
#[path = "map_pointer_tests.rs"]
mod tests;
