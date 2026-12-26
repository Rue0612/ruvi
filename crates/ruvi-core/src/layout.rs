//! Binary-tree split layout, tabpages, jump list, and change list.

use std::path::PathBuf;

use thiserror::Error;

use crate::coords::{BufferPoint, BufferRow};
use crate::editor::{BufferId, TabId, WindowId};

/// Errors returned by split layout tree mutations.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum LayoutError {
    /// Returned when attempting to close the last remaining window (`E444`).
    #[error("E444: Cannot close last window")]
    CannotCloseLastWindow,
    /// Returned when a target window ID does not exist in the layout tree.
    #[error("window {0:?} not found")]
    WindowNotFound(WindowId),
    /// Returned when closing would lose the unsaved changes of a file no
    /// other window shows (`E445`).
    #[error("E445: No write since last change in a file this would close")]
    UnsavedChanges(BufferId),
}

/// Maximum number of entries retained in [`JumpList`].
pub const MAX_JUMPS: usize = 100;

/// Maximum number of entries retained in [`ChangeList`].
pub const MAX_CHANGES: usize = 100;

/// Axis along which a split container divides its available rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SplitAxis {
    /// Top/bottom split (`:split`, `<C-w>s`).
    Horizontal,
    /// Left/right split (`:vsplit`, `<C-w>v`).
    Vertical,
}

/// Directional focus navigation across split panes (`<C-w>h/j/k/l` or `<C-Arrows>`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NavDirection {
    /// Navigate to the pane to the left.
    Left,
    /// Navigate to the pane below.
    Down,
    /// Navigate to the pane above.
    Up,
    /// Navigate to the pane to the right.
    Right,
}

/// Terminal-cell rectangle in 0-based screen coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rect {
    /// Top row (0-based).
    pub row: u16,
    /// Left column (0-based).
    pub col: u16,
    /// Width in terminal cells.
    pub width: u16,
    /// Height in terminal cells.
    pub height: u16,
}

/// Computed screen rectangle for a single visible window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WindowRect {
    /// Window identifier.
    pub window_id: WindowId,
    /// Allocated outer rectangle (including statusline row).
    pub rect: Rect,
}

/// Single separator line between adjacent split panes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Divider {
    /// Starting terminal row.
    pub row: u16,
    /// Starting terminal column.
    pub col: u16,
    /// Length in terminal cells.
    pub len: u16,
    /// `true` for a vertical `│` divider, `false` for horizontal `─`.
    pub vertical: bool,
}

/// Binary split tree node representing a tabpage's window layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LayoutNode {
    /// Single window leaf.
    Leaf(WindowId),
    /// Binary split dividing space between `first` and `second`.
    Split {
        /// Split orientation.
        axis: SplitAxis,
        /// Proportion allocated to `first`, in permille (`100..=900`).
        ratio_permille: u16,
        /// Top or left child subtree.
        first: Box<LayoutNode>,
        /// Bottom or right child subtree.
        second: Box<LayoutNode>,
    },
}

impl LayoutNode {
    /// Collects all window IDs in depth-first left-to-right / top-to-bottom order.
    #[must_use]
    pub fn window_ids(&self) -> Vec<WindowId> {
        let mut out = Vec::new();
        self.collect_window_ids(&mut out);
        out
    }

    fn collect_window_ids(&self, out: &mut Vec<WindowId>) {
        match self {
            Self::Leaf(id) => out.push(*id),
            Self::Split { first, second, .. } => {
                first.collect_window_ids(out);
                second.collect_window_ids(out);
            }
        }
    }

    /// Returns `true` if `target` is contained anywhere in this layout subtree.
    #[must_use]
    pub fn contains_window(&self, target: WindowId) -> bool {
        match self {
            Self::Leaf(id) => *id == target,
            Self::Split { first, second, .. } => {
                first.contains_window(target) || second.contains_window(target)
            }
        }
    }

    fn first_leaf(&self) -> WindowId {
        match self {
            Self::Leaf(id) => *id,
            Self::Split { first, .. } => first.first_leaf(),
        }
    }

    fn last_leaf(&self) -> WindowId {
        match self {
            Self::Leaf(id) => *id,
            Self::Split { second, .. } => second.last_leaf(),
        }
    }

