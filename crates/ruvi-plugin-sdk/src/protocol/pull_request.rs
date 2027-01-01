//! The pull requests of the project (`pull-request/*`).
//!
//! The plugin reads the list from GitHub and Ruvi draws it (decision 0092). It
//! also opens the one of a branch that Ruvi pushed (decision 0161), and sends the
//! user's notes on one as a comment (decision 0162). Ruvi gets and sends the
//! code by itself: a plugin gets none of it.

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

/// `pull-request/open` parameters (Ruvi → plugin), after the user's yes. It can
/// come again for the same branch, whose pull request may be open already.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestOpenParams {
    /// The repository on GitHub, as `owner/name`.
    pub repository: String,
    /// The branch it goes into.
    pub base: String,
    /// The branch that Ruvi pushed.
    pub branch: String,
    /// Its newest commit.
    pub commit: String,
    pub title: String,
    /// Its description, in Markdown.
    #[serde(default)]
    pub body: String,
}

/// `pull-request/open` result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestOpenResult {
    /// The number of the one that is open now.
    pub number: u32,
}

/// `pull-request/comment` parameters (Ruvi → plugin), after the user's yes to
/// this text. Each one is a comment of its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestCommentParams {
    /// The repository on GitHub, as `owner/name`.
    pub repository: String,
    /// The pull request that the user read.
    pub number: u32,
    /// What the user says about it, in Markdown.
    pub body: String,
}

/// `pull-request/comment` result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestCommentResult {
    /// GitHub's id of the comment.
    pub comment: u64,
}

/// `pull-request/state` parameters (Ruvi → plugin).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestStateParams {
    /// The repository on GitHub, as `owner/name`.
    pub repository: String,
    /// The branch that Ruvi pushed.
    pub branch: String,
}

/// How a pull request stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PullRequestState {
    Open,
    /// Closed without a merge.
    Closed,
    Merged,
    /// The branch never had one.
    None,
}

/// `pull-request/state` result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestStateResult {
    pub state: PullRequestState,
    /// Absent when there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<u32>,
}
