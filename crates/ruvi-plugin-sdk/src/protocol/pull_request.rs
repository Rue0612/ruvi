//! The open pull requests of the project (`pull-request/*`, decision 0092).
//!
//! The plugin reads the list from GitHub and Ruvi draws it. Ruvi gets the code
//! of a pull request by itself: a plugin gets none of it.

use serde::{Deserialize, Serialize};

/// Most pull requests of one [`PullRequestListResult`] that Ruvi shows.
pub const MAX_LISTED_PULLS: usize = 100;

/// `pull-request/list` parameters (Ruvi → plugin).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestListParams {
    /// The project's repository on GitHub, as `owner/name`.
    pub repository: String,
}

/// `pull-request/list` result.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullRequestListResult {
    /// The open ones, the last changed first; at most [`MAX_LISTED_PULLS`].
    pub pulls: Vec<PullRequestInfo>,
    /// Whether they were read with the user's sign-in.
    #[serde(default)]
    pub signed_in: bool,
    /// Whether there are more than these.
    #[serde(default)]
    pub more: bool,
}

/// One pull request of a list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullRequestInfo {
    pub number: u32,
    pub title: String,
    /// What the author says about it, in Markdown.
    #[serde(default)]
    pub body: String,
    /// Whether `body` is only the start of it, so that all of them fit in one
    /// message.
    #[serde(default)]
    pub body_cut: bool,
    /// The login of who opened it.
    pub author: String,
    /// Whether the author is a program.
    #[serde(default)]
    pub bot: bool,
    /// The branch it goes into.
    pub base: String,
    /// Its newest commit.
    pub commit: String,
    #[serde(default)]
    pub draft: bool,
    /// When it last changed, in seconds since 1970 (UTC).
    #[serde(default)]
    pub updated_at: u64,
}
