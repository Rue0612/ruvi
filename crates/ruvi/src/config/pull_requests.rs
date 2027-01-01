//! Options of `config.toml` about the pull requests that a review opens.

use serde::{Deserialize, Serialize};

/// `review_pull_request` and `direct_pull_requests`, which are no table in the
/// file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PullRequestsConfig {
    /// Offer a pull request on GitHub at the end of a review (`true`).
    pub review_pull_request: bool,
    /// Plugins that may ask to open one before you read its code (none).
    pub direct_pull_requests: Vec<String>,
}

impl Default for PullRequestsConfig {
    fn default() -> Self {
        Self {
            review_pull_request: true,
            direct_pull_requests: Vec::new(),
        }
    }
}
