//! Moving around a map: node to node by position or in the lesson order,
//! zooming, the whole map and framing the selected node.

use std::sync::Arc;

use super::super::card::FlowLayout;
use super::super::session::FlowSession;
use super::around;
use super::board;
use super::folder_row;
use super::modules;
use super::open_folder;
use super::paths;
use super::place::{Density, layout};
use super::placed;
use super::{LayoutKey, MapBox, MapBoxKind, MapLayout, MapPlacement, MapSizes, MapView, MapZoom};

/// Rows count this many times a column when weighing distances: a
/// terminal cell is about twice as tall as it is wide.
const ROW_ASPECT: usize = 2;
/// How much more a step off the direction asked counts than a step along
/// it, so `l` prefers the box straight to the right.
const OFF_AXIS_WEIGHT: usize = 2;
/// Rows one pan step moves the view.
pub const PAN_ROWS: usize = 4;

/// A direction on the map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapDirection {
    /// Toward the root.
    Left,
    /// Down the column.
    Down,
    /// Up the column.
    Up,
    /// Away from the root.
    Right,
}

fn center(b: &MapBox) -> (usize, usize) {
    (b.x + b.width / 2, b.middle_row())
}

impl MapLayout {
    /// Whether the selected card is a hub that opens its own map: on the
    /// whole map, when there is more than one. Or a folder that has cards.
    #[must_use]
    pub fn goes_in(&self, session: &FlowSession) -> bool {
        if self.folders.open().is_some_and(|open| open.selected) {
            return !self.boxes.is_empty();
        }
        if self.is_on_folder() {
            return self.boxes.iter().any(|b| !b.is_label);
        }
        if session.layout.is_code() {
            return MapView::opens_part(session, self);
        }
        if placed::is_placed(session) {
            let Some(b) = self.selected() else {
                return false;
            };
            let node = session.node_index(&b.id);
            let is_there = !session.layout.is_board()
                && node.is_some_and(|node| placed::opens_its_own(session, node));
            return !is_there && placed::opened_by(session, &b.id).is_some();
        }
        self.can_enter_hub
    }
}

impl MapView {
    /// The map of `session` as this view shows it, reusing the cached layout
    /// when flow id, session revision, view state, and sizes match.
    #[must_use]
    pub fn layout_cached(&self, session: &FlowSession, sizes: MapSizes) -> Arc<MapLayout> {
        let key = LayoutKey {
            flow_id: session.id,
            revision: session.revision(),
            nodes_len: session.nodes.len(),
            edges_len: session.edges.len(),
            zoom: self.zoom,
            selected: self.selected.clone(),
            level: self.level.clone(),
            is_under: self.is_under,
            came: self.came.clone(),
            folders: self.folders,
            sizes,
        };
        self.cache.get_or_insert_with(key, || {
            let map = match session.layout {
                FlowLayout::Tree if session.paths.is_some() => {
                    paths::layout(session, self, sizes, Density::Full)
                }
                FlowLayout::Tree => layout(session, self, sizes, Density::Full),
                FlowLayout::Around if placed::is_placed(session) => {
                    placed::layout(session, self, sizes)
                }
                FlowLayout::Around => around::layout(session, self, sizes),
                FlowLayout::Columns | FlowLayout::Stages => board::layout(session, self, sizes),
                FlowLayout::Modules | FlowLayout::Grid => {
                    modules::layout_code(session, self, sizes)
                }
            };
            MapLayout {
                line_detour: sizes.line_detour,
                ..map
            }
        })
    }

    /// The map of `session` as this view shows it.
    #[must_use]
    pub fn layout(&self, session: &FlowSession, sizes: MapSizes) -> MapLayout {
        (*self.layout_cached(session, sizes)).clone()
    }

    /// The minimap of this view: titles only, cut short, with the same
    /// selection; the current level's map, or with `whole` the whole map.
    #[must_use]
    pub fn minimap(&self, session: &FlowSession, sizes: MapSizes, whole: bool) -> MapLayout {
        let mini = MapView {
            zoom: MapZoom::Titles,
            level: if whole { None } else { self.level.clone() },
            ..self.clone()
        };
        if session.paths.is_some() {
            return paths::layout(session, &mini, sizes, Density::Mini);
        }
        layout(session, &mini, sizes, Density::Mini)
    }

