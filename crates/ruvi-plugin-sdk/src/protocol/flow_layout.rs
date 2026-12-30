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
    /// A timeline: a board whose columns are the flow's stages, with an arrow
    /// from each card to those that wait for it to end.
    Stages,
    /// The parts of a program by module: the flow's `folders`, then what is
    /// in one, then one part with those that use it over it, those it uses
    /// under it, and its `detail` beside it. An edge says that `from` uses
    /// `to`, and the edges' order is the order of the cards in those rows.
    /// Cards that have a `place` can also be seen as `grid`. Like `around`,
    /// it has no step cards.
    Modules,
    /// The same parts from above, without the folders: each card in the cell
    /// its `place` says, counted from the first one. Only the links of the
    /// selected card show, dashed into it and solid out of it, and the view
    /// goes where most of them are. It can also be seen as `modules`.
    Grid,
}

/// A column of a flow's board or timeline. It is there also with no card in
/// it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowColumn {
    /// Its heading, and the `group` or `stage` of the cards in it.
    pub label: String,
    /// Style of the heading.
    #[serde(default)]
    pub style: FlowStyle,
}

/// Something a plugin can do with a whole `tree` map, whatever node is
/// selected. Unlike a node's action, it never asks for a line of text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowMapAction {
    /// Action identifier returned in `ui/flow/action`, with no node.
    pub id: String,
    /// What it does, as the right-click menu says it.
    pub label: String,
    /// Fewer words for the bar under the map; the label when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// The letter or digit that runs it, unless the user's `[keymaps.map]`
    /// has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<char>,
}
