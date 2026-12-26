//! The map of a flow, drawn in a tab of its own (decision 0031 and its
//! 2026-12-22 amendment): a left-to-right tidy tree rooted at the flow's
//! first node, with one box Ruvi draws for each `group` label between the
//! root and the group's nodes.
//!
//! Everything here is frontend-agnostic (AGENTS.md rule 10): the layout is
//! in cells, and a frontend only draws it. The map is built from any flow's
//! nodes and edges, whatever made them.

mod around;
mod build;
mod nav;
mod place;
mod tidy;
mod wrap;

use std::cell::RefCell;
use std::sync::Arc;

pub use self::around::{CARD_COLUMN_GAP, around_layout_calls};
pub use self::nav::{MapDirection, MapPlacement, PAN_ROWS};
pub use self::place::hidden_label;
pub use self::wrap::{width as text_width, wrap as wrap_text};

use super::card::{FlowCardState, FlowLayout};
use super::types::{FlowNodeKind, FlowStyle};

/// The id of the box Ruvi draws for group `label` starts with this, so it
/// never clashes with a node id from the plugin (those are sanitized and
/// cannot hold a newline).
pub const GROUP_ID_PREFIX: &str = "\ngroup:";

/// How much of the map shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum MapZoom {
    /// Furthest out: each group is one box that counts its nodes.
    Groups,
    /// The whole map, titles only, with the links drawn.
    #[default]
    Titles,
    /// The selected node and its neighbors grow until their explanation
    /// fits inside them.
    Part,
}

impl MapZoom {
    /// One level closer, or `None` at the closest one.
    #[must_use]
    pub const fn closer(self) -> Option<Self> {
        match self {
            Self::Groups => Some(Self::Titles),
            Self::Titles => Some(Self::Part),
            Self::Part => None,
        }
    }

    /// One level further out, or `None` at the furthest one.
    #[must_use]
    pub const fn further(self) -> Option<Self> {
        match self {
            Self::Groups => None,
            Self::Titles => Some(Self::Groups),
            Self::Part => Some(Self::Titles),
        }
    }
}

/// What a box of the map stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapBoxKind {
    /// A node of the flow, with its tone.
    Node(FlowNodeKind),
    /// A group Ruvi draws for a `group` label; `hidden` counts the nodes it
    /// holds while they are collapsed into it (0 while they show).
    Group {
        /// Nodes collapsed into the group box.
        hidden: usize,
        /// The color its nodes give it.
        tone: GroupTone,
    },
}

/// The color a group box gets from its nodes, never from the plugin, so a
/// group cannot hide a risk among its nodes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GroupTone {
    /// No node is a risk, and the group counts nothing.
    #[default]
    Plain,
    /// The group counts its nodes and none is a risk.
    Ok,
    /// At least one of its nodes is a risk.
    Risk,
}

/// One box of the map, in map cells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapBox {
    /// Node id, or [`GROUP_ID_PREFIX`] and the label for a group box.
    pub id: String,
    /// The title on the first line.
    pub title: String,
    /// The explanation lines under the title, wrapped (empty unless the
    /// box grew).
    pub body: Vec<String>,
    /// What the box stands for.
    pub kind: MapBoxKind,
    /// Left column.
    pub x: usize,
    /// Top row.
    pub y: usize,
    /// Width in cells, the left line included.
    pub width: usize,
    /// Height in rows.
    pub height: usize,
    /// Whether the box is the selected one.
    pub selected: bool,
    /// Whether the active layer filter leaves the box out.
    pub dimmed: bool,
    /// What the box shows as a card of an [`FlowLayout::Around`] map.
    pub card: Option<FlowCardState>,
}

impl MapBox {
    /// Whether the box is one Ruvi draws for a group.
    #[must_use]
    pub const fn is_group(&self) -> bool {
        matches!(self.kind, MapBoxKind::Group { .. })
    }

    /// The row at the middle of the box, where links meet it.
    #[must_use]
    pub const fn middle_row(&self) -> usize {
        self.y + self.height.saturating_sub(1) / 2
    }
}

