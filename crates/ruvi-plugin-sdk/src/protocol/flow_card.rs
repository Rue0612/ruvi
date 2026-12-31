//! What a node of a map of cards shows, and where it is.

use serde::{Deserialize, Serialize};

use super::flow::FlowStyle;

/// The border of a [`FlowCard`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FlowBorder {
    /// A filled card with a bar on its left.
    #[default]
    None,
    /// Two lines.
    Double,
    /// Round corners.
    Rounded,
    /// A dashed line.
    Dashed,
    /// One plain line, square corners.
    Square,
    /// A folder: a tab with the card's label over a tinted body, no line
    /// around it.
    Folder,
    /// The folder that fills the map: the other cards of its `map` stand
    /// inside it in rows, in the order the plugin sent them. Their `place` is
    /// not used, and no line is drawn. A second one on the same map is a card
    /// like the others.
    OpenFolder,
    /// A line across an open folder: the card's label, its title, the first
    /// of its lines and its status. The cursor skips one with no actions,
    /// unless it waits for the user. On any other map it is a plain card.
    Heading,
}

/// A run of text of a [`FlowCard`] with one style.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowSpan {
    /// Text; control characters are dropped.
    #[serde(default)]
    pub text: String,
    /// Style of the text.
    #[serde(default)]
    pub style: FlowStyle,
    /// In a card's lines: it and what follows go to the right end.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub right: bool,
    /// In a card's lines: a bar before the text, in the line's free room.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<FlowProgress>,
}

/// How far something is, drawn as a bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowProgress {
    /// Steps done.
    pub done: u32,
    /// All steps.
    pub total: u32,
}

/// What a node of an `around` map shows beside its title.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowCard {
    /// What the node is (`PROJECT`).
    #[serde(default)]
    pub label: String,
    /// The border, which tells one kind of node from another.
    #[serde(default)]
    pub border: FlowBorder,
    /// Style of the border or bar.
    #[serde(default)]
    pub style: FlowStyle,
    /// Shown at the right end of the title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<FlowSpan>,
    /// The lines under the title.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<Vec<FlowSpan>>,
    /// Name of the map the card is on; without one, the outer map.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map: Option<String>,
    /// Its fixed place on that map. Without one it takes the free place
    /// nearest to the middle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<FlowPlace>,
    /// Name of the map it opens. Several cards may open the same one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opens: Option<String>,
    /// The stage of the timeline the card is in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    /// The folder of the timeline, or of a `modules` map, the card is in: the
    /// id of one of the flow's `folders`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// The `heading` of an open folder the card stands under: the id of its
    /// node. A card without one, or with an id that is no heading there, comes
    /// before them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub under: Option<String>,
    /// The nodes that have to end before this one can start: the arrows of
    /// the timeline. An id that is not there draws none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<String>,
    /// It waits for the user. The first line counts these cards, and a key
    /// goes from one to the next.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waits: bool,
    /// An explanation in a wide box beside the card, for what is too long for
    /// a card. A `modules` map shows it beside the one part it is on. The
    /// cursor never goes to the box.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub detail: Vec<FlowDetail>,
}

/// One text of the explanation beside a card.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowDetail {
    /// A heading over the text (`what changed`). Empty goes on with the text
    /// before it.
    #[serde(default)]
    pub label: String,
    /// Style of the heading.
    #[serde(default)]
    pub style: FlowStyle,
    /// The text, which wraps.
    #[serde(default)]
    pub text: String,
}

/// A place on an `around` map, counted from the card in the middle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowPlace {
    /// Columns to the right; negative to the left.
    pub column: i16,
    /// Rows down; negative up.
    pub row: i16,
}
