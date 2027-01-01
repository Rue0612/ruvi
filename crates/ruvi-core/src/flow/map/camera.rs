//! Where the view sits on a map: centered, scrolled by the keys, or
//! dragged freely with the mouse.

use super::nav::{MapDirection, PAN_ROWS};
use super::{MapLayout, MapView, grid, modules};
use crate::flow::FlowLayout;

/// Columns one pan step moves the view.
const PAN_COLS: usize = 8;
/// Columns of the map that dragging always leaves in the view.
const KEPT_COLS: usize = 8;
/// Rows of the map that dragging always leaves in the view.
const KEPT_ROWS: usize = 3;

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
    /// The placement whose view cell `(0, 0)` is map cell `(x, y)`.
    #[must_use]
    pub fn at((x, y): (isize, isize)) -> Self {
        Self {
            pad_cols: x.min(0).unsigned_abs(),
            pad_rows: y.min(0).unsigned_abs(),
            scroll_x: x.max(0).unsigned_abs(),
            scroll_y: y.max(0).unsigned_abs(),
        }
    }

    /// The map cell at view cell `(0, 0)`, negative before the map's start.
    #[must_use]
    pub const fn origin(self) -> (isize, isize) {
        (
            self.scroll_x.cast_signed() - self.pad_cols.cast_signed(),
            self.scroll_y.cast_signed() - self.pad_rows.cast_signed(),
        )
    }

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

/// Rows at the top of the view that cover the cards that scroll under them.
fn covered_rows(map: &MapLayout) -> usize {
    if map.shape.is_board() {
        map.head_rows()
    } else {
        map.folders.rows()
    }
}

/// The scroll nearest to `scroll` that shows `size` cells from `start` in a
/// view of `view` cells, or their first ones when they don't fit.
fn fit(scroll: usize, start: usize, size: usize, view: usize) -> usize {
    if start < scroll {
        start
    } else if start + size > scroll + view {
        (start + size).saturating_sub(view).min(start)
    } else {
        scroll
    }
}

/// [`fit`] under the first `covered` cells of the view.
fn fit_under(covered: usize, scroll: usize, start: usize, size: usize, view: usize) -> usize {
    let view = view.saturating_sub(covered);
    fit(scroll + covered, start, size, view).saturating_sub(covered)
}

impl MapView {
    /// How `map` sits in a `cols` x `rows` view.
    #[must_use]
    pub fn placement(&self, map: &MapLayout, (cols, rows): (usize, usize)) -> MapPlacement {
        if let Some((x, y)) = self.dragged {
            let from = self.scrolled.or(map.middle).unwrap_or_default();
            let (to_x, to_y) = map.middle.unwrap_or(from);
            // Cards that come later don't move what is on screen.
            return MapPlacement::at((
                x + to_x.cast_signed() - from.0.cast_signed(),
                y + to_y.cast_signed() - from.1.cast_signed(),
            ));
        }
        if map.shape == FlowLayout::Grid && self.scrolled.is_none() {
            return grid::framed(map, (cols, rows), None);
        }
        let centered = map.middle.is_some() && self.scrolled.is_none();
        let from = self.scrolled.or(map.middle).unwrap_or_default();
        let to = map.middle.unwrap_or(from);
        let moved = |scroll: usize, from: usize, to: usize| (scroll + to).saturating_sub(from);
        let middle = map.middle.unwrap_or((map.width / 2, map.height / 2));
        // Until the user moves it, a map larger than the view shows the part
        // around the selected box, from its start when it is larger still.
        let selected = map.selected_card().filter(|_| self.scrolled.is_none());
        let is_folder = map.open_folder().is_some();
        // An open folder shows from its top, as far down as the box needs.
        let from_top = selected.filter(|_| is_folder).map(|b| {
            let (top, height) = map.rows_in_folder(b);
            fit_under(covered_rows(map), 0, top, height, rows)
        });
        let around = selected.filter(|_| !is_folder);
        let head = covered_rows(map);
        let around = around.map(|b| {
            // The same middle, from where nothing covers the box.
            let rows = (b.y.saturating_sub(head), b.height + 2 * head);
            ((b.x, b.width), rows)
        });
        let axis = |size: usize, view: usize, scroll: usize, (middle, around)| {
            let half = view / 2;
            if size <= view {
                (half.saturating_sub(middle).min(view - size), 0)
            } else if centered {
                (half.saturating_sub(middle), middle.saturating_sub(half))
            } else if let Some((start, length)) = around {
                let scroll = usize::saturating_sub(start + length / 2, half);
                (0, scroll.min(start).min(size - view))
            } else {
                (0, scroll.min(size - view))
            }
        };
        let (pad_cols, scroll_x) = axis(
            map.width,
            cols,
            moved(self.scroll.0, from.0, to.0),
            (middle.0, around.map(|at| at.0)),
        );
        let (pad_rows, scroll_y) = axis(
            map.height,
            rows,
            from_top.unwrap_or_else(|| moved(self.scroll.1, from.1, to.1)),
            (middle.1, around.map(|at| at.1)),
        );
        MapPlacement {
            pad_cols,
            pad_rows,
            scroll_x,
            scroll_y,
        }
    }

