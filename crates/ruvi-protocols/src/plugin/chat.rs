//! The harness chat (decision 0032): a plugin that opened a tab with
//! `chat: true` sends typed blocks of plain text, then only what changed.
//! Ruvi draws them in a view of its own, with the theme's colors.

use serde::{Deserialize, Serialize};

use super::editor::TabRef;

/// What a block is; ruvi picks its look from this.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatBlockKind {
    /// What the user wrote.
    User,
    /// What the agent wrote.
    Agent,
    /// A tool the agent ran.
    Tool,
    /// The end of a turn.
    TurnMeta,
    /// A review the agent proposed.
    Review,
    /// How a review ended.
    ReviewEnded,
    /// A question for the user.
    Question,
    /// A permission the agent asks for.
    Permission,
    /// A note from the plugin.
    Notice,
}

/// One block a plugin adds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatBlock {
    /// The plugin's id for the block, unique in its chat.
    pub id: u64,
    /// What the block is.
    pub kind: ChatBlockKind,
    /// Plain text; control characters but newlines are dropped.
    #[serde(default)]
    pub text: String,
}

/// `chat/append` parameters: blocks added at the end of a tab's chat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatAppendParams {
    /// The tab whose chat it is (opened by this plugin with `chat: true`).
    pub tab: TabRef,
    /// The new blocks, oldest first.
    pub blocks: Vec<ChatBlock>,
}

/// `chat/write` parameters: text added at the end of one block, as an
/// agent's answer streams in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatWriteParams {
    /// The tab whose chat it is.
    pub tab: TabRef,
    /// The block's id.
    pub block: u64,
    /// The text to add.
    pub text: String,
}

/// One block of a chat, for a question the chat itself shows
/// (`ui/confirm` with `chat`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatBlockRef {
    /// The tab whose chat it is.
    pub tab: TabRef,
    /// The block's id.
    pub block: u64,
}

/// `chat/open` parameters (Ruvi → plugin): the user opened a block, with
/// `<CR>` or a click on a review. The plugin decides what to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatOpenParams {
    /// The tab whose chat it is.
    pub tab: TabRef,
    /// The block's id.
    pub block: u64,
}

/// `chat/update` parameters: a block's text replaced, as when a review ends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatUpdateParams {
    /// The tab whose chat it is.
    pub tab: TabRef,
    /// The block's id.
    pub block: u64,
    /// The block's new text.
    pub text: String,
}

/// `chat/pending` parameters: the blocks of a tab's chat that wait for the
/// user. Replaces the whole set; an empty list clears it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatPendingParams {
    /// The tab whose chat it is.
    pub tab: TabRef,
    /// Ids of the blocks that wait for the user.
    pub blocks: Vec<u64>,
}
