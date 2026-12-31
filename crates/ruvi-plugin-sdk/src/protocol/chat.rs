//! The harness chat (decision 0032): a plugin that opened a tab with
//! `chat: true` sends typed blocks of plain text, then only what changed.
//! Ruvi draws them in a view of its own, with the theme's colors.

use serde::{Deserialize, Serialize};

use super::editor::TabRef;
use super::flow::UiFlowOpenParams;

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
    /// A note the user should not miss, in the theme's warning color.
    Warning,
    /// An image: `text` is its absolute path. Ruvi draws a card with what
    /// the file is, and opens it in the user's viewer.
    Image,
    /// Work that goes on apart from the chat, on one line: `text` is its
    /// title, and `task` the rest.
    Task,
    /// Such work, drawn as a branch of the message above it.
    Subtask,
}

/// How work that goes on apart from the chat is going; Ruvi picks its mark
/// and colors from this.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatTaskState {
    /// It goes on.
    Working,
    /// It waits for the user.
    Waiting,
    /// It ended well.
    Done,
    /// It ended with an error.
    Failed,
    /// Somebody stopped it.
    Stopped,
}

/// What the line of a [`ChatBlockKind::Task`] or [`ChatBlockKind::Subtask`]
/// shows beside its title. Each text is one line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatTask {
    /// How it is going.
    pub state: ChatTaskState,
    /// Who does it, before the title.
    pub name: String,
    /// The state in words, at the end of the line.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// What opening the block does, such as `open the review`: a selected
    /// [`ChatBlockKind::Task`] shows it under the line, with the key.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub open: String,
}

/// What a [`ChatBlockKind::User`] message was about, in a line over its text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatSubject {
    /// What it is, in up to 12 characters, such as `GOAL`.
    pub label: String,
    /// Its name, one line of up to 256 characters.
    pub text: String,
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
    /// The line of a [`ChatBlockKind::Task`] or [`ChatBlockKind::Subtask`],
    /// which only they have.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<ChatTask>,
    /// What the message was about, only for a [`ChatBlockKind::User`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<ChatSubject>,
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
    /// The new line of a [`ChatBlockKind::Task`] or
    /// [`ChatBlockKind::Subtask`]. Without it the line stays as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<ChatTask>,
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

/// `chat/place` parameters: where a tab's chat is on the plugin's map. Ruvi
/// shows the way to it over the chat, with the key that goes to the map.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatPlaceParams {
    /// The tab whose chat it is.
    pub tab: TabRef,
    /// The steps to it, the outermost first. An empty list takes the line
    /// away.
    pub trail: Vec<String>,
    /// What the pending list calls the chat, in place of its title.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The map for the minimap over the chat, with the chat's node active.
    /// `None` shows none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map: Option<UiFlowOpenParams>,
}

/// `chat/map` parameters (Ruvi → plugin): the user wants to see the chat's
/// card on the map, or that of a task in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMapParams {
    /// The tab whose chat it is.
    pub tab: TabRef,
    /// The selected block, when it is the line of a task: the user wants to
    /// see that task's card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<u64>,
}