    /// Splits `target` into a binary [`LayoutNode::Split`] containing `target` and `new_id`.
    ///
    /// Places `new_id` in `second` when `place_second` is `true` (`splitright`/`splitbelow`),
    /// or in `first` otherwise. Returns `false` if `target` was not found.
    pub fn split_window(
        &mut self,
        target: WindowId,
        new_id: WindowId,
        axis: SplitAxis,
        place_second: bool,
    ) -> bool {
        match self {
            Self::Leaf(id) if *id == target => {
                let (first, second) = if place_second {
                    (Box::new(Self::Leaf(target)), Box::new(Self::Leaf(new_id)))
                } else {
                    (Box::new(Self::Leaf(new_id)), Box::new(Self::Leaf(target)))
                };
                *self = Self::Split {
                    axis,
                    ratio_permille: 500,
                    first,
                    second,
                };
                true
            }
            Self::Leaf(_) => false,
            Self::Split { first, second, .. } => {
                first.split_window(target, new_id, axis, place_second)
                    || second.split_window(target, new_id, axis, place_second)
            }
        }
    }

    /// Removes `target` from the layout tree, collapsing its parent split, and returns
    /// the adjacent sibling [`WindowId`] to focus next.
    pub fn close_window(&mut self, target: WindowId) -> Result<WindowId, LayoutError> {
        if matches!(self, Self::Leaf(_)) {
            return Err(LayoutError::CannotCloseLastWindow);
        }
        if !self.contains_window(target) {
            return Err(LayoutError::WindowNotFound(target));
        }
        Ok(self.remove_existing_window(target))
    }

    fn remove_existing_window(&mut self, target: WindowId) -> WindowId {
        let Self::Split { first, second, .. } = self else {
            unreachable!("validated non-leaf containing target");
        };

        if matches!(**first, Self::Leaf(id) if id == target) {
            let focus = second.first_leaf();
            let surviving = std::mem::replace(second.as_mut(), Self::Leaf(focus));
            *self = surviving;
            return focus;
        }
        if matches!(**second, Self::Leaf(id) if id == target) {
            let focus = first.last_leaf();
            let surviving = std::mem::replace(first.as_mut(), Self::Leaf(focus));
            *self = surviving;
            return focus;
        }
        if first.contains_window(target) {
            first.remove_existing_window(target)
        } else {
            second.remove_existing_window(target)
        }
    }

    /// Collapses the layout tree to a single leaf for `target`, returning all closed window IDs.
    pub fn only_window(&mut self, target: WindowId) -> Vec<WindowId> {
        if !self.contains_window(target) {
            return Vec::new();
        }
        let closed = self
            .window_ids()
            .into_iter()
            .filter(|&id| id != target)
            .collect();
        *self = Self::Leaf(target);
        closed
    }

    /// Computes screen [`WindowRect`]s and [`Divider`]s within `area`, ensuring `active`
    /// remains visible on degenerate terminal dimensions (`width < 3` or `height < 3`).
    #[must_use]
    pub fn compute_layout_for_active(
        &self,
        area: Rect,
        active: WindowId,
    ) -> (Vec<WindowRect>, Vec<Divider>) {
        let mut rects = Vec::new();
        let mut dividers = Vec::new();
        self.layout_into(area, Some(active), &mut rects, &mut dividers);
        (rects, dividers)
    }

