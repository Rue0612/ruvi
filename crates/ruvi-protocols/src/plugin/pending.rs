//! What waits for the user outside the plugin's open chats (decision 0052).

use serde::{Deserialize, Serialize};

/// `ui/pending` parameters (Plugin → Ruvi): what waits for the user with no
/// block in an open chat. Replaces the plugin's whole set; an empty list
/// clears it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiPendingParams {
    /// In the order the list shows them.
    pub items: Vec<UiPendingItem>,
}

/// One line of the pending list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiPendingItem {
    /// The plugin's own id, unique among its items.
    pub id: String,
    /// What it is, in one word.
    pub kind: String,
    /// What the user is asked.
    pub text: String,
    /// Where it is, at the right end of the line.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub place: String,
}

/// `ui/pending/open` parameters (Ruvi → plugin): the user chose an item.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiPendingOpenParams {
    /// The item's id.
    pub id: String,
    /// Show its card on the map instead of opening it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub map: bool,
}
