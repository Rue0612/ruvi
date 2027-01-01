//! The filters over the list of pull requests (decision 0092).

use ruvi_protocols::plugin::PullRequestInfo;

/// Which pull requests show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Filter {
    #[default]
    Ready,
    Drafts,
    Bots,
    All,
}

impl Filter {
    pub(super) const ORDER: [Self; 4] = [Self::Ready, Self::Drafts, Self::Bots, Self::All];

    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::Ready => "Ready",
            Self::Drafts => "Drafts",
            Self::Bots => "Bots",
            Self::All => "All",
        }
    }

    /// Said when it shows none.
    pub(super) const fn none(self) -> &'static str {
        match self {
            Self::Ready => "No pull request is ready to read",
            Self::Drafts => "No drafts",
            Self::Bots => "None from a bot",
            Self::All => "No open pull requests",
        }
    }

    pub(super) const fn has(self, pull: &PullRequestInfo) -> bool {
        match self {
            Self::Ready => !pull.bot && !pull.draft,
            Self::Drafts => !pull.bot && pull.draft,
            Self::Bots => pull.bot,
            Self::All => true,
        }
    }

    /// The filter `steps` after this one, around the end.
    pub(super) fn after(self, steps: usize) -> Self {
        let at = Self::ORDER.iter().position(|f| *f == self);
        Self::ORDER[(at.unwrap_or(0) + steps) % Self::ORDER.len()]
    }
}
