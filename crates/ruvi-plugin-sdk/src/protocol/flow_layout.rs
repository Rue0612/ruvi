//! How the map of a `ui/flow` places its nodes.

use serde::{Deserialize, Serialize};

use super::flow::FlowStyle;

/// How the map of a flow places its nodes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FlowLayout {
    /// A tree from left to right, beside the step cards of a review or tour.
    #[default]
    Tree,
    /// Each node no edge reaches in the middle, with its nodes around it.
    /// Always a map: it has no step cards.
    Around,
    /// A board: the cards of each [`FlowColumn`] one under the other. Like
    /// `around`, it has no step cards.
    Columns,
}

/// A column of a flow's board. It is there also with no card in it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowColumn {
    /// Its heading, and the `group` of the nodes in it.
    pub label: String,
    /// Style of the heading.
    #[serde(default)]
    pub style: FlowStyle,
}
