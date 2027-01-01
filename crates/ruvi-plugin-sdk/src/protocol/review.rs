//! Code review proposal, focus and resolution types (`review/*`).

use serde::{Deserialize, Serialize};

use super::editor::{BufferRef, TextEdit};

/// Identifier of an open review session (`review/propose`, `review/focus`,
/// `review/resolved`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ReviewId(pub u64);

/// How a review diff is displayed. Both layouts share one frontend-agnostic
/// review state so plugins or users can switch layouts without remounting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewLayout {
    /// Side-by-side old/new diff panes.
    #[default]
    SideBySide,
    /// Unified inline diff view.
    Inline,
}

/// One of the two texts of a reviewed file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewSide {
    /// The proposed text.
    #[default]
    New,
    /// The text before the change.
    Old,
}

/// Proposed edits for one file or open buffer inside `review/propose`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewFileChange {
    /// Target file path (relative to project root or absolute).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Target open buffer id (alternative to `path`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buffer: Option<BufferRef>,
    /// Optional expected buffer version; mismatches fail with `STALE_VERSION`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u64>,
    /// Non-overlapping replacements against the base text.
    #[serde(default)]
    pub edits: Vec<TextEdit>,
    /// Deletes the file at `path`; `edits` is empty and `buffer` absent then.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub delete: bool,
    /// What `edits` or `delete` start from, instead of the user's file. Only
    /// with `path`, in a review that continues a pull request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<ReviewBase>,
}

/// The text a file starts from in a review that continues a pull request: what
/// `review/resolved` said was accepted before.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewBase {
    /// Absent when there is no file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// What a review says of the pull request it can become.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewPullRequestPlan {
    /// Whether the user may send it as one (`true` by default). When not, the
    /// accepted code goes to their files.
    #[serde(default = "offered")]
    pub offer: bool,
    /// Its title; without one, the review's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Its description, in parts with an empty line between them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub body: Vec<ReviewBodyPart>,
    /// The earlier pull request that gets this review too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continues: Option<ReviewContinues>,
    /// Asks the user, once, whether to send all of it now, before they read
    /// it. Only for a plugin that `direct_pull_requests` names, and never when
    /// a file of it can run on its own: then they read it as always. An update
    /// of the changes without this takes it back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub direct: bool,
}

const fn offered() -> bool {
    true
}

impl Default for ReviewPullRequestPlan {
    fn default() -> Self {
        Self {
            offer: offered(),
            title: None,
            body: Vec::new(),
            continues: None,
            direct: false,
        }
    }
}

/// One part of a pull request's description.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewBodyPart {
    /// Markdown.
    pub text: String,
    /// The code it is about. The part is left out when none of it was
    /// accepted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<ReviewBodyTarget>,
}

/// Code of a review that a part of the description is about, as in a flow
/// node of kind `review`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewBodyTarget {
    /// File path in the review.
    pub file: String,
    /// First line (0-based); without one, the whole file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    /// Last line (0-based, inclusive); without one, `line`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_line: Option<usize>,
    /// The text the lines are of.
    #[serde(default)]
    pub side: ReviewSide,
}

/// The pull request of an earlier review, as `review/resolved` named it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewContinues {
    pub branch: String,
    pub commit: String,
    /// Without the one Ruvi gave, it refuses.
    pub ticket: String,
}

/// Most characters of [`ReviewProposeParams::list`].
pub const MAX_LIST_NAME: usize = 24;

/// `review/propose` parameters (Plugin → Ruvi).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewProposeParams {
    /// Short title shown on the review tab.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Optional summary of the proposed change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Initial diff layout (`side_by_side` by default).
    #[serde(default)]
    pub layout: ReviewLayout,
    /// Set when the changes are a list of texts to keep or leave out, such as
    /// notes, and not code: what one text is called, in the singular and at
    /// most [`MAX_LIST_NAME`] characters. The lines a file has already are
    /// the headings, and the text added under each is one item. It shows as
    /// plain text, without a diff, and leaving one out asks for no reason.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list: Option<String>,
    /// Per-file edit proposals (at least one).
    pub changes: Vec<ReviewFileChange>,
    /// The pull request the review can become.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_request: Option<ReviewPullRequestPlan>,
}

/// `review/propose` result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewProposeResult {
    /// Identifier of the new review session.
    pub review: ReviewId,
}

