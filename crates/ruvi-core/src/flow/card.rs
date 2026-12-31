//! The cards of an [`FlowLayout::Around`] map: what a node shows beside its
//! title, and the limits that keep a card small.

use super::error::FlowError;
use super::types::{FlowStyle, MAX_GROUP_CHARS};
use super::validate::{sanitize_checked_single, sanitize_single_line};

/// Most lines under a card's title.
pub const MAX_CARD_LINES: usize = 4;
/// Most runs of text in one line of a card, or in a map's summary.
pub const MAX_LINE_SPANS: usize = 12;
/// Maximum character length of one run of text.
pub const MAX_SPAN_CHARS: usize = 120;
/// Maximum character length of a card's label.
pub const MAX_CARD_LABEL_CHARS: usize = 24;

/// Most nodes that have to end before one.
pub const MAX_CARD_AFTER: usize = 16;
/// Maximum character length of the name of a map among a flow's views.
pub const MAX_VIEW_NAME_CHARS: usize = 16;
/// Most texts of the explanation beside a card.
pub const MAX_DETAILS: usize = 8;
/// Maximum character length of one of them.
pub const MAX_DETAIL_CHARS: usize = 512;
/// Maximum character length of the name of a map.
pub const MAX_MAP_NAME_CHARS: usize = 80;
/// The furthest a card can be from the middle, in columns or rows.
pub const MAX_PLACE: i16 = 64;

/// How the map of a flow places its nodes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlowLayout {
    /// A tree from left to right, beside the flow's step cards.
    #[default]
    Tree,
    /// Each hub (a node no edge reaches) in the middle, with its nodes
    /// around it. The flow has no step cards.
    Around,
    /// A board: the nodes of each column in cards one under the other. The
    /// flow has no step cards.
    Columns,
    /// A timeline: a board of the flow's stages, with arrows between cards.
    Stages,
    /// The parts of a program by module: folders, what is in one, and one
    /// part with those linked to it. The flow has no step cards.
    Modules,
    /// The same parts from above: each in its own cell, with the links of the
    /// selected one. The flow has no step cards.
    Grid,
}

impl FlowLayout {
    /// Whether the cards are in columns with a heading.
    #[must_use]
    pub const fn is_board(self) -> bool {
        matches!(self, Self::Columns | Self::Stages)
    }

    /// Whether the cards are the parts of a program, where an edge says that
    /// one uses another.
    #[must_use]
    pub const fn is_code(self) -> bool {
        matches!(self, Self::Modules | Self::Grid)
    }
}

/// A column of a flow's board or timeline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlowColumnState {
    /// Its heading, and the group or stage of the nodes in it.
    pub label: String,
    /// Theme role of the heading.
    pub style: FlowStyle,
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
    /// One plain line, square corners.
    Square,
    /// A folder: a tab with the card's label over a tinted body, no line
    /// around it.
    Folder,
    /// The folder that fills the view, with the other cards of its map in it.
    OpenFolder,
    /// A line across an open folder, over the cards that are under it.
    Heading,
}

/// A run of text with one style.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlowSpan {
    /// The text, on one line.
    pub text: String,
    /// Theme role of the text.
    pub style: FlowStyle,
    /// In a card's lines: it and what follows go to the right end.
    pub right: bool,
    /// In a card's lines: a bar before the text, in the line's free room.
    pub progress: Option<FlowProgress>,
}

/// How far something is, drawn as a bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FlowProgress {
    /// Steps done.
    pub done: u32,
    /// All steps.
    pub total: u32,
}

