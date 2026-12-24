//! The harness chat (decision 0032): typed blocks of plain text that a
//! plugin sends and ruvi draws in a view of its own, with its own moving.
//! Frontend-agnostic: the layout counts rows and cells, a frontend draws
//! them (AGENTS.md rule 10).

mod layout;
mod view;

/// Cells before a block's text, for frontends that draw the chat.
pub mod layout_cols {
    pub use super::layout::{GAP_ROWS, LEAD_COLS, MARK_COLS, text_col};
}

pub use self::layout::{ChatLayout, ChatRow, ChatRowKind};
pub use self::view::{ChatMove, ChatView};

/// Most blocks a chat keeps; the oldest go first past it.
pub const MAX_CHAT_BLOCKS: usize = 2_000;
/// Most characters of one block's text.
pub const MAX_BLOCK_CHARS: usize = 64 * 1024;

/// What a block is; ruvi picks its look from this, never from the plugin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChatBlockKind {
    /// What the user wrote.
    User,
    /// What the agent wrote.
    Agent,
    /// A tool the agent ran.
    Tool,
    /// The end of a turn: agent, tokens, cost, time.
    TurnMeta,
    /// A review the agent proposed.
    Review,
    /// How a review ended.
    ReviewEnded,
    /// A question the agent asks the user.
    Question,
    /// A permission the agent asks for.
    Permission,
    /// A note from the plugin.
    Notice,
}

impl ChatBlockKind {
    /// Whether the block is drawn as a panel with a bar on its left.
    #[must_use]
    pub const fn is_panel(self) -> bool {
        matches!(
            self,
            Self::User | Self::Review | Self::ReviewEnded | Self::Question | Self::Permission
        )
    }
}

/// A search match in a chat: a byte range of one block's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChatMatch {
    /// The block's index in the log.
    pub block: usize,
    /// Start byte in the block's text.
    pub start: usize,
    /// End byte in the block's text.
    pub end: usize,
    /// Whether it is the match the search is on (`CurSearch`).
    pub current: bool,
}

/// One block of a chat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatBlock {
    /// The plugin's id for the block, unique in its chat.
    pub id: u64,
    /// What the block is.
    pub kind: ChatBlockKind,
    /// Plain text, control characters removed.
    pub text: String,
}

/// Why a chat change was refused.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ChatError {
    /// A block with this id is already in the chat.
    #[error("block {0} already exists")]
    DuplicateBlock(u64),
    /// No block has this id.
    #[error("no block {0}")]
    UnknownBlock(u64),
    /// The text would pass [`MAX_BLOCK_CHARS`].
    #[error("block text is longer than {MAX_BLOCK_CHARS} characters")]
    TextTooLong,
}

/// Removes control characters but newlines; a tab becomes a space and
/// `\r\n` a newline, so plugin text can't move the cursor or set colors.
#[must_use]
pub fn sanitize_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push('\n');
            }
            '\t' => out.push(' '),
            '\n' => out.push('\n'),
            other if other.is_control() => {}
            other => out.push(other),
        }
    }
    out
}

/// The blocks of one chat, oldest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChatLog {
    blocks: Vec<ChatBlock>,
    /// Bumped on every change, so a view knows when to lay out again.
    version: u64,
}

impl ChatLog {
    /// The blocks, oldest first.
    #[must_use]
    pub fn blocks(&self) -> &[ChatBlock] {
        &self.blocks
    }

    /// Bumped on every change.
    #[must_use]
    pub const fn version(&self) -> u64 {
        self.version
    }

    /// Whether a block has this id.
    #[must_use]
    pub fn has(&self, id: u64) -> bool {
        self.blocks.iter().any(|b| b.id == id)
    }

    /// Adds a block at the end; the oldest goes past [`MAX_CHAT_BLOCKS`].
    pub fn append(&mut self, id: u64, kind: ChatBlockKind, text: &str) -> Result<(), ChatError> {
        if self.blocks.iter().any(|b| b.id == id) {
            return Err(ChatError::DuplicateBlock(id));
        }
        let text = sanitize_text(text);
        if text.chars().count() > MAX_BLOCK_CHARS {
            return Err(ChatError::TextTooLong);
        }
        if self.blocks.len() == MAX_CHAT_BLOCKS {
            self.blocks.remove(0);
        }
        self.blocks.push(ChatBlock { id, kind, text });
        self.version += 1;
        Ok(())
    }

    /// Writes `text` at the end of block `id`, as an agent's answer streams in.
    pub fn write(&mut self, id: u64, text: &str) -> Result<(), ChatError> {
        let block = self.block_mut(id)?;
        let more = sanitize_text(text);
        if block.text.chars().count() + more.chars().count() > MAX_BLOCK_CHARS {
            return Err(ChatError::TextTooLong);
        }
        block.text.push_str(&more);
        self.version += 1;
        Ok(())
    }

    /// Replaces the text of block `id`.
    pub fn update(&mut self, id: u64, text: &str) -> Result<(), ChatError> {
        let text = sanitize_text(text);
        if text.chars().count() > MAX_BLOCK_CHARS {
            return Err(ChatError::TextTooLong);
        }
        self.block_mut(id)?.text = text;
        self.version += 1;
        Ok(())
    }

    fn block_mut(&mut self, id: u64) -> Result<&mut ChatBlock, ChatError> {
        self.blocks
            .iter_mut()
            .find(|b| b.id == id)
            .ok_or(ChatError::UnknownBlock(id))
    }
}

#[cfg(test)]
mod tests;