    /// Where a minimap `map` sits in a `cols` x `rows` corner: centered when
    /// it fits, else scrolled to keep the selected box in the middle.
    #[must_use]
    pub fn minimap_placement(map: &MapLayout, (cols, rows): (usize, usize)) -> MapPlacement {
        let scroll = map.selected().map_or((0, 0), |b| {
            let (x, y) = center(b);
            (x.saturating_sub(cols / 2), y.saturating_sub(rows / 2))
        });
        let view = MapView {
            scroll,
            scrolled: Some((0, 0)),
            ..MapView::default()
        };
        view.placement(map, (cols, rows))
    }

    /// Selects box `id` (a node or a group) and makes a node the flow's
    /// active one. Returns whether the selection changed.
    pub fn select(&mut self, session: &mut FlowSession, id: &str) -> bool {
        if self.selected.as_deref() == Some(id) {
            return false;
        }
        self.show_folder(session, id);
        let _ = session.select_node(id);
        if board::is_task(session, id) {
            self.kept = Some(id.to_owned());
        }
        self.selected = Some(id.to_owned());
        true
    }

    /// Selects the nearest box toward `direction` from the selected one.
    pub fn select_toward(
        &mut self,
        session: &mut FlowSession,
        sizes: MapSizes,
        direction: MapDirection,
    ) -> bool {
        if let Some(paths) = &session.paths {
            let id = paths::toward(session, paths, self, direction);
            return id.is_some_and(|id| self.select(session, &id));
        }
        let map = self.layout_cached(session, sizes);
        if session.layout.is_board() {
            let to = board::toward(session, &map, direction);
            return to.is_some_and(|id| self.select(session, &id));
        }
        if session.layout == FlowLayout::Modules
            && let Some(moved) = self.toward_part(session, direction)
        {
            return moved;
        }
        if map.open_folder().is_some() {
            let to = folder_row::toward(session, &map, direction);
            let to = to.or_else(|| open_folder::toward(&map, direction));
            return to.is_some_and(|id| self.select(session, &id));
        }
        let Some(from) = map.selected() else {
            return false;
        };
        // The boxes of a tree's column start at the same place, whatever their
        // width.
        let cards = session.layout != FlowLayout::Tree;
        let place = |b: &MapBox| {
            if cards {
                center(b)
            } else {
                (b.x, b.middle_row())
            }
        };
        let (fx, fy) = place(from);
        let best = map
            .boxes
            .iter()
            .enumerate()
            .filter(|(_, b)| !b.selected)
            .filter_map(|(index, b)| {
                let (x, y) = place(b);
                let (dx, dy) = (x.abs_diff(fx), y.abs_diff(fy) * ROW_ASPECT);
                let (along, off, ahead) = match direction {
                    MapDirection::Left => (dx, dy, x < fx),
                    MapDirection::Right => (dx, dy, x > fx),
                    MapDirection::Up => (dy, dx, y < fy),
                    MapDirection::Down => (dy, dx, y > fy),
                };
                ahead.then_some((along + off * OFF_AXIS_WEIGHT, index, b.id.clone()))
            })
            .min();
        best.is_some_and(|(_, _, id)| self.select(session, &id))
    }

