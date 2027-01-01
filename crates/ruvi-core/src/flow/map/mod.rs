//! The map of a flow, drawn in a tab of its own (decision 0031 and its
//! 2026-12-22 amendment): a left-to-right tidy tree rooted at the flow's
//! first node, with one box Ruvi draws for each `group` label between the
//! root and the group's nodes.
//!
//! Everything here is frontend-agnostic (AGENTS.md rule 10): the layout is
//! in cells, and a frontend only draws it. The map is built from any flow's
//! nodes and edges, whatever made them.

mod afar;
mod around;
mod board;
mod build;
mod camera;
mod columns;
mod folder_row;
mod folders;
mod follow;
mod grid;
mod modules;
mod nav;
mod one_part;
mod open_folder;
mod path_steps;
mod paths;
mod place;
mod placed;
mod tidy;
mod views;
mod wrap;

use std::cell::RefCell;
use std::sync::Arc;

pub use self::around::{CARD_COLUMN_GAP, around_layout_calls};
pub use self::board::{BOARD_HEAD_ROWS, MapColumn, has_top_row};
pub use self::camera::MapPlacement;
pub use self::folder_row::MapFoldersLayout;
pub use self::folders::{FoldersPlace, MapFolders};
pub use self::nav::{MapDirection, PAN_ROWS};
pub use self::one_part::{MapCaption, MapDetail};
pub use self::place::hidden_label;
pub use self::wrap::{width as text_width, wrap as wrap_text};

use super::card::{FlowCardState, FlowLayout, FlowSpan};
use super::mark::{BoxMark, MarkPlace};
use super::paths::JointMark;
use super::types::{FlowNodeKind, FlowStyle};

/// The id of the box Ruvi draws for group `label` starts with this, so it
/// never clashes with a node id from the plugin (those are sanitized and
/// cannot hold a newline).
pub const GROUP_ID_PREFIX: &str = "\ngroup:";

/// How much of the map shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum MapZoom {
    /// Furthest out: each group is one box that counts its nodes. On a map of
    /// cards, each card is narrower and says less.
    Groups,
    /// The whole map, titles only, with the links drawn.
    #[default]
    Titles,
    /// Each box also says what its change is, on a second line, and the
    /// selected one grows until its explanation fits inside it.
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
    /// A card that counts those a row has no room for.
    More,
    /// An open folder, around the cards of its parts.
    Open,
    /// A closed folder as a tab over the open one.
    Tab,
    /// The tab of the open folder.
    OpenTab,
    /// A closed folder beside the open one.
    Beside,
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
    /// The second line: what changed, or how much a group holds. Empty when
    /// there is nothing to say, or only titles show.
    pub note: Vec<FlowSpan>,
    /// Ruvi's own mark on it. A group has one while a node that is hidden in
    /// it can run.
    pub mark: Option<BoxMark>,
    /// Theme role of its bar, when the plugin gave it one.
    pub style: FlowStyle,
    /// The explanation lines under those, wrapped (empty unless the box
    /// grew). An empty first line parts them from [`Self::note`].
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
    /// What is at the right end of its title's line, on a box that is a row of
    /// a list, as on the map of paths.
    pub row_end: Option<Vec<FlowSpan>>,
    /// Whether the cursor skips it: it only says what is around or under it.
    pub is_label: bool,
    /// What the box shows as a card of an [`FlowLayout::Around`] map.
    pub card: Option<FlowCardState>,
}

impl MapBox {
    /// Whether it has a line between its title and its explanation.
    #[must_use]
    pub fn has_note(&self) -> bool {
        !self.note.is_empty()
            || self
                .mark
                .as_ref()
                .is_some_and(|m| m.place == MarkPlace::Note)
    }

    /// The row at the middle of the box, where links meet it.
    #[must_use]
    pub const fn middle_row(&self) -> usize {
        self.y + self.height.saturating_sub(1) / 2
    }

    /// Whether cell `(col, row)` is in the box.
    const fn holds(&self, col: usize, row: usize) -> bool {
        col >= self.x && col < self.x + self.width && row >= self.y && row < self.y + self.height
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

/// A line between two boxes of a path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapJoint {
    /// Column of its mark.
    pub x: usize,
    /// Its row.
    pub y: usize,
    pub mark: MapMark,
    pub text: String,
}

/// What a line between two boxes starts with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapMark {
    /// As the path says.
    Path(JointMark),
    /// The main way, going on beside a branch.
    Way,
    /// A branch that leaves where the main way ends.
    LastFork,
}

/// The shape of a card of the map behind a hub's own map, in the cells of
/// the hub's map: it can start left of it or above it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapShape {
    /// Left column.
    pub x: isize,
    /// Top row.
    pub y: isize,
    /// Width in cells.
    pub width: usize,
    /// Height in rows.
    pub height: usize,
}