impl FlowProgress {
    /// How many of `cells` are filled. Work that has started shows, and only
    /// what is done is full.
    #[must_use]
    pub fn filled(self, cells: usize) -> usize {
        let wide = |n: u32| u128::from(n);
        if self.done == 0 || self.total == 0 {
            return 0;
        }
        if self.done >= self.total {
            return cells;
        }
        let part = wide(self.done) * cells as u128 / wide(self.total);
        let part = usize::try_from(part).unwrap_or(cells);
        part.max(1).min(cells.saturating_sub(1))
    }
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
    /// The map the card is on; `None` is the outer one.
    pub map: Option<String>,
    /// Where it is on that map. Without one it takes a free place.
    pub place: Option<FlowPlace>,
    /// The map it opens.
    pub opens: Option<String>,
    /// The stage of the timeline it is in.
    pub stage: Option<String>,
    /// The folder of the timeline it is in: the id of one of
    /// [`super::FlowSession::folders`].
    pub folder: Option<String>,
    /// The heading of an open folder it stands under: the id of a node.
    pub under: Option<String>,
    /// The nodes that have to end before this one starts.
    pub after: Vec<String>,
    /// Whether it waits for the user.
    pub waits: bool,
    /// What a wide box beside the card says, on a map whose middle it is.
    pub detail: Vec<FlowDetail>,
}

/// One text of the explanation beside a card.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlowDetail {
    /// A heading over the text. Empty goes on with the text before it.
    pub label: String,
    /// Theme role of the heading.
    pub style: FlowStyle,
    /// The text, which wraps.
    pub text: String,
}

/// A place on a map of cards, counted from the card in the middle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct FlowPlace {
    /// Columns to the right; negative to the left.
    pub column: i16,
    /// Rows down; negative up.
    pub row: i16,
}

fn validate_span(mut span: FlowSpan, field: &'static str) -> Result<FlowSpan, FlowError> {
    span.text = sanitize_checked_single(&span.text, field, MAX_SPAN_CHARS)?;
    Ok(span)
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

fn validate_detail(raw: Vec<FlowDetail>) -> Result<Vec<FlowDetail>, FlowError> {
    if raw.len() > MAX_DETAILS {
        return Err(FlowError::TooMuchText("card.detail"));
    }
    let checked = raw.into_iter().map(|detail| {
        Ok(FlowDetail {
            label: sanitize_checked_single(&detail.label, "card.detail", MAX_CARD_LABEL_CHARS)?,
            text: sanitize_checked_single(&detail.text, "card.detail", MAX_DETAIL_CHARS)?,
            style: detail.style,
        })
    });
    checked.collect()
}

pub(super) fn validate_card(raw: FlowCardState) -> Result<FlowCardState, FlowError> {
    if raw.lines.len() > MAX_CARD_LINES {
        return Err(FlowError::TooMuchText("card"));
    }
    let status = raw.status.map(|s| validate_span(s, "card.status"));
    let far = |n: i16| n.unsigned_abs() > MAX_PLACE.unsigned_abs();
    if raw.place.is_some_and(|p| far(p.column) || far(p.row)) {
        return Err(FlowError::PlaceTooFar);
    }
    if raw.after.len() > MAX_CARD_AFTER {
        return Err(FlowError::TooManyBefore);
    }
    let folder = raw.folder.as_deref().map(sanitize_single_line);
    let under = raw.under.as_deref().map(sanitize_single_line);
    let after = raw.after.iter().map(|id| sanitize_single_line(id));
    let after = after.collect();
    let name = |raw: Option<String>, field, max| {
        raw.map(|name| sanitize_checked_single(&name, field, max))
            .transpose()
            .map(|name| name.filter(|name| !name.is_empty()))
    };
    let lines = raw.lines.into_iter();
    Ok(FlowCardState {
        label: sanitize_checked_single(&raw.label, "card.label", MAX_CARD_LABEL_CHARS)?,
        status: status.transpose()?,
        lines: lines
            .map(|line| validate_line(line, "card.lines"))
            .collect::<Result<_, _>>()?,
        map: name(raw.map, "card.map", MAX_MAP_NAME_CHARS)?,
        opens: name(raw.opens, "card.opens", MAX_MAP_NAME_CHARS)?,
        stage: name(raw.stage, "card.stage", MAX_GROUP_CHARS)?,
        folder,
        under,
        after,
        detail: validate_detail(raw.detail)?,
        ..raw
    })
}
