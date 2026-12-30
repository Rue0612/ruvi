//! Why a flow is refused.

use thiserror::Error;

use super::card::MAX_CARD_AFTER;
use super::types::{
    MAX_FLOW_ACTIONS, MAX_FLOW_COLUMNS, MAX_FLOW_FILTERS, MAX_FLOW_FOLDERS, MAX_FLOW_TAGS,
    MAX_FLOWS_PER_PLUGIN,
};

/// Validation and ownership errors for flow store operations.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum FlowError {
    /// Empty or invalid plugin owner name.
    #[error("plugin name must not be empty")]
    EmptyPlugin,
    /// Plugin exceeded [`MAX_FLOWS_PER_PLUGIN`].
    #[error("at most {MAX_FLOWS_PER_PLUGIN} flows may be open per plugin")]
    TooManyFlows,
    /// Flow id does not exist or belongs to another plugin.
    #[error("flow {0} is not open")]
    NotFound(u64),
    /// Flow must contain at least one node.
    #[error("flow must contain at least one node")]
    EmptyNodes,
    /// Node count exceeded what the layout allows.
    #[error("flow may have at most {0} nodes")]
    TooManyNodes(usize),
    /// Edge count exceeded what the layout allows.
    #[error("flow may have at most {0} edges")]
    TooManyEdges(usize),
    /// A card is further than [`super::MAX_PLACE`] from the middle.
    #[error(
        "a card's place may be at most {} columns or rows from the middle",
        super::MAX_PLACE
    )]
    PlaceTooFar,
    /// Action count on a node exceeded what the layout allows.
    #[error("node `{0}` may have at most {1} actions")]
    TooManyActions(String, usize),
    /// More actions of a whole map than [`MAX_FLOW_ACTIONS`].
    #[error("a map may have at most {MAX_FLOW_ACTIONS} actions")]
    TooManyMapActions,
    /// Actions of a whole map on one of cards, whose actions its cards have.
    #[error("only a `tree` map has `actions`: give them to the cards")]
    MapActionsOnCards,
    /// Duplicate or empty identifier.
    #[error("invalid or duplicate id `{0}`")]
    InvalidId(String),
    /// A review target whose lines can't be looked up.
    #[error(
        "the review target of `{0}` needs `file` with `line`, no `hunk`, and `endLine` not before `line`"
    )]
    InvalidLines(String),
    /// Field exceeded its character limit.
    #[error("{field} exceeds maximum length of {max} characters")]
    TextTooLong {
        /// Name of the offending field.
        field: &'static str,
        /// Allowed character limit.
        max: usize,
    },
    /// A card or summary has more lines or runs of text than allowed.
    #[error("{0} has too many lines or runs of text")]
    TooMuchText(&'static str),
    /// A card named more than [`MAX_CARD_AFTER`] others that end first.
    #[error("a card may come after at most {MAX_CARD_AFTER} others")]
    TooManyBefore,
    /// Reference to a node id that does not exist in the flow.
    #[error("unknown node `{0}`")]
    UnknownNode(String),
    /// Layer filter count exceeded [`MAX_FLOW_FILTERS`].
    #[error("flow may have at most {MAX_FLOW_FILTERS} layer filters")]
    TooManyFilters,
    /// Column count exceeded [`MAX_FLOW_COLUMNS`].
    #[error("flow may have at most {MAX_FLOW_COLUMNS} columns")]
    TooManyColumns,
    /// Folder count exceeded [`MAX_FLOW_FOLDERS`].
    #[error("flow may have at most {MAX_FLOW_FOLDERS} folders")]
    TooManyFolders,
    /// Tag count on a node or edge exceeded [`MAX_FLOW_TAGS`].
    #[error("`{0}` may have at most {MAX_FLOW_TAGS} tags")]
    TooManyTags(String),
    /// Reference to a filter id that does not exist in `filters`.
    #[error("unknown layer filter `{0}`")]
    UnknownFilter(String),
}
