//! The harness chat (decision 0032): typed blocks of plain text that a
//! plugin sends and ruvi draws in a view of its own, with its own moving.
//! Frontend-agnostic: the layout counts rows and cells, a frontend draws
//! them (AGENTS.md rule 10).

mod layout;
mod view;

use crate::overlays::DialogChoice;

/// Cells before a block's text, for frontends that draw the chat.
pub mod layout_cols {
    pub use super::layout::{
        BRANCH_COLS, CARE_COLS, GAP_ROWS, LEAD_COLS, MARK_COLS, answer_key_gap, text_col, title_end,
    };
}

pub use self::layout::{ChatLayout, ChatRow, ChatRowKind};
pub use self::view::{ChatMove, ChatView};

/// What a [`ChatLog`] mutation changed, so layouts and mirrors can update
/// incrementally instead of rebuilding from scratch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatDelta {
    /// No blocks changed (for example, an empty batch append).
    None,
    /// `evicted` oldest blocks were dropped from the front and `added` new
    /// blocks were pushed at the end.
    Appended {
        /// Number of oldest blocks evicted from the front.
        evicted: usize,
        /// Number of new blocks now at the end of the log.
        added: usize,
    },
    /// Text was appended to block `index` starting at byte `old_len`.
    Written {
        /// Index of the updated block in the log.
        index: usize,
        /// Byte length of the block's text before this write.
        old_len: usize,
    },
    /// Text of block `index` was replaced (previous byte length `old_len`).
    Updated {
        /// Index of the updated block in the log.
        index: usize,
        /// Byte length of the block's text before this update.
        old_len: usize,
    },
}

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
    /// A note the user should not miss, drawn as a warning panel with a `!` mark.
    Warning,
    /// A card of an image file.
    Image,
    /// Work that goes on apart from the chat, on one line.
    Task,
    /// Such work, drawn as a branch of the message above it.
    Subtask,
}

impl ChatBlockKind {
    /// Whether the block is drawn as a panel with a bar on its left.
    #[must_use]
    pub const fn is_panel(self) -> bool {
        matches!(
            self,
            Self::User
                | Self::Review
                | Self::ReviewEnded
                | Self::Question
                | Self::Permission
                | Self::Warning
                | Self::Image
        )
    }

    /// Whether the block is the line of a [`ChatTask`].
    #[must_use]
    pub const fn is_task(self) -> bool {
        matches!(self, Self::Task | Self::Subtask)
    }
}

/// How work that goes on apart from the chat is going.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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

/// What the line of a task shows beside its title, the block's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatTask {
    /// How it is going.
    pub state: ChatTaskState,
    /// Who does it.
    pub name: String,
    /// The state in words.
    pub note: String,
    /// What opening the block does.
    pub open: String,
}

/// What a message of the user was about (decision 0141).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatSubject {
    /// What it is, in a word.
    pub label: String,
    /// Its name.
    pub text: String,
}

/// A block to add to a chat.
#[derive(Clone, Debug)]
pub struct NewChatBlock {
    /// The plugin's id for the block.
    pub id: u64,
    /// What the block is.
    pub kind: ChatBlockKind,
    /// Its text, as the plugin sent it.
    pub text: String,
    /// What the message was about.
    pub subject: Option<ChatSubject>,
}

