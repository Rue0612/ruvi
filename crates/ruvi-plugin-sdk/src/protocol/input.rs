//! Docked tab inputs (`ui/input/*`, decision 0022): a text box at the bottom
//! of a tab the plugin opened, for chat-style plugins.

use serde::{Deserialize, Serialize};

use super::ui::Span;
use super::{TabRef, ViewKey};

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
    /// Keys the box sends as `ui/input/key` while the user writes, such as
    /// `<Tab>`. Not the keys that edit, send or leave.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<ViewKey>,
    /// The plugin takes images: the user can paste them or name their files,
    /// and `ui/input/submit` lists them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub images: bool,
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
    /// The `id` of the [`InputSubject`] that was over the box.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    /// Ids of the chat blocks the user marked to reply to, in chat order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub marked: Vec<u64>,
    /// Paths of the images that go with the text, only for a box opened with
    /// `images`. A pasted one is named `[image N]` in the text.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
}

/// `ui/input/key` notification (Ruvi → plugin): one of the box's `keys`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiInputKeyParams {
    /// The input.
    pub input: InputRef,
    /// The `action` of the [`ViewKey`].
    pub action: String,
}

/// `ui/input/restore` parameters (plugin → Ruvi): gives back a text that
/// could not be used. Text the user wrote since then stays instead.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiInputRestoreParams {
    /// The input.
    pub input: InputRef,
    /// The text to put back.
    pub text: String,
}

/// `ui/input/status` parameters (plugin → Ruvi): what the statusline shows
/// after the tab's name, such as the mode the next message is sent in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiInputStatusParams {
    /// The input.
    pub input: InputRef,
    /// One line of styled text, replacing the last one. Empty shows nothing.
    #[serde(default)]
    pub status: Vec<Span>,
}

/// What the next messages of a box are about, in a line over it, until the
/// user drops it with `<BS>` in the empty box.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputSubject {
    /// The plugin's name for it, which each message sent brings back: 1 to
    /// 128 characters.
    pub id: String,
    /// What it is, in up to 12 characters, such as `GOAL`.
    pub label: String,
    /// Its name, one line of up to 256 characters.
    pub text: String,
    /// What dropping it does, in up to 60 characters, such as `talk about the
    /// whole project`. The line shows it with the key.
    pub without: String,
}

/// `ui/input/subject` parameters (plugin → Ruvi): puts a line over the box,
/// or replaces it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiInputSubjectParams {
    /// The input.
    pub input: InputRef,
    /// `None` takes the line away.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<InputSubject>,
}
