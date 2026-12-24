//! The cards of an [`FlowLayout::Around`] map: what a node shows beside its
//! title, and the limits that keep a card small.

use super::types::{FlowError, FlowStyle};
use super::validate::sanitize_checked_single;

/// Most lines under a card's title.
pub const MAX_CARD_LINES: usize = 4;
/// Most runs of text in one line of a card, or in a map's summary.
pub const MAX_LINE_SPANS: usize = 12;
/// Maximum character length of one run of text.
pub const MAX_SPAN_CHARS: usize = 120;
/// Maximum character length of a card's label.
pub const MAX_CARD_LABEL_CHARS: usize = 24;

/// How the map of a flow places its nodes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlowLayout {
    /// A tree from left to right, beside the flow's step cards.
    #[default]
    Tree,
    /// Each hub (a node no edge reaches) in the middle, with its nodes
    /// around it. The flow has no step cards.
    Around,
}

/// The border of a card.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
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
}

/// A run of text with one style.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlowSpan {
    /// The text, on one line.
    pub text: String,
    /// Theme role of the text.
    pub style: FlowStyle,
}

/// What a node shows beside its title.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlowCardState {
    /// What the node is (`PROJECT`).
    pub label: String,
    /// The card's border.
    pub border: FlowBorder,
    /// Theme role of the border or bar.
    pub style: FlowStyle,
    /// Shown at the right end of the title.
    pub status: Option<FlowSpan>,
    /// The lines under the title.
    pub lines: Vec<Vec<FlowSpan>>,
}

fn validate_span(
    FlowSpan { text, style }: FlowSpan,
    field: &'static str,
) -> Result<FlowSpan, FlowError> {
    let text = sanitize_checked_single(&text, field, MAX_SPAN_CHARS)?;
    Ok(FlowSpan { text, style })
}

/// Checks one line of text: a card's, or the map's summary.
pub(super) fn validate_line(
    raw: Vec<FlowSpan>,
    field: &'static str,
) -> Result<Vec<FlowSpan>, FlowError> {
    if raw.len() > MAX_LINE_SPANS {
        return Err(FlowError::TooMuchText(field));
    }
    raw.into_iter().map(|s| validate_span(s, field)).collect()
}

pub(super) fn validate_card(raw: FlowCardState) -> Result<FlowCardState, FlowError> {
    if raw.lines.len() > MAX_CARD_LINES {
        return Err(FlowError::TooMuchText("card"));
    }
    let status = raw.status.map(|s| validate_span(s, "card.status"));
    let lines = raw.lines.into_iter();
    Ok(FlowCardState {
        label: sanitize_checked_single(&raw.label, "card.label", MAX_CARD_LABEL_CHARS)?,
        status: status.transpose()?,
        lines: lines
            .map(|line| validate_line(line, "card.lines"))
            .collect::<Result<_, _>>()?,
        ..raw
    })
}