    /// Moves the view one step toward `direction`.
    pub fn pan(&mut self, map: &MapLayout, direction: MapDirection, view: (usize, usize)) {
        if self.dragged.is_some() {
            let (x, y) = self.placement(map, view).origin();
            let (cols, rows) = (PAN_COLS.cast_signed(), PAN_ROWS.cast_signed());
            let to = match direction {
                MapDirection::Left => (x - cols, y),
                MapDirection::Right => (x + cols, y),
                MapDirection::Up => (x, y - rows),
                MapDirection::Down => (x, y + rows),
            };
            return self.drag_to(map, view, to);
        }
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

    /// Puts the selected box in the middle of the view, stopping at the
    /// map's edges, so near one the box is off the middle instead of empty
    /// space showing. A map that fits the view stays centered as a whole.
    /// A [`FlowLayout::Grid`] map shows its links instead, and an open folder
    /// or a map of [`FlowLayout::Modules`] moves as little as it can.
    pub fn center_selected(&mut self, map: &MapLayout, (cols, rows): (usize, usize)) {
        if map.shape == FlowLayout::Grid {
            let now = self.scrolled.map(|_| self.placement(map, (cols, rows)));
            let to = grid::framed(map, (cols, rows), now);
            self.scroll = (to.scroll_x, to.scroll_y);
            self.scrolled = Some((0, 0));
            self.dragged = None;
            return;
        }
        if map.shape == FlowLayout::Modules || map.open_folder().is_some() {
            return self.keep_visible(map, (cols, rows));
        }
        let Some(b) = map.selected_card() else {
            // A folder is always on screen, and its cards show from the top.
            return self.reframe();
        };
        let axis = |at: usize, view: usize, size: usize| {
            at.saturating_sub(view / 2).min(size.saturating_sub(view))
        };
        self.scroll = (
            axis(b.x + b.width / 2, cols, map.width),
            axis(b.middle_row(), rows, map.height).min(b.y.saturating_sub(covered_rows(map))),
        );
        self.scrolled = Some(map.middle.unwrap_or_default());
        self.dragged = None;
    }

    /// Scrolls as little as needed so the selected box is in the view.
    pub fn keep_visible(&mut self, map: &MapLayout, (cols, rows): (usize, usize)) {
        let Some(b) = map.selected_card() else {
            // The open folder itself, whose name is at its top.
            if map.selected().is_some() && map.open_folder().is_some() {
                self.reframe();
            }
            return;
        };
        let now = self.placement(map, (cols, rows));
        let is_folder = map.open_folder().is_some();
        let covered = if is_folder { covered_rows(map) } else { 0 };
        let (top, height) = if is_folder {
            map.rows_in_folder(b)
        } else if map.shape == FlowLayout::Modules {
            let top = b.y.saturating_sub(modules::AIR);
            (top, b.y + b.height - top)
        } else {
            (b.y, b.height)
        };
        let wanted = (
            fit(now.scroll_x, b.x, b.width, cols),
            fit_under(covered, now.scroll_y, top, height, rows),
        );
        let is_there = wanted == (now.scroll_x, now.scroll_y) && map.open_folder().is_none();
        if self.scrolled.is_some() || !is_there {
            self.scrolled = Some(map.middle.unwrap_or_default());
        }
        self.scroll = wanted;
        let clamped = self.placement(map, (cols, rows));
        self.scroll = (clamped.scroll_x, clamped.scroll_y);
    }

    /// Puts view cell `(0, 0)` on map cell `origin`, which may be off the
    /// map: the map is dragged freely, but part of it stays in the view.
    pub fn drag_to(&mut self, map: &MapLayout, view: (usize, usize), origin: (isize, isize)) {
        let axis = |origin: isize, size: usize, view: usize, kept: usize| {
            let kept = kept.min(size).min(view).cast_signed();
            origin.clamp(kept - view.cast_signed(), size.cast_signed() - kept)
        };
        self.dragged = Some((
            axis(origin.0, map.width, view.0, KEPT_COLS),
            axis(origin.1, map.height, view.1, KEPT_ROWS),
        ));
        self.scrolled = Some(map.middle.unwrap_or_default());
    }

    /// Forgets how the user moved the view, to frame another map or zoom.
    pub(super) fn reframe(&mut self) {
        self.scroll = (0, 0);
        self.scrolled = None;
        self.dragged = None;
    }
}

#[cfg(test)]
#[path = "camera_tests.rs"]
mod tests;