    #[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
    #[expect(
        clippy::cast_possible_truncation,
        reason = "sizes are clamped to a u16 width"
    )]
    fn layout_into(
        &self,
        area: Rect,
        active: Option<WindowId>,
        rects: &mut Vec<WindowRect>,
        dividers: &mut Vec<Divider>,
    ) {
        match self {
            Self::Leaf(window_id) => {
                rects.push(WindowRect {
                    window_id: *window_id,
                    rect: area,
                });
            }
            Self::Split {
                axis,
                ratio_permille,
                first,
                second,
            } => {
                let ratio = u32::from((*ratio_permille).clamp(100, 900));
                match axis {
                    SplitAxis::Vertical => {
                        if area.width < 3 {
                            let child = if active.is_some_and(|id| second.contains_window(id))
                                && !active.is_some_and(|id| first.contains_window(id))
                            {
                                second
                            } else {
                                first
                            };
                            child.layout_into(area, active, rects, dividers);
                            return;
                        }
                        let usable = area.width - 1;
                        let first_w = ((u32::from(usable) * ratio) / 1000)
                            .clamp(1, u32::from(usable - 1))
                            as u16;
                        let second_w = usable - first_w;
                        let div_col = area.col + first_w;
                        dividers.push(Divider {
                            row: area.row,
                            col: div_col,
                            len: area.height,
                            vertical: true,
                        });
                        first.layout_into(
                            Rect {
                                row: area.row,
                                col: area.col,
                                width: first_w,
                                height: area.height,
                            },
                            active,
                            rects,
                            dividers,
                        );
                        second.layout_into(
                            Rect {
                                row: area.row,
                                col: div_col + 1,
                                width: second_w,
                                height: area.height,
                            },
                            active,
                            rects,
                            dividers,
                        );
                    }
                    SplitAxis::Horizontal => {
                        if area.height < 3 {
                            let child = if active.is_some_and(|id| second.contains_window(id))
                                && !active.is_some_and(|id| first.contains_window(id))
                            {
                                second
                            } else {
                                first
                            };
                            child.layout_into(area, active, rects, dividers);
                            return;
                        }
                        let usable = area.height - 1;
                        let first_h = ((u32::from(usable) * ratio) / 1000)
                            .clamp(1, u32::from(usable - 1))
                            as u16;
                        let second_h = usable - first_h;
                        let div_row = area.row + first_h;
                        dividers.push(Divider {
                            row: div_row,
                            col: area.col,
                            len: area.width,
                            vertical: false,
                        });
                        first.layout_into(
                            Rect {
                                row: area.row,
                                col: area.col,
                                width: area.width,
                                height: first_h,
                            },
                            active,
                            rects,
                            dividers,
                        );
                        second.layout_into(
                            Rect {
                                row: div_row + 1,
                                col: area.col,
                                width: area.width,
                                height: second_h,
                            },
                            active,
                            rects,
                            dividers,
                        );
                    }
                }
            }
        }
    }

    /// Finds the best neighbor window from `from` in direction `dir` within `area`.
    #[must_use]
    pub fn navigate(&self, from: WindowId, dir: NavDirection, area: Rect) -> Option<WindowId> {
        let (rects, _) = self.compute_layout_for_active(area, from);
        let cur = rects.iter().find(|r| r.window_id == from)?.rect;

        let cur_right = cur.col.saturating_add(cur.width);
        let cur_bottom = cur.row.saturating_add(cur.height);
        let cur_cx2 = i32::from(cur.col) * 2 + i32::from(cur.width);
        let cur_cy2 = i32::from(cur.row) * 2 + i32::from(cur.height);

        rects
            .iter()
            .filter(|cand| cand.window_id != from)
            .filter_map(|cand| {
                let r = cand.rect;
                let r_right = r.col.saturating_add(r.width);
                let r_bottom = r.row.saturating_add(r.height);
                let (matches, primary_dist, overlap, perp_center_dist) = match dir {
                    NavDirection::Left => {
                        let ok = r_right <= cur.col;
                        let dist = cur.col.saturating_sub(r_right);
                        let ov = cur_bottom.min(r_bottom).saturating_sub(cur.row.max(r.row));
                        let cdist = cur_cy2.abs_diff(i32::from(r.row) * 2 + i32::from(r.height));
                        (ok, dist, ov, cdist)
                    }
                    NavDirection::Right => {
                        let ok = r.col >= cur_right;
                        let dist = r.col.saturating_sub(cur_right);
                        let ov = cur_bottom.min(r_bottom).saturating_sub(cur.row.max(r.row));
                        let cdist = cur_cy2.abs_diff(i32::from(r.row) * 2 + i32::from(r.height));
                        (ok, dist, ov, cdist)
                    }
                    NavDirection::Up => {
                        let ok = r_bottom <= cur.row;
                        let dist = cur.row.saturating_sub(r_bottom);
                        let ov = cur_right.min(r_right).saturating_sub(cur.col.max(r.col));
                        let cdist = cur_cx2.abs_diff(i32::from(r.col) * 2 + i32::from(r.width));
                        (ok, dist, ov, cdist)
                    }
                    NavDirection::Down => {
                        let ok = r.row >= cur_bottom;
                        let dist = r.row.saturating_sub(cur_bottom);
                        let ov = cur_right.min(r_right).saturating_sub(cur.col.max(r.col));
                        let cdist = cur_cx2.abs_diff(i32::from(r.col) * 2 + i32::from(r.width));
                        (ok, dist, ov, cdist)
                    }
                };
                if !matches {
                    return None;
                }
                Some((
                    (overlap == 0, primary_dist, perp_center_dist, cand.window_id),
                    cand.window_id,
                ))
            })
            .min_by_key(|(key, _)| *key)
            .map(|(_, id)| id)
    }

    /// Cycles through windows in DFS order (`<C-w>w` / `<C-w>W`).
    #[must_use]
    pub fn cycle_window(&self, from: WindowId, forward: bool) -> Option<WindowId> {
        let ids = self.window_ids();
        if ids.is_empty() {
            return None;
        }
        let Some(pos) = ids.iter().position(|&id| id == from) else {
            return ids.first().copied();
        };
        let next_pos = if forward {
            (pos + 1) % ids.len()
        } else {
            (pos + ids.len() - 1) % ids.len()
        };
        Some(ids[next_pos])
    }

    /// Resizes the nearest ancestor split along `axis` containing `target`.
    ///
    /// Positive `delta_permille` grows `target` (clamped to `100..=900`).
    #[expect(clippy::cast_sign_loss, reason = "the ratio is clamped to 100..=900")]
    pub fn resize_split(&mut self, target: WindowId, axis: SplitAxis, delta_permille: i16) -> bool {
        let Self::Split {
            axis: node_axis,
            ratio_permille,
            first,
            second,
        } = self
        else {
            return false;
        };

        let in_first = first.contains_window(target);
        let in_second = !in_first && second.contains_window(target);
        if !in_first && !in_second {
            return false;
        }

        let handled_inner = if in_first {
            first.resize_split(target, axis, delta_permille)
        } else {
            second.resize_split(target, axis, delta_permille)
        };
        if handled_inner {
            return true;
        }

        if *node_axis == axis {
            let signed = if in_first {
                i32::from(delta_permille)
            } else {
                -i32::from(delta_permille)
            };
            *ratio_permille = (i32::from(*ratio_permille) + signed).clamp(100, 900) as u16;
            true
        } else {
            false
        }
    }

    /// Recursively equalizes split ratios proportional to leaf counts along each axis (`<C-w>=`).
    pub fn equalize(&mut self) {
        if let Self::Split {
            axis,
            ratio_permille,
            first,
            second,
        } = self
        {
            let w_first = first.axis_leaf_count(*axis);
            let w_second = second.axis_leaf_count(*axis);
            let total = w_first + w_second;
            if let Some(ratio) = (w_first * 1000).checked_div(total) {
                *ratio_permille = ratio.clamp(100, 900) as u16;
            }
            first.equalize();
            second.equalize();
        }
    }

    fn axis_leaf_count(&self, axis: SplitAxis) -> u32 {
        match self {
            Self::Leaf(_) => 1,
            Self::Split {
                axis: node_axis,
                first,
                second,
                ..
            } => {
                let a = first.axis_leaf_count(axis);
                let b = second.axis_leaf_count(axis);
                if *node_axis == axis { a + b } else { a.max(b) }
            }
        }
    }
}