/// A link between two boxes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapLink {
    /// Index of the box the link leaves, in [`MapLayout::boxes`].
    pub from: usize,
    /// Index of the box the link reaches.
    pub to: usize,
    /// Whether the link is part of the tree (parent to child); other links
    /// are the flow's edges drawn over the tree.
    pub tree: bool,
    /// The edge's label, if any.
    pub label: Option<String>,
    /// Theme role of the edge.
    pub style: FlowStyle,
    /// Whether the active layer filter leaves the link out.
    pub dimmed: bool,
}

/// The map laid out in cells.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MapLayout {
    /// Width of the whole map.
    pub width: usize,
    /// Height of the whole map.
    pub height: usize,
    /// Every box, the root first.
    pub boxes: Vec<MapBox>,
    /// Every link.
    pub links: Vec<MapLink>,
    /// The group or hub whose own map this is, for the breadcrumb trail;
    /// `None` on the whole flow's map.
    pub level: Option<String>,
    /// How the boxes are placed, and so how the links run.
    pub shape: FlowLayout,
    /// Precomputed hub-entry state for [`FlowLayout::Around`] maps.
    pub(crate) can_enter_hub: bool,
}

impl MapLayout {
    /// The id of the box at map cell `(col, row)`.
    #[must_use]
    pub fn hit_test(&self, col: usize, row: usize) -> Option<&str> {
        self.boxes
            .iter()
            .find(|b| col >= b.x && col < b.x + b.width && row >= b.y && row < b.y + b.height)
            .map(|b| b.id.as_str())
    }

    /// The box with id `id`.
    #[must_use]
    pub fn find(&self, id: &str) -> Option<&MapBox> {
        self.boxes.iter().find(|b| b.id == id)
    }

    /// The selected box.
    #[must_use]
    pub fn selected(&self) -> Option<&MapBox> {
        self.boxes.iter().find(|b| b.selected)
    }
}

/// Sizes that come from the user's options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapSizes {
    /// The widest a paragraph gets (`textwidth`): a growing box wraps its
    /// explanation at this width.
    pub textwidth: usize,
    /// Columns and rows of the view: the cards of an
    /// [`FlowLayout::Around`] map take their size from it.
    pub view: (usize, usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct LayoutKey {
    pub(super) flow_id: u64,
    pub(super) revision: u64,
    pub(super) nodes_len: usize,
    pub(super) edges_len: usize,
    pub(super) zoom: MapZoom,
    pub(super) selected: Option<String>,
    pub(super) level: Option<String>,
    pub(super) sizes: MapSizes,
}

#[derive(Clone, Debug)]
struct CachedLayout {
    key: LayoutKey,
    layout: Arc<MapLayout>,
}

/// Dirty-tracked cache of the last laid-out [`MapLayout`] for a [`MapView`].
#[derive(Clone, Debug, Default)]
pub struct MapLayoutCache(RefCell<Option<CachedLayout>>);

impl MapLayoutCache {
    pub(super) fn get_or_insert_with(
        &self,
        key: LayoutKey,
        compute: impl FnOnce() -> MapLayout,
    ) -> Arc<MapLayout> {
        if let Some(entry) = self.0.borrow().as_ref()
            && entry.key == key
        {
            return Arc::clone(&entry.layout);
        }
        let layout = Arc::new(compute());
        *self.0.borrow_mut() = Some(CachedLayout {
            key,
            layout: Arc::clone(&layout),
        });
        layout
    }
}

/// What the user sees of one map: how close, which box, and where the
/// view is. The flow itself stays in its [`super::FlowSession`].
#[derive(Clone, Debug, Default)]
pub struct MapView {
    /// How much of the map shows.
    pub zoom: MapZoom,
    /// The selected box; `None` selects the flow's active node.
    pub selected: Option<String>,
    /// Top-left map cell of the view, when the map is wider or taller
    /// than the view.
    pub scroll: (usize, usize),
    /// The group (its label) or hub (its id) entered: the map shows its own
    /// map.
    pub level: Option<String>,
    /// Cached layout reused while flow revision, view state, and sizes match.
    pub cache: MapLayoutCache,
}

impl PartialEq for MapView {
    fn eq(&self, other: &Self) -> bool {
        self.zoom == other.zoom
            && self.selected == other.selected
            && self.scroll == other.scroll
            && self.level == other.level
    }
}

impl Eq for MapView {}

#[cfg(test)]
#[path = "map_tests.rs"]
mod tests;
