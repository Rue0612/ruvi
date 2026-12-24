//! Docked tab inputs (`ui/input/*`, decision 0022): a text box at the bottom
//! of a tab the plugin opened, for chat-style plugins.

use serde::{Deserialize, Serialize};

use super::TabRef;

/// A docked input, as plugins see it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct InputRef(pub u64);

/// `ui/input/open` parameters (plugin → Ruvi).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiInputOpenParams {
    /// A tab the plugin opened with `tab/open`. One input per tab.
    pub tab: TabRef,
    /// Shown before the text (`> `).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    /// Shown, dimmed, while the box is empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
}

/// `ui/input/open` result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiInputOpenResult {
    /// The new input.
    pub input: InputRef,
}

/// `ui/input/close` parameters (plugin → Ruvi) and `ui/input/closed`
/// notification (Ruvi → plugin).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiInputRefParams {
    /// The input.
    pub input: InputRef,
}

/// `ui/input/submit` notification (Ruvi → plugin): the user pressed `<CR>`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiInputSubmitParams {
    /// The input.
    pub input: InputRef,
    /// What the user typed; lines are separated by `\n`.
    pub text: String,
    /// Ids of the chat blocks the user marked to reply to, in chat order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub marked: Vec<u64>,
}
