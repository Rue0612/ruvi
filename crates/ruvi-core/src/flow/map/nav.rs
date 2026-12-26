//! Moving around a map: node to node by position or in the lesson order,
//! zooming, panning, the whole map and framing the selected node.

use std::sync::Arc;

use super::super::card::FlowLayout;
use super::super::session::FlowSession;
use super::around;
use super::place::{Density, layout};
use super::placed;
use super::{LayoutKey, MapBox, MapBoxKind, MapLayout, MapSizes, MapView, MapZoom};

/// Rows count this many times a column when weighing distances: a
/// terminal cell is about twice as tall as it is wide.
const ROW_ASPECT: usize = 2;
/// How much more a step off the direction asked counts than a step along
/// it, so `l` prefers the box straight to the right.
const OFF_AXIS_WEIGHT: usize = 2;
/// Columns one pan step moves the view.
const PAN_COLS: usize = 8;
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

/// How the map sits in a view: centered while it fits, scrolled when not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MapPlacement {
    /// Empty columns left of the map in the view.
    pub pad_cols: usize,
    /// Empty rows above the map in the view.
    pub pad_rows: usize,
    /// First map column shown.
    pub scroll_x: usize,
    /// First map row shown.
    pub scroll_y: usize,
}

impl MapPlacement {
    /// The view cell `(col, row)` of map cell `(x, y)`, or `None` outside
    /// a `cols` x `rows` view.
    #[must_use]
    pub fn to_view(
        self,
        (x, y): (usize, usize),
        (cols, rows): (usize, usize),
    ) -> Option<(usize, usize)> {
        let col = (x + self.pad_cols).checked_sub(self.scroll_x)?;
        let row = (y + self.pad_rows).checked_sub(self.scroll_y)?;
        (col < cols && row < rows).then_some((col, row))
    }

    /// The map cell under view cell `(col, row)`.
    #[must_use]
    pub fn to_map(self, (col, row): (usize, usize)) -> Option<(usize, usize)> {
        let x = (col + self.scroll_x).checked_sub(self.pad_cols)?;
        let y = (row + self.scroll_y).checked_sub(self.pad_rows)?;
        Some((x, y))
    }
}

fn center(b: &MapBox) -> (usize, usize) {
    (b.x + b.width / 2, b.middle_row())
}