/// Tabpage owning a binary [`LayoutNode`] tree and its focused [`WindowId`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabPage {
    /// Tabpage identifier.
    pub id: TabId,
    /// Root layout tree for this tabpage.
    pub root: LayoutNode,
    /// Currently focused window inside this tabpage.
    pub active_window: WindowId,
    /// Optional custom tab label.
    pub label: Option<String>,
    /// The tab the user was in when a file opened in this one.
    pub opened_from: Option<TabId>,
}

impl TabPage {
    /// Creates a new [`TabPage`] containing a single [`LayoutNode::Leaf`].
    #[must_use]
    pub const fn new(id: TabId, window_id: WindowId) -> Self {
        Self {
            id,
            root: LayoutNode::Leaf(window_id),
            active_window: window_id,
            label: None,
            opened_from: None,
        }
    }
}

/// Single location recorded in [`JumpList`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JumpEntry {
    /// Target buffer identifier.
    pub buffer_id: BufferId,
    /// Optional file path for reopening closed buffers.
    pub path: Option<PathBuf>,
    /// 0-based buffer row.
    pub row: BufferRow,
    /// 0-based UTF-8 byte column within `row`.
    pub byte_col: usize,
}

/// Bounded Vim jump list (`<C-o>` / `<C-i>`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JumpList {
    entries: Vec<JumpEntry>,
    cursor: usize,
}