    /// Selects the next node in the order the flow lists them (the lesson
    /// order the agent recommends), or the previous one.
    pub fn select_in_lesson(
        &mut self,
        session: &mut FlowSession,
        sizes: MapSizes,
        forward: bool,
    ) -> bool {
        if session.layout.is_board() {
            let to = board::step(&self.layout_cached(session, sizes), forward);
            return to.is_some_and(|id| self.select(session, &id));
        }
        if session.layout.is_code() {
            let map = self.layout_cached(session, sizes);
            return self.step_part(session, &map, forward);
        }
        if session.layout != FlowLayout::Tree && placed::is_placed(session) {
            return self.step_placed(session, forward);
        }
        let selected = self
            .selected
            .as_deref()
            .unwrap_or(session.active_node.as_str());
        let at = session.nodes.iter().position(|n| n.id == selected);
        let first_member = || {
            let label = selected.strip_prefix(super::GROUP_ID_PREFIX)?;
            session
                .nodes
                .iter()
                .position(|n| n.group.as_deref() == Some(label))
        };
        let next = match (at, forward) {
            (Some(i), true) => Some(i + 1),
            (Some(i), false) => i.checked_sub(1),
            (None, true) => first_member(),
            (None, false) => first_member().and_then(|i| i.checked_sub(1)),
        };
        let Some(id) = next
            .and_then(|i| session.nodes.get(i))
            .map(|n| n.id.clone())
        else {
            return false;
        };
        self.go_to(session, &id)
    }

    /// Selects node `id` wherever it is: the map shows titles when its
    /// group was collapsed, and leaves another group's own map.
    pub fn go_to(&mut self, session: &mut FlowSession, id: &str) -> bool {
        let group = session
            .nodes
            .iter()
            .find(|n| n.id == id)
            .and_then(|n| n.group.clone());
        if self.zoom == MapZoom::Groups && group.is_some() {
            self.zoom = MapZoom::Part;
        }
        // The lesson goes on past a group's own map: leaving its nodes
        // goes back to the whole map.
        if self.level.is_some() && self.level != group {
            self.level = None;
        }
        self.select(session, id)
    }

    /// Zooms one level closer. Returns whether the zoom changed.
    pub fn zoom_in(&mut self) -> bool {
        self.zoom.closer().is_some_and(|zoom| {
            self.reframe();
            self.zoom = zoom;
            true
        })
    }

    /// Zooms one level further out. Returns whether the zoom changed. A
    /// node hidden in its group leaves the selection to the group.
    pub fn zoom_out(&mut self, session: &FlowSession) -> bool {
        match session.layout {
            FlowLayout::Around => {
                let level = self.level.as_deref();
                let is_folder = open_folder::of(session, level).is_some();
                return placed::is_placed(session) && !is_folder && self.go_afar();
            }
            FlowLayout::Columns | FlowLayout::Stages | FlowLayout::Modules | FlowLayout::Grid => {
                return false;
            }
            FlowLayout::Tree => {}
        }
        let Some(zoom) = self.zoom.further() else {
            return false;
        };
        self.reframe();
        self.zoom = zoom;
        if zoom == MapZoom::Groups {
            let selected = self
                .selected
                .as_deref()
                .unwrap_or(session.active_node.as_str());
            if let Some(group) = session
                .nodes
                .iter()
                .find(|n| n.id == selected)
                .and_then(|n| n.group.as_deref())
                && session.nodes.first().is_none_or(|root| root.id != selected)
            {
                self.selected = Some(format!("{}{group}", super::GROUP_ID_PREFIX));
            }
        }
        true
    }

    /// Shows the whole map, titles only; when that does not fit the view,
    /// each group collapses into one box.
    ///
    /// On an [`FlowLayout::Around`] map, selects the hub instead: all of it
    /// always shows. A board goes to its first card.
    pub fn whole(&mut self, session: &mut FlowSession, sizes: MapSizes, view: (usize, usize)) {
        if session.layout.is_board() {
            return self.whole_board(session, sizes);
        }
        self.zoom = MapZoom::Titles;
        if session.layout.is_code() {
            while self.leave_part(session) {}
            return self.reframe();
        }
        if session.layout != FlowLayout::Tree && placed::is_placed(session) {
            return self.whole_placed(session);
        }
        if session.layout == FlowLayout::Around {
            self.level = None;
            let map = self.layout_cached(session, sizes);
            let hub = map.selected().and_then(|b| around::hub_id(session, &b.id));
            if let Some(hub) = hub {
                let _ = self.select(session, &hub);
            }
            self.reframe();
            let map = self.layout_cached(session, sizes);
            self.keep_visible(&map, view);
            return;
        }
        let map = self.layout_cached(session, sizes);
        if map.width > view.0 || map.height > view.1 {
            let _ = self.zoom_out(session);
        }
        self.reframe();
        let map = self.layout_cached(session, sizes);
        self.keep_visible(&map, view);
    }