impl MapLayout {
    /// Whether the selected card is a hub that opens its own map: on the
    /// whole map, when there is more than one.
    #[must_use]
    pub fn goes_in(&self, session: &FlowSession) -> bool {
        if placed::is_placed(session) {
            let opens = self
                .selected()
                .and_then(|b| placed::opened_by(session, &b.id));
            return opens.is_some();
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
            came: self.came.clone(),
            sizes,
        };
        self.cache.get_or_insert_with(key, || match session.layout {
            FlowLayout::Tree => layout(session, self, sizes, Density::Full),
            FlowLayout::Around if placed::is_placed(session) => {
                placed::layout(session, self, sizes)
            }
            FlowLayout::Around => around::layout(session, self, sizes),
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
        layout(session, &mini, sizes, Density::Mini)
    }

    /// How `map` sits in a `cols` x `rows` view.
    #[must_use]
    pub fn placement(&self, map: &MapLayout, (cols, rows): (usize, usize)) -> MapPlacement {
        let centered = map.middle.is_some() && self.scrolled.is_none();
        let from = self.scrolled.or(map.middle).unwrap_or_default();
        let to = map.middle.unwrap_or(from);
        let moved = |scroll: usize, from: usize, to: usize| (scroll + to).saturating_sub(from);
        let middle = map.middle.unwrap_or((map.width / 2, map.height / 2));
        let axis = |size: usize, view: usize, scroll: usize, middle: usize| {
            let half = view / 2;
            if size <= view {
                (half.saturating_sub(middle).min(view - size), 0)
            } else if centered {
                (half.saturating_sub(middle), middle.saturating_sub(half))
            } else {
                (0, scroll.min(size - view))
            }
        };
        let (pad_cols, scroll_x) = axis(
            map.width,
            cols,
            moved(self.scroll.0, from.0, to.0),
            middle.0,
        );
        let (pad_rows, scroll_y) = axis(
            map.height,
            rows,
            moved(self.scroll.1, from.1, to.1),
            middle.1,
        );
        MapPlacement {
            pad_cols,
            pad_rows,
            scroll_x,
            scroll_y,
        }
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
        let _ = session.select_node(id);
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
        let map = self.layout_cached(session, sizes);
        let Some(from) = map.selected() else {
            return false;
        };
        let (fx, fy) = center(from);
        let best = map
            .boxes
            .iter()
            .enumerate()
            .filter(|(_, b)| !b.selected)
            .filter_map(|(index, b)| {
                let (x, y) = center(b);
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
    pub fn select_in_lesson(&mut self, session: &mut FlowSession, forward: bool) -> bool {
        if session.layout == FlowLayout::Around && placed::is_placed(session) {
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
        let group = session
            .nodes
            .iter()
            .find(|n| n.id == id)
            .and_then(|n| n.group.clone());
        if self.zoom == MapZoom::Groups && group.is_some() {
            self.zoom = MapZoom::Titles;
        }
        // The lesson goes on past a group's own map: leaving its nodes
        // goes back to the whole map.
        if self.level.is_some() && self.level != group {
            self.level = None;
        }
        self.select(session, &id)
    }

    /// Zooms one level closer. Returns whether the zoom changed.
    pub fn zoom_in(&mut self) -> bool {
        self.zoom.closer().is_some_and(|zoom| {
            self.scrolled = None;
            self.zoom = zoom;
            true
        })
    }

    /// Zooms one level further out. Returns whether the zoom changed. A
    /// node hidden in its group leaves the selection to the group.
    pub fn zoom_out(&mut self, session: &FlowSession) -> bool {
        if session.layout == FlowLayout::Around {
            return placed::is_placed(session) && self.go_afar();
        }
        let Some(zoom) = self.zoom.further() else {
            return false;
        };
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
    /// always shows.
    pub fn whole(&mut self, session: &mut FlowSession, sizes: MapSizes, view: (usize, usize)) {
        self.zoom = MapZoom::Titles;
        if session.layout == FlowLayout::Around && placed::is_placed(session) {
            return self.whole_placed(session);
        }
        if session.layout == FlowLayout::Around {
            self.level = None;
            let map = self.layout_cached(session, sizes);
            let hub = map.selected().and_then(|b| around::hub_id(session, &b.id));
            if let Some(hub) = hub {
                let _ = self.select(session, &hub);
            }
            self.scroll = (0, 0);
            let map = self.layout_cached(session, sizes);
            self.keep_visible(&map, view);
            return;
        }
        let map = self.layout_cached(session, sizes);
        if map.width > view.0 || map.height > view.1 {
            let _ = self.zoom_out(session);
        }
        self.scroll = (0, 0);
        let map = self.layout_cached(session, sizes);
        self.keep_visible(&map, view);
    }

    /// Frames the selected node the way it is meant to be shown: grown,
    /// with its parent and children, centered in the view.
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
    }

    /// Moves the view one step toward `direction`.
    pub fn pan(&mut self, map: &MapLayout, direction: MapDirection, view: (usize, usize)) {
        let start = self.placement(map, view);
        let (x, y) = (start.scroll_x, start.scroll_y);
        self.scroll = match direction {
            MapDirection::Left => (x.saturating_sub(PAN_COLS), y),
            MapDirection::Right => (x + PAN_COLS, y),
            MapDirection::Up => (x, y.saturating_sub(PAN_ROWS)),
            MapDirection::Down => (x, y + PAN_ROWS),
        };
        self.scrolled = Some(map.middle.unwrap_or_default());
        let clamped = self.placement(map, view);
        self.scroll = (clamped.scroll_x, clamped.scroll_y);
    }

    /// Scrolls as little as needed so the selected box is in the view.
    pub fn keep_visible(&mut self, map: &MapLayout, (cols, rows): (usize, usize)) {
        let Some(b) = map.selected() else {
            return;
        };
        let fit = |scroll: usize, start: usize, size: usize, view: usize| {
            if start < scroll {
                start
            } else if start + size > scroll + view {
                (start + size).saturating_sub(view).min(start)
            } else {
                scroll
            }
        };
        let now = self.placement(map, (cols, rows));
        let wanted = (
            fit(now.scroll_x, b.x, b.width, cols),
            fit(now.scroll_y, b.y, b.height, rows),
        );
        if self.scrolled.is_some() || wanted != (now.scroll_x, now.scroll_y) {
            self.scrolled = Some(map.middle.unwrap_or_default());
        }
        self.scroll = wanted;
        let clamped = self.placement(map, (cols, rows));
        self.scroll = (clamped.scroll_x, clamped.scroll_y);
    }

    /// Opens the own map of the selected group box, with its first node
    /// selected, or of the selected hub. Returns whether one was entered.
    pub fn enter_group(&mut self, session: &mut FlowSession, map: &MapLayout) -> bool {
        if session.layout == FlowLayout::Around {
            return self.enter_hub(session, map);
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
        self.zoom = MapZoom::Titles;
        self.scroll = (0, 0);
        if let Some(first) = first {
            let _ = self.select(session, &first);
        }
        true
    }

    fn enter_hub(&mut self, session: &mut FlowSession, map: &MapLayout) -> bool {
        let Some(hub) = map.selected().map(|b| b.id.clone()) else {
            return false;
        };
        if placed::is_placed(session) {
            return self.enter_placed(session, &hub);
        }
        if !map.goes_in(session) {
            return false;
        }
        let first = around::first_to_see(session, &hub);
        let _ = self.select(session, &first);
        self.level = Some(hub);
        self.scroll = (0, 0);
        true
    }

    /// Goes back from the own map of a group or hub to the whole map, with
    /// it selected. Returns whether there was a level to leave.
    pub fn leave_group(&mut self, session: &mut FlowSession) -> bool {
        if session.layout == FlowLayout::Around && placed::is_placed(session) {
            return self.leave_placed(session);
        }
        let Some(label) = self.level.take() else {
            return false;
        };
        if session.layout == FlowLayout::Around {
            let _ = self.select(session, &label);
            self.scroll = (0, 0);
            return true;
        }
        self.selected = Some(format!("{}{label}", super::GROUP_ID_PREFIX));
        self.scroll = (0, 0);
        true
    }

    /// Whether the selected box is a group whose nodes are hidden in it.
    #[must_use]
    pub fn on_collapsed_group(&self, map: &MapLayout) -> bool {
        map.selected()
            .is_some_and(|b| matches!(b.kind, MapBoxKind::Group { hidden, .. } if hidden > 0))
    }
}
