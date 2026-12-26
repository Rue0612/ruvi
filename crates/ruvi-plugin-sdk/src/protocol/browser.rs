//! The user's web browser (`browser/open`, decision 0056).

use serde::{Deserialize, Serialize};

/// `browser/open` parameters (Plugin → Ruvi).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserOpenParams {
    /// The whole address, which starts with `https://`. Ruvi shows it to the
    /// user, who decides.
    pub url: String,
}

/// `browser/open` result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserOpenResult {
    /// Whether the user said yes and the browser's command started.
    pub opened: bool,
}