impl<S: AsRef<str>> From<(u64, ChatBlockKind, S)> for NewChatBlock {
    fn from((id, kind, text): (u64, ChatBlockKind, S)) -> Self {
        Self {
            id,
            kind,
            text: text.as_ref().to_owned(),
            subject: None,
        }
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
    /// Answers a question in the chat offers, wrapped under the text
    /// (decision 0045); empty when it waits for none.
    pub answers: Vec<DialogChoice>,
    /// What the message was about, in a row of its own over the text.
    pub subject: Option<ChatSubject>,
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
    pub fn append(
        &mut self,
        id: u64,
        kind: ChatBlockKind,
        text: &str,
    ) -> Result<ChatDelta, ChatError> {
        if self.blocks.iter().any(|b| b.id == id) {
            return Err(ChatError::DuplicateBlock(id));
        }
        let text = sanitize_text(text);
        if text.chars().count() > MAX_BLOCK_CHARS {
            return Err(ChatError::TextTooLong);
        }
        let evicted = usize::from(self.blocks.len() == MAX_CHAT_BLOCKS);
        if evicted > 0 {
            self.blocks.remove(0);
        }
        self.blocks.push(ChatBlock {
            id,
            kind,
            text,
            answers: Vec::new(),
            subject: None,
        });
        self.version += 1;
        Ok(ChatDelta::Appended { evicted, added: 1 })
    }

    /// Adds a batch of blocks atomically without cloning the existing log.
    /// Rejects the entire batch if any block has a duplicate id or exceeds
    /// [`MAX_BLOCK_CHARS`].
    pub fn append_batch<B: Into<NewChatBlock>>(
        &mut self,
        blocks: impl IntoIterator<Item = B>,
    ) -> Result<ChatDelta, ChatError> {
        let mut evicted_existing = 0usize;
        let mut prepared: Vec<ChatBlock> = Vec::new();
        let mut prepared_start = 0usize;

        for block in blocks {
            let NewChatBlock {
                id,
                kind,
                text,
                subject,
            } = block.into();
            if self.blocks[evicted_existing..].iter().any(|b| b.id == id)
                || prepared[prepared_start..].iter().any(|b| b.id == id)
            {
                return Err(ChatError::DuplicateBlock(id));
            }
            let text = sanitize_text(&text);
            if text.chars().count() > MAX_BLOCK_CHARS {
                return Err(ChatError::TextTooLong);
            }
            let active = (self.blocks.len() - evicted_existing) + (prepared.len() - prepared_start);
            if active == MAX_CHAT_BLOCKS {
                if evicted_existing < self.blocks.len() {
                    evicted_existing += 1;
                } else {
                    prepared_start += 1;
                }
            }
            prepared.push(ChatBlock {
                id,
                kind,
                text,
                answers: Vec::new(),
                subject,
            });
        }

        if prepared.is_empty() {
            return Ok(ChatDelta::None);
        }
        if evicted_existing > 0 {
            self.blocks.drain(..evicted_existing);
        }
        let added = prepared.len() - prepared_start;
        self.blocks.extend(prepared.drain(prepared_start..));
        self.version += 1;
        Ok(ChatDelta::Appended {
            evicted: evicted_existing,
            added,
        })
    }

    /// Writes `text` at the end of block `id`, as an agent's answer streams in.
    pub fn write(&mut self, id: u64, text: &str) -> Result<ChatDelta, ChatError> {
        let index = self.block_index(id)?;
        let more = sanitize_text(text);
        let block = &mut self.blocks[index];
        if block.text.chars().count() + more.chars().count() > MAX_BLOCK_CHARS {
            return Err(ChatError::TextTooLong);
        }
        let old_len = block.text.len();
        block.text.push_str(&more);
        self.version += 1;
        Ok(ChatDelta::Written { index, old_len })
    }

    /// Replaces the text of block `id`.
    pub fn update(&mut self, id: u64, text: &str) -> Result<ChatDelta, ChatError> {
        let text = sanitize_text(text);
        if text.chars().count() > MAX_BLOCK_CHARS {
            return Err(ChatError::TextTooLong);
        }
        let index = self.block_index(id)?;
        let block = &mut self.blocks[index];
        let old_len = block.text.len();
        block.text = text;
        self.version += 1;
        Ok(ChatDelta::Updated { index, old_len })
    }

    /// Gives block `id` rows for `answers`, or takes them away when empty.
    pub fn set_answers(
        &mut self,
        id: u64,
        answers: Vec<DialogChoice>,
    ) -> Result<ChatDelta, ChatError> {
        let index = self.block_index(id)?;
        let block = &mut self.blocks[index];
        block.answers = answers;
        let old_len = block.text.len();
        self.version += 1;
        Ok(ChatDelta::Updated { index, old_len })
    }

    fn block_index(&self, id: u64) -> Result<usize, ChatError> {
        self.blocks
            .iter()
            .position(|b| b.id == id)
            .ok_or(ChatError::UnknownBlock(id))
    }
}

#[cfg(test)]
mod layout_tests;
#[cfg(test)]
mod tests;
