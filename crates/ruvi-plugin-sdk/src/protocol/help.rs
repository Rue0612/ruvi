//! Ruvi's documentation (`help/topics`, `help/keys`, decision 0063).

use serde::{Deserialize, Serialize};

/// `help/topics` result: every page of `:help`, as this version of Ruvi has it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelpTopicsResult {
    /// The pages, in the order of `:help index`.
    pub topics: Vec<HelpTopic>,
}

/// One page of `:help`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelpTopic {
    /// What `:help <name>` opens.
    pub name: String,
    /// The page's title.
    pub title: String,
    /// Other names `:help` takes for it.
    pub aliases: Vec<String>,
    /// The page, in Markdown. It names the default keys.
    pub text: String,
}

/// `help/keys` result: what the keys do now, with the user's `[keymaps]`, and
/// the commands plugins added.
///
/// It never carries text the user wrote: not the description of a key, nor
/// what follows the name of a command bound to one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HelpKeysResult {
    /// The key `<leader>` stands for.
    pub leader: String,
    /// The key `<localleader>` stands for.
    pub local_leader: String,
    /// The keys in effect. Built-in Vim keys are only in the pages.
    pub keys: Vec<HelpKey>,
    /// Keys that no longer do what the pages say.
    pub off: Vec<HelpKey>,
    /// The commands plugins added.
    pub commands: Vec<HelpCommand>,
}

/// One key and what it does.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelpKey {
    /// Where it works, as in `[keymaps.<context>]`.
    pub context: String,
    /// The keys, such as `<Space>sf`.
    pub keys: String,
    /// What it does. In [`HelpKeysResult::off`], what it did; empty for a
    /// built-in Vim key.
    pub desc: String,
}

/// A command a plugin added.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelpCommand {
    /// Its name, without the colon.
    pub name: String,
    /// What it does.
    pub desc: String,
    /// The values its first argument takes, when known.
    pub args: Vec<super::CommandArg>,
}