    /// Frames the selected node the way it is meant to be shown: grown and
    /// centered in the view.
    pub fn frame(&mut self, session: &FlowSession, sizes: MapSizes, view: (usize, usize)) {
        if self.zoom == MapZoom::Groups
            && self
                .selected
                .as_deref()
                .is_some_and(|id| id.starts_with(super::GROUP_ID_PREFIX))
        {
            self.zoom = MapZoom::Titles;
        } else {
            self.zoom = MapZoom::Part;
        }
        let map = self.layout_cached(session, sizes);
        let Some(selected) = map.selected() else {
            return;
        };
        let (x, y) = center(selected);
        self.scroll = (x.saturating_sub(view.0 / 2), y.saturating_sub(view.1 / 2));
        self.scrolled = Some(map.middle.unwrap_or_default());
        self.dragged = None;
    }

    /// Opens the own map of the selected group box, with its first node
    /// selected, or of the selected hub. Returns whether one was entered. A
    /// path has none: its first step is selected, to be opened.
    pub fn enter_group(&mut self, session: &mut FlowSession, map: &MapLayout) -> bool {
        match session.layout {
            FlowLayout::Around => return self.enter_hub(session, map),
            FlowLayout::Modules | FlowLayout::Grid => return self.enter_part(session, map),
            FlowLayout::Columns | FlowLayout::Stages => {
                if self.enter_folder(session, map) {
                    return true;
                }
                let card = map.selected().map(|b| b.id.clone());
                return card.is_some_and(|card| self.enter_placed(session, &card));
            }
            FlowLayout::Tree => {}
        }
        if let Some(first) = paths::first_in(session, self) {
            // Its steps show already: the first one takes its place.
            let _ = self.go_to(session, &first);
            return false;
        }
        let Some(label) = map
            .selected()
            .filter(|b| matches!(b.kind, MapBoxKind::Group { .. }))
            .and_then(|b| b.id.strip_prefix(super::GROUP_ID_PREFIX))
            .filter(|label| map.level.as_deref() != Some(*label))
            .map(str::to_owned)
        else {
            return false;
        };
        let first = session
            .nodes
            .iter()
            .find(|n| n.group.as_deref() == Some(label.as_str()))
            .map(|n| n.id.clone());
        self.level = Some(label);
        self.zoom = MapZoom::Part;
        self.reframe();
        if let Some(first) = first {
            let _ = self.select(session, &first);
        }
        true
    }

    fn enter_hub(&mut self, session: &mut FlowSession, map: &MapLayout) -> bool {
        let Some(hub) = map.selected().map(|b| b.id.clone()) else {
            return false;
        };
        if map.is_on_folder() {
            let first = open_folder::first_to_see(session, self.level.as_deref());
            let first = first.map(|node| session.nodes[node].id.clone());
            return first.is_some_and(|first| self.select(session, &first));
        }
        if placed::is_placed(session) {
            return self.enter_placed(session, &hub);
        }
        if !map.goes_in(session) {
            return false;
        }
        let first = around::first_to_see(session, &hub);
        let _ = self.select(session, &first);
        self.level = Some(hub);
        self.reframe();
        true
    }

    /// Goes back from the own map of a group or hub to the whole map, with
    /// it selected. Returns whether there was a level to leave.
    pub fn leave_group(&mut self, session: &mut FlowSession) -> bool {
        if session.layout.is_code() {
            return self.leave_part(session);
        }
        if session.layout != FlowLayout::Tree && placed::is_placed(session) {
            if let Some(folder) = folder_row::root(session, self.level.as_deref()) {
                return self.select(session, &folder);
            }
            return self.leave_placed(session) || self.leave_folder(session);
        }
        let Some(label) = self.level.take() else {
            return false;
        };
        if session.layout == FlowLayout::Around {
            let _ = self.select(session, &label);
            self.reframe();
            return true;
        }
        self.selected = Some(format!("{}{label}", super::GROUP_ID_PREFIX));
        self.reframe();
        true
    }
}