/// `review/update` parameters (Plugin → Ruvi): the edits of an open review
/// against the user's files as they are now. The review keeps the user's edits
/// of the proposal, and their answer to each change that still does the same.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewUpdateParams {
    /// Review to update.
    pub review: ReviewId,
    /// New summary of the proposed change; without one the old one stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Per-file edit proposals. A file of the review that is left out stays in
    /// it, with nothing proposed. With `pull_request` it may be empty, and then
    /// every file stays as it is.
    #[serde(default)]
    pub changes: Vec<ReviewFileChange>,
    /// Replaces what the review said of its pull request; without it that
    /// stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_request: Option<ReviewPullRequestPlan>,
}

/// `review/focus` parameters (Plugin → Ruvi): move the active review view to a
/// specific file, hunk, layout, or note.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewFocusParams {
    /// Review to focus.
    pub review: ReviewId,
    /// File path to select inside the review.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// 0-based hunk index inside the selected file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hunk: Option<usize>,
    /// Optional layout switch (`side_by_side` or `inline`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<ReviewLayout>,
    /// Optional short note displayed alongside the focused hunk.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Final outcome of a review session (`review/resolved`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReviewDecision {
    /// Every hunk in every file was accepted.
    Accepted,
    /// Some hunks were accepted and some were rejected.
    Partial,
    /// Every hunk was rejected (or the review was cancelled).
    Rejected,
}

/// Per-file outcome reported in `review/resolved`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewAppliedFile {
    /// File path, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Buffer id, if open/applied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buffer: Option<BufferRef>,
    /// Buffer version after applying accepted hunks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u64>,
    /// What the review accepted, whole and with `\n` line ends, when it went to
    /// a pull request and not to the user's file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Whether the user accepted the file's deletion: it went to the trash, or
    /// is deleted in the pull request.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
    /// Number of hunks accepted in this file.
    pub accepted_hunks: usize,
    /// Number of hunks rejected in this file.
    pub rejected_hunks: usize,
    /// Why the user rejected hunks of this file, one entry per rejected
    /// hunk that has a reason (decision 0031). Empty when the review was
    /// cancelled.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rejection_reasons: Vec<RejectionReason>,
}

/// Why the user rejected one hunk, as reported in `review/resolved`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RejectionReason {
    /// First line (1-based) of the hunk in the file before the change; for
    /// a hunk that only adds lines, the line they would come before.
    pub base_line: usize,
    /// Lines of the file before the change that the hunk replaces (`0`
    /// when it only adds lines).
    pub base_lines: usize,
    /// The user's words, with control characters dropped, at most 1000
    /// characters.
    pub reason: String,
}

/// `review/resolved` notification (Ruvi → Plugin): sent once the user finishes
/// or cancels a review session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewResolvedParams {
    /// Review that finished.
    pub review: ReviewId,
    /// Overall decision.
    pub decision: ReviewDecision,
    /// Per-file breakdown of accepted and rejected hunks.
    #[serde(default)]
    pub applied: Vec<ReviewAppliedFile>,
    /// Where the accepted code went, when it didn't go to the user's files:
    /// those are as they were.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_request: Option<ReviewPullRequest>,
}

/// The branch on GitHub that holds a review's accepted code, for a pull
/// request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewPullRequest {
    /// `owner/name` on GitHub.
    pub repository: String,
    /// The branch the pull request is for.
    pub base: String,
    /// The new branch.
    pub branch: String,
    /// Its commit.
    pub commit: String,
    /// Shows Ruvi later that it made this branch for this plugin. Its text
    /// means nothing else.
    pub ticket: String,
    /// Whether the user sent it without reading it in Ruvi.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unread: bool,
}

/// `review/pull-request` notification (Ruvi → Plugin): the pull request of a
/// finished review is open. It comes after `review/resolved`, or never: the
/// user may open it on GitHub's page instead.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewPullRequestParams {
    /// The finished review.
    pub review: ReviewId,
    /// `owner/name` on GitHub.
    pub repository: String,
    pub branch: String,
    pub number: u32,
    /// Its page, which Ruvi made from the repository and the number.
    pub url: String,
}

/// `review/undone` notification (Ruvi → Plugin): the user undid code they
/// accepted in a finished review, redid it, or closed its file unsaved.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewUndoneParams {
    /// The finished review.
    pub review: ReviewId,
    /// The files where that changed.
    pub files: Vec<ReviewUndoneFile>,
}

/// One file of [`ReviewUndoneParams`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewUndoneFile {
    /// Path of the file.
    pub path: String,
    /// Its buffer, unless it closed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buffer: Option<BufferRef>,
    /// Whether the accepted code is gone (`true`) or back (`false`).
    pub undone: bool,
}
