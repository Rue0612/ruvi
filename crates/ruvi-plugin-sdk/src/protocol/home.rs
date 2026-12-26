//! The home tab (decision 0041): a start screen Ruvi draws in a tab the
//! plugin opened with `home: true`, around the tab's text box. The plugin
//! sends what it shows and hears which menu line the user chose.

use serde::{Deserialize, Serialize};

use super::editor::TabRef;
use super::ui::{Span, Style};

/// What a line of the home's menu does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HomeItemKind {
    /// Sends `home/action` with the line's `action`.
    #[default]
    Action,
    /// Goes to the text box.
    Write,
    /// Opens Ruvi's list of what waits for the user, which also counts it.
    Pending,
}

/// One line of the home's menu.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeItem {
    /// Key in Vim notation (`m`), one key.
    pub key: String,
    /// What the line opens.
    pub desc: String,
    /// What choosing it does.
    #[serde(default)]
    pub kind: HomeItemKind,
    /// Plugin-chosen name sent back in `home/action`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub action: String,
    /// Shown at the right end, such as a count.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// Style of the note.
    #[serde(default)]
    pub note_style: Style,
}

/// `home/update` parameters (plugin → Ruvi): all the home shows. Replaces
/// what it showed before.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeContent {
    /// The logo, one entry per line, centered by its widest line.
    #[serde(default)]
    pub logo: Vec<Vec<Span>>,
    /// The line under the text, inside the box (`Build · claude`).
    #[serde(default)]
    pub status: Vec<Span>,
    /// Style of the bar on the left of the box.
    #[serde(default)]
    pub accent: Style,
    /// A message under the box, such as why an agent did not start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<Span>,
    /// The menu that takes the box's place in Normal mode.
    #[serde(default)]
    pub menu: Vec<HomeItem>,
}

/// `home/update` parameters (plugin → Ruvi).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HomeUpdateParams {
    /// The tab, opened by this plugin with `home: true`.
    pub tab: TabRef,
    /// What it shows now.
    #[serde(flatten)]
    pub content: HomeContent,
}

/// `home/close` parameters (plugin → Ruvi).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HomeCloseParams {
    /// The tab, opened by this plugin with `home: true`.
    pub tab: TabRef,
}

/// `home/action` notification (Ruvi → plugin): the user chose a menu line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HomeActionParams {
    /// The home's tab.
    pub tab: TabRef,
    /// The line's `action`.
    pub action: String,
}
