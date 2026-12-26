//! Where the view sits on a map: centered, scrolled by the keys, or
//! dragged freely with the mouse.

use super::nav::{MapDirection, PAN_ROWS};
use super::{MapLayout, MapView};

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

    /// Scrolls as little as needed so the selected box is in the view.
    pub fn keep_visible(&mut self, map: &MapLayout, (cols, rows): (usize, usize)) {
        let Some(b) = map.selected() else {
            return;
        };
        if self.dragged.is_some() {
            let (x, y) = self.placement(map, (cols, rows)).origin();
            let fit = |origin: isize, start: usize, size: usize, view: usize| {
                let (start, size, view) =
                    (start.cast_signed(), size.cast_signed(), view.cast_signed());
                if start < origin {
                    start
                } else if start + size > origin + view {
                    (start + size - view).min(start)
                } else {
                    origin
                }
            };
            let to = (fit(x, b.x, b.width, cols), fit(y, b.y, b.height, rows));
            if to != (x, y) {
                self.drag_to(map, (cols, rows), to);
            }
            return;
        }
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
