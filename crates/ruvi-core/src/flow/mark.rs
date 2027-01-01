//! What Ruvi itself writes on the nodes of a flow: how the user answered a
//! change of a review, and which changes can run (decision 0130). A plugin
//! has no way to set one.

use std::collections::BTreeMap;

use unicode_width::UnicodeWidthStr;

use super::session::FlowSession;

/// Between the line of a card and a mark that goes on with it.
const GOES_ON: &str = " · ";

/// A mark of Ruvi's own on a node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlowMark {
    /// It waits for an answer, and its file can run once it is accepted.
    CanRun,
    /// The user accepted all of it.
    Accepted,
    /// The user rejected some of it.
    Rejected,
    /// The user read all of it and finds it good, which accepts nothing
    /// (decision 0090).
    LooksGood,
    /// The user read it and wants a change.
    NeedsChange,
}

impl FlowMark {
    /// Its sign, for where the words don't fit.
    #[must_use]
    pub const fn sign(self) -> &'static str {
        match self {
            Self::CanRun => "▲",
            Self::Accepted | Self::LooksGood => "✓",
            Self::Rejected | Self::NeedsChange => "✗",
        }
    }

    const fn words(self) -> &'static str {
        match self {
            Self::CanRun => "can run",
            Self::Accepted => "accepted",
            Self::Rejected => "rejected",
            Self::LooksGood => "looks good",
            Self::NeedsChange => "needs a change",
        }
    }

    /// The same answer about code that is only read.
    #[must_use]
    pub const fn as_read(self) -> Self {
        match self {
            Self::Accepted => Self::LooksGood,
            Self::Rejected => Self::NeedsChange,
            other => other,
        }
    }

    /// Whether it says that the user is done with the node.
    #[must_use]
    pub const fn is_answer(self) -> bool {
        !matches!(self, Self::CanRun)
    }
}

/// A mark as a box of the map shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoxMark {
    /// Which one.
    pub mark: FlowMark,
    /// What parts it from the text before it.
    pub lead: &'static str,
    /// Its text. An answer has a cell of its own color at each end.
    pub text: String,
    pub place: MarkPlace,
}

/// Where a box has its mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkPlace {
    /// After the title.
    Title,
    /// It goes on with the second line.
    Note,
    /// At the right end of the title's line, on a row of a list.
    End,
}

impl BoxMark {
    /// The mark after a title: its sign.
    pub(super) fn after_title(mark: FlowMark) -> Self {
        Self {
            mark,
            lead: " ",
            text: mark.sign().to_owned(),
            place: MarkPlace::Title,
        }
    }

    /// The mark on the second line, after its text unless it `is_alone`.
    pub(super) fn on_note(mark: FlowMark, is_alone: bool) -> Self {
        let (lead, pad) = match mark {
            FlowMark::CanRun => (GOES_ON, ""),
            _ => (" ", " "),
        };
        Self {
            mark,
            lead: if is_alone { "" } else { lead },
            text: format!("{pad}{} {}{pad}", mark.sign(), mark.words()),
            place: MarkPlace::Note,
        }
    }

    /// The mark at the end of a row, as a block of its own.
    pub(super) fn at_end(mark: FlowMark) -> Self {
        Self {
            mark,
            lead: " ",
            text: format!(" {} {} ", mark.sign(), mark.words()),
            place: MarkPlace::End,
        }
    }

    /// The mark at the end of a row with no room for its words: its sign.
    pub(super) fn sign_at_end(mark: FlowMark) -> Self {
        Self {
            text: format!(" {} ", mark.sign()),
            ..Self::at_end(mark)
        }
    }

    /// The cells it takes.
    pub(super) fn cells(&self) -> usize {
        self.lead.width() + self.text.width()
    }
}

impl FlowSession {
    /// Replaces Ruvi's marks, by node id. Returns whether they changed.
    pub fn set_marks(&mut self, marks: BTreeMap<String, FlowMark>) -> bool {
        if self.marks == marks {
            return false;
        }
        self.marks = marks;
        self.bump_revision();
        true
    }
}

#[cfg(test)]
#[path = "mark_tests.rs"]
mod tests;