impl JumpList {
    /// Creates an empty [`JumpList`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records `entry` at the current position, truncating forward history and capping at [`MAX_JUMPS`].
    pub fn push(&mut self, entry: JumpEntry) {
        if self.cursor < self.entries.len() {
            self.entries.truncate(self.cursor);
        }
        if self.entries.last() == Some(&entry) {
            return;
        }
        self.entries.push(entry);
        if self.entries.len() > MAX_JUMPS {
            let overflow = self.entries.len() - MAX_JUMPS;
            self.entries.drain(..overflow);
        }
        self.cursor = self.entries.len();
    }

    /// Moves backward (`<C-o>`), saving `current` if at the tail of the list.
    pub fn jump_back(&mut self, current: JumpEntry) -> Option<JumpEntry> {
        if self.cursor == 0 {
            return None;
        }
        if self.cursor == self.entries.len() {
            if self.entries.last() != Some(&current) {
                self.entries.push(current);
                if self.entries.len() > MAX_JUMPS {
                    let overflow = self.entries.len() - MAX_JUMPS;
                    self.entries.drain(..overflow);
                }
                self.cursor = self.entries.len().saturating_sub(1);
            } else if self.cursor >= 2 {
                self.cursor -= 1;
            }
        }
        self.cursor = self.cursor.saturating_sub(1);
        self.entries.get(self.cursor).cloned()
    }

    /// Moves forward (`<C-i>`) toward newer jumps.
    pub fn jump_forward(&mut self) -> Option<JumpEntry> {
        if self.cursor + 1 >= self.entries.len() {
            return None;
        }
        self.cursor += 1;
        self.entries.get(self.cursor).cloned()
    }

    /// Returns all stored jump entries.
    #[must_use]
    pub fn entries(&self) -> &[JumpEntry] {
        &self.entries
    }

    /// Returns the number of stored entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if no jumps are recorded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Bounded per-editor change list (`g;` / `g,`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChangeList {
    entries: Vec<BufferPoint>,
    cursor: usize,
}

impl ChangeList {
    /// Creates an empty [`ChangeList`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a change location, capping history at [`MAX_CHANGES`].
    pub fn record(&mut self, point: BufferPoint) {
        if self.entries.last() == Some(&point) {
            self.cursor = self.entries.len();
            return;
        }
        self.entries.push(point);
        if self.entries.len() > MAX_CHANGES {
            let overflow = self.entries.len() - MAX_CHANGES;
            self.entries.drain(..overflow);
        }
        self.cursor = self.entries.len();
    }

    /// Updates the tail entry during coalesced Insert-mode typing, or pushes if empty.
    pub fn record_coalesced(&mut self, point: BufferPoint) {
        if let Some(last) = self.entries.last_mut() {
            *last = point;
            self.cursor = self.entries.len();
        } else {
            self.record(point);
        }
    }

    /// Steps backward to an older change position (`g;`).
    pub fn step_older(&mut self) -> Option<BufferPoint> {
        if self.cursor == 0 {
            return None;
        }
        self.cursor -= 1;
        self.entries.get(self.cursor).copied()
    }

    /// Steps forward to a newer change position (`g,`).
    pub fn step_newer(&mut self) -> Option<BufferPoint> {
        if self.cursor + 1 >= self.entries.len() {
            return None;
        }
        self.cursor += 1;
        self.entries.get(self.cursor).copied()
    }

    /// Returns all recorded change positions.
    #[must_use]
    pub fn entries(&self) -> &[BufferPoint] {
        &self.entries
    }

    /// Returns the number of recorded change positions.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if no changes are recorded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}
