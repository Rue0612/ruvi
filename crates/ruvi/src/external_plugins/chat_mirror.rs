//! The chat's text kept in its tab's scratch buffer (decision 0032), so `/`,
//! `n`, `N`, `*` and the search history work in the chat as in a file. Each
//! block is its text and a blank line; only the part that changed is
//! rewritten. Ruvi still draws the chat from its blocks: the buffer is never
//! shown.

use std::collections::BTreeMap;

use ruvi_core::chat::{ChatBlock, ChatMatch};
use ruvi_core::coords::{BufferRow, ByteIdx, CharIdx};
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::tx::{ChangeSet, Edit, TxOrigin};
use ruvi_protocols::jsonrpc::{ResponseError, error_codes};

use super::commit;

/// What follows each block in the buffer: its end and a blank line, so a
/// search never runs from one block into the next by accident.
const BLOCK_END: &str = "\n\n";

fn gone() -> ResponseError {
    ResponseError::new(error_codes::REQUEST_FAILED, "the chat's buffer is gone")
}

/// The chat's text in its scratch buffer.
#[derive(Clone, Debug)]
pub(crate) struct ChatMirror {
    /// The buffer.
    pub(crate) buffer: BufferId,
    /// The buffer's text as last written.
    text: String,
    /// Where each block's text starts in it, in bytes.
    starts: Vec<usize>,
    /// The cursor in the buffer the chat's selection last matched: a cursor
    /// elsewhere was moved by a search, so the selection follows it.
    pub(crate) cursor: CharIdx,
}

impl ChatMirror {
    pub(crate) const fn new(buffer: BufferId) -> Self {
        Self {
            buffer,
            text: String::new(),
            starts: Vec::new(),
            cursor: CharIdx(0),
        }
    }

    /// Rewrites the part of the buffer that differs from `blocks`.
    ///
    /// # Errors
    /// `REQUEST_FAILED` when the buffer is gone or refuses the change.
    pub(crate) fn sync(
        &mut self,
        editor: &mut EditorState,
        blocks: &[ChatBlock],
    ) -> Result<(), ResponseError> {
        let mut text = String::new();
        let mut starts = Vec::with_capacity(blocks.len());
        for block in blocks {
            starts.push(text.len());
            text.push_str(&block.text);
            text.push_str(BLOCK_END);
        }
        let (start, old_end, new_end) = changed(&self.text, &text);
        if start < old_end || start < new_end {
            let edit = Edit::new(ByteIdx(start), ByteIdx(old_end), &text[start..new_end]);
            let changes = editor
                .buffer(self.buffer)
                .and_then(|buf| ChangeSet::single(edit, buf.rope()).ok())
                .ok_or_else(gone)?;
            commit::commit_with(
                editor,
                self.buffer,
                changes,
                (TxOrigin::External, None),
                EditorState::commit_scratch,
            )?;
        }
        self.text = text;
        self.starts = starts;
        if editor.active_buffer_id() == self.buffer {
            self.cursor = editor.cursor();
        }
        Ok(())
    }

    /// The block and the byte in its text at byte `byte` of the buffer.
    pub(crate) fn locate(&self, byte: usize) -> Option<(usize, usize)> {
        let block = self.starts.partition_point(|&s| s <= byte).checked_sub(1)?;
        Some((block, byte - self.starts[block]))
    }

    /// The buffer's char at byte `offset` of block `block`'s text.
    pub(crate) fn char_at(&self, block: usize, offset: usize) -> Option<CharIdx> {
        let byte = self.starts.get(block)? + offset;
        let byte = (0..=byte).rev().find(|&b| self.text.is_char_boundary(b))?;
        Some(CharIdx(self.text[..byte].chars().count()))
    }

    /// The search matches of `editor` in this buffer, as ranges of block
    /// text. Empty unless the buffer is the active one, the one search
    /// matches are shown for.
    fn matches(&self, editor: &EditorState) -> Vec<ChatMatch> {
        if editor.active_buffer_id() != self.buffer {
            return Vec::new();
        }
        let (rows, current) = editor.search_matches();
        let mut out = Vec::new();
        for (row, spans) in rows {
            for &(start, end) in spans {
                let is_current = current == Some((*row, start, end));
                out.extend(self.span(*row, start, end, is_current));
            }
        }
        out
    }

    /// A match at bytes `start..end` of buffer row `row`, within one block.
    fn span(&self, row: BufferRow, start: usize, end: usize, current: bool) -> Option<ChatMatch> {
        let line = line_start(&self.text, row.0)?;
        let (block, offset) = self.locate(line + start)?;
        let next = self
            .starts
            .get(block + 1)
            .copied()
            .unwrap_or(self.text.len());
        let len = next - self.starts[block] - BLOCK_END.len();
        let end = (offset + end.saturating_sub(start)).min(len);
        (offset < end).then_some(ChatMatch {
            block,
            start: offset,
            end,
            current,
        })
    }

    /// Search matches by block, for drawing.
    pub(crate) fn matches_by_block(&self, editor: &EditorState) -> BTreeMap<usize, Vec<ChatMatch>> {
        let mut out: BTreeMap<usize, Vec<ChatMatch>> = BTreeMap::new();
        for m in self.matches(editor) {
            out.entry(m.block).or_default().push(m);
        }
        out
    }
}

/// The byte where line `row` of `text` starts.
fn line_start(text: &str, row: usize) -> Option<usize> {
    if row == 0 {
        return Some(0);
    }
    text.match_indices('\n').nth(row - 1).map(|(i, _)| i + 1)
}

/// The changed part of `new` against `old`: its start, its end in `old` and
/// its end in `new`, on char boundaries.
fn changed(old: &str, new: &str) -> (usize, usize, usize) {
    let mut start = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !(old.is_char_boundary(start) && new.is_char_boundary(start)) {
        start -= 1;
    }
    let room = old.len().min(new.len()) - start;
    let mut tail = old
        .bytes()
        .rev()
        .zip(new.bytes().rev())
        .take(room)
        .take_while(|(a, b)| a == b)
        .count();
    while !(old.is_char_boundary(old.len() - tail) && new.is_char_boundary(new.len() - tail)) {
        tail -= 1;
    }
    (start, old.len() - tail, new.len() - tail)
}

#[cfg(test)]
#[path = "chat_mirror_tests.rs"]
mod tests;