impl MapShape {
    /// Whether map cell `(x, y)` is in the shape.
    #[must_use]
    pub const fn holds(&self, x: isize, y: isize) -> bool {
        x >= self.x
            && y >= self.y
            && x < self.x + self.width.cast_signed()
            && y < self.y + self.height.cast_signed()
    }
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
    /// The lines between the boxes of a path.
    pub joints: Vec<MapJoint>,
    /// The cards of the whole map, seen behind a hub's own: moved so that
    /// the hub is behind itself.
    pub behind: Vec<MapShape>,
    /// The titles of the maps on the way to this one, itself last, on a map
    /// whose cards say where they go. On a map of a program's parts, the
    /// folder of the selected card and that card.
    pub trail: Vec<String>,
    /// The cell the view centers on while the user has not moved it. It
    /// depends only on the cards next to the middle, so one that comes
    /// further out moves nothing.
    pub middle: Option<(usize, usize)>,
    /// The group or hub whose own map this is, for the breadcrumb trail;
    /// `None` on the whole flow's map.
    pub level: Option<String>,
    /// The columns of a board, from left to right; empty on any other map.
    pub columns: Vec<MapColumn>,
    /// The folders over a timeline or beside an open one, which stay on
    /// screen.
    pub folders: MapFolders,
    /// Whether the cards are a list: one row each, and no space between them.
    pub list: bool,
    /// Whether it is a map of cards seen from afar.
    pub from_afar: bool,
    /// How the boxes are placed, and so how the links run.
    pub shape: FlowLayout,
    /// Precomputed hub-entry state for [`FlowLayout::Around`] maps.
    pub can_enter_hub: bool,
    /// The columns a link between two cards may go round, beyond half as
    /// long again as the straight way, before it is left out.
    pub line_detour: usize,
    /// The folder around the cards: the one whose parts they are, or the
    /// open one that the map is.
    pub block: Option<MapBox>,
    /// The explanation beside the card of the one part the map is of. That
    /// card is the first one.
    pub detail: Option<MapDetail>,
    /// What the cards over and under that one are; empty on any other map.
    pub captions: Vec<MapCaption>,
}

impl MapLayout {
    /// The id of the box at map cell `(col, row)`.
    #[must_use]
    pub fn hit_test(&self, col: usize, row: usize) -> Option<&str> {
        let hit = self.boxes.iter().find(|b| b.holds(col, row));
        let hit = hit.filter(|b| !b.is_label);
        let hit = hit.or_else(|| self.folder_at((col, row)));
        hit.map(|b| b.id.as_str())
    }

    /// The box with id `id`.
    #[must_use]
    pub fn find(&self, id: &str) -> Option<&MapBox> {
        self.boxes.iter().find(|b| b.id == id)
    }

    /// The selected box, or the selected folder: one over a timeline, or the
    /// open one around the cards.
    #[must_use]
    pub fn selected(&self) -> Option<&MapBox> {
        let folders = self.folders.boxes.iter();
        let boxes = self.boxes.iter().chain(folders).chain(&self.block);
        boxes.into_iter().find(|b| b.selected)
    }

    /// The selected box, unless it is a folder, which is always on screen.
    pub(super) fn selected_card(&self) -> Option<&MapBox> {
        self.boxes.iter().find(|b| b.selected)
    }

    /// Rows at the top of a board that stay on screen while its cards scroll
    /// under them: the folders and the headings.
    #[must_use]
    pub fn head_rows(&self) -> usize {
        self.folders.rows() + BOARD_HEAD_ROWS
    }

    /// Whether the label and status of a card can have a row of their own.
    #[must_use]
    pub const fn has_top_rows(&self) -> bool {
        self.shape.is_board() && !self.list
    }
}

/// Sizes that come from the user's options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapSizes {
    /// The widest a paragraph gets (`textwidth`): a growing box wraps its
    /// explanation at this width, or sooner to leave the other columns in the
    /// view.
    pub textwidth: usize,
    /// Columns and rows of the view: the cards of an
    /// [`FlowLayout::Around`] map take their size from it, and a growing box
    /// its width.
    pub view: (usize, usize),
    /// `map_line_detour`: see [`MapLayout::line_detour`].
    pub line_detour: usize,
}

/// A map the user went through to the one on screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapStep {
    /// Its name; `None` is the outer map.
    pub map: Option<String>,
    /// The card that was opened there.
    pub card: String,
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
    pub(super) is_under: bool,
    pub(super) came: Vec<MapStep>,
    pub(super) folders: MapFoldersLayout,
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
    /// The group (its label), hub (its id) or named map entered: the map
    /// shows its own map.
    pub level: Option<String>,
    /// The named maps the user came through, the outer one first.
    pub came: Vec<MapStep>,
    /// The middle of the map when [`Self::scroll`] was set, so that cards
    /// that come later don't move what is on screen. `None` until the user
    /// moved the view: a map with a middle is centered then.
    pub scrolled: Option<(usize, usize)>,
    /// The map cell at the view's top left after the user dragged the map,
    /// which may be off the map. It holds until the view is framed again.
    pub dragged: Option<(isize, isize)>,
    /// The last selected card that is on the board or timeline, to go back to
    /// from the card that holds it.
    pub kept: Option<String>,
    /// Whether the selected card is among those the part on screen uses. A
    /// part linked both ways is also among those that use it.
    pub is_under: bool,
    /// Where the closed folders stand (`map_folders_layout`).
    pub folders: MapFoldersLayout,
    /// Cached layout reused while flow revision, view state, and sizes match.
    pub cache: MapLayoutCache,
}

impl PartialEq for MapView {
    fn eq(&self, other: &Self) -> bool {
        self.zoom == other.zoom
            && self.selected == other.selected
            && self.scroll == other.scroll
            && self.level == other.level
            && self.came == other.came
            && self.kept == other.kept
            && self.is_under == other.is_under
            && self.folders == other.folders
            && self.scrolled == other.scrolled
            && self.dragged == other.dragged
    }
}

impl Eq for MapView {}

#[cfg(test)]
#[path = "map_tests.rs"]
mod tests;
