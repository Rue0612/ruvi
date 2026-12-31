//! The chat's text kept in its tab's scratch buffer (decision 0032), so `/`,
//! `n`, `N`, `*` and the search history work in the chat as in a file. Each
//! block is its text and a blank line; only the part that changed is
//! rewritten. Ruvi still draws the chat from its blocks: the buffer is never
//! shown.

use std::collections::BTreeMap;

use ruvi_core::buffer::Buffer;
use ruvi_core::chat::{ChatBlock, ChatDelta, ChatLayout, ChatMatch, ChatRowKind};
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
    /// Where each block's text starts in the buffer, in bytes.
    starts: Vec<usize>,
    /// Total bytes currently mirrored in the buffer.
    total_bytes: usize,
    /// The cursor in the buffer the chat's selection last matched: a cursor
    /// elsewhere was moved by a search, so the selection follows it.
    pub(crate) cursor: CharIdx,
}

impl ChatMirror {
    pub(crate) const fn new(buffer: BufferId) -> Self {
        Self {
            buffer,
            starts: Vec::new(),
            total_bytes: 0,
            cursor: CharIdx(0),
        }
    }

    /// Commits only the slice changed by `delta` directly to the scratch buffer.
    ///
    /// # Errors
    /// `REQUEST_FAILED` when the buffer is gone or refuses the change.
    pub(crate) fn apply_delta(
        &mut self,
        editor: &mut EditorState,
        blocks: &[ChatBlock],
        delta: ChatDelta,
    ) -> Result<(), ResponseError> {
        match delta {
            ChatDelta::None => {}
            ChatDelta::Appended { evicted, added } => {
                self.apply_appended(editor, blocks, evicted, added)?;
            }
            ChatDelta::Written { index, old_len } => {
                self.apply_written(editor, blocks, index, old_len)?;
            }
            ChatDelta::Updated { index, old_len } => {
                self.apply_updated(editor, blocks, index, old_len)?;
            }
        }
        if editor.active_buffer_id() == self.buffer {
            self.cursor = editor.cursor();
        }
        Ok(())
    }

    fn commit_edits(
        &self,
        editor: &mut EditorState,
        edits: Vec<Edit>,
    ) -> Result<(), ResponseError> {
        if edits.is_empty() {
            return Ok(());
        }
        let changes = editor
            .buffer(self.buffer)
            .and_then(|buf| ChangeSet::from_edits(edits, buf.rope()).ok())
            .ok_or_else(gone)?;
        commit::commit_with(
            editor,
            self.buffer,
            changes,
            (TxOrigin::External, None),
            EditorState::commit_scratch,
        )?;
        Ok(())
    }

    fn apply_appended(
        &mut self,
        editor: &mut EditorState,
        blocks: &[ChatBlock],
        evicted: usize,
        added: usize,
    ) -> Result<(), ResponseError> {
        let drop_bytes = if evicted == 0 {
            0
        } else if evicted >= self.starts.len() {
            self.total_bytes
        } else {
            self.starts[evicted]
        };

        let first_new = blocks.len().saturating_sub(added);
        let new_blocks = &blocks[first_new..];
        let inserted = if new_blocks.is_empty() {
            String::new()
        } else {
            let cap: usize = new_blocks
                .iter()
                .map(|b| b.text.len() + BLOCK_END.len())
                .sum();
            let mut out = String::with_capacity(cap);
            for block in new_blocks {
                out.push_str(&block.text);
                out.push_str(BLOCK_END);
            }
            out
        };

        let mut edits = Vec::with_capacity(2);
        if drop_bytes > 0 && drop_bytes == self.total_bytes {
            edits.push(Edit::new(ByteIdx(0), ByteIdx(drop_bytes), inserted));
        } else {
            if drop_bytes > 0 {
                edits.push(Edit::new(ByteIdx(0), ByteIdx(drop_bytes), ""));
            }
            if !inserted.is_empty() {
                edits.push(Edit::new(
                    ByteIdx(self.total_bytes),
                    ByteIdx(self.total_bytes),
                    inserted,
                ));
            }
        }
        self.commit_edits(editor, edits)?;

        if evicted >= self.starts.len() {
            self.starts.clear();
            self.total_bytes = 0;
        } else if evicted > 0 {
            self.starts.drain(..evicted);
            for start in &mut self.starts {
                *start -= drop_bytes;
            }
            self.total_bytes -= drop_bytes;
        }
        for block in new_blocks {
            self.starts.push(self.total_bytes);
            self.total_bytes += block.text.len() + BLOCK_END.len();
        }
        Ok(())
    }

    fn apply_written(
        &mut self,
        editor: &mut EditorState,
        blocks: &[ChatBlock],
        index: usize,
        old_len: usize,
    ) -> Result<(), ResponseError> {
        let Some(block) = blocks.get(index) else {
            return Ok(());
        };
        let added = &block.text[old_len..];
        if added.is_empty() {
            return Ok(());
        }
        let at = self.starts[index] + old_len;
        self.commit_edits(editor, vec![Edit::new(ByteIdx(at), ByteIdx(at), added)])?;
        let delta = added.len();
        for start in &mut self.starts[index + 1..] {
            *start += delta;
        }
        self.total_bytes += delta;
        Ok(())
    }

    fn apply_updated(
        &mut self,
        editor: &mut EditorState,
        blocks: &[ChatBlock],
        index: usize,
        old_len: usize,
    ) -> Result<(), ResponseError> {
        let Some(block) = blocks.get(index) else {
            return Ok(());
        };
        let start = self.starts[index];
        let old_end = start + old_len;
        let new_len = block.text.len();
        if old_len == 0 && new_len == 0 {
            return Ok(());
        }
        self.commit_edits(
            editor,
            vec![Edit::new(
                ByteIdx(start),
                ByteIdx(old_end),
                block.text.as_str(),
            )],
        )?;
        if new_len > old_len {
            let delta = new_len - old_len;
            for s in &mut self.starts[index + 1..] {
                *s += delta;
            }
            self.total_bytes += delta;
        } else if old_len > new_len {
            let delta = old_len - new_len;
            for s in &mut self.starts[index + 1..] {
                *s -= delta;
            }
            self.total_bytes -= delta;
        }
        Ok(())
    }

    /// The block and the byte in its text at byte `byte` of the buffer.
    pub(crate) fn locate(&self, byte: usize) -> Option<(usize, usize)> {
        let block = self.starts.partition_point(|&s| s <= byte).checked_sub(1)?;
        Some((block, byte - self.starts[block]))
    }

    /// The buffer's char at byte `offset` of block `block`'s text.
    pub(crate) fn char_at(
        &self,
        editor: &EditorState,
        block: usize,
        offset: usize,
    ) -> Option<CharIdx> {
        let rope = editor.buffer(self.buffer)?.rope();
        let byte = self
            .starts
            .get(block)?
            .saturating_add(offset)
            .min(rope.len_bytes());
        Some(CharIdx(rope.byte_to_char(byte)))
    }

    /// Projects `rows` of search matches in `buf` into block-keyed ranges,
    /// marking `current` when matched.
    fn project_rows<'a>(
        &self,
        buf: &Buffer,
        rows: impl Iterator<Item = (&'a BufferRow, &'a Vec<(usize, usize)>)>,
        current: Option<(BufferRow, usize, usize)>,
    ) -> BTreeMap<usize, Vec<ChatMatch>> {
        let mut out: BTreeMap<usize, Vec<ChatMatch>> = BTreeMap::new();
        for (&row, spans) in rows {
            for &(start, end) in spans {
                let is_current = current == Some((row, start, end));
                if let Some(m) = self.span(buf, row, start, end, is_current) {
                    out.entry(m.block).or_default().push(m);
                }
            }
        }
        out
    }

    /// The scratch-buffer byte range `[start, end)` covered by visible text
    /// rows in `layout.rows[top..top + height]`, or `None` when none exist.
    fn visible_byte_range(
        &self,
        layout: &ChatLayout,
        top: usize,
        height: u16,
    ) -> Option<(usize, usize)> {
        let start_row = top.min(layout.rows.len());
        let end_row = start_row
            .saturating_add(usize::from(height))
            .min(layout.rows.len());
        let mut range: Option<(usize, usize)> = None;
        for row in &layout.rows[start_row..end_row] {
            let ChatRowKind::Text { start, end, .. } = row.kind else {
                continue;
            };
            if start >= end {
                continue;
            }
            let Some(&block_start) = self.starts.get(row.block) else {
                continue;
            };
            let lo = block_start.saturating_add(start);
            let hi = block_start.saturating_add(end);
            range = Some(match range {
                Some((min_lo, max_hi)) => (min_lo.min(lo), max_hi.max(hi)),
                None => (lo, hi),
            });
        }
        range
    }

    /// A match at bytes `start..end` of buffer row `row`, within one block.
    fn span(
        &self,
        buf: &Buffer,
        row: BufferRow,
        start: usize,
        end: usize,
        current: bool,
    ) -> Option<ChatMatch> {
        let rope = buf.rope();
        if row.0 >= rope.len_lines() {
            return None;
        }
        let line = rope.line_to_byte(row.0);
        let (block, offset) = self.locate(line + start)?;
        let next = self
            .starts
            .get(block + 1)
            .copied()
            .unwrap_or(self.total_bytes);
        let len = next - self.starts[block] - BLOCK_END.len();
        let end = (offset + end.saturating_sub(start)).min(len);
        (offset < end).then_some(ChatMatch {
            block,
            start: offset,
            end,
            current,
        })
    }

    /// Search matches by block intersecting the visible viewport
    /// `layout.rows[top..top + height]`, for drawing.
    pub(crate) fn matches_by_block_in_view(
        &self,
        editor: &EditorState,
        layout: &ChatLayout,
        top: usize,
        height: u16,
    ) -> BTreeMap<usize, Vec<ChatMatch>> {
        if editor.active_buffer_id() != self.buffer || height == 0 {
            return BTreeMap::new();
        }
        let (rows, current) = editor.search_matches();
        if rows.is_empty() {
            return BTreeMap::new();
        }
        let Some(buf) = editor.buffer(self.buffer) else {
            return BTreeMap::new();
        };
        let Some((start_byte, end_byte)) = self.visible_byte_range(layout, top, height) else {
            return BTreeMap::new();
        };
        let rope = buf.rope();
        let len_bytes = rope.len_bytes();
        if len_bytes == 0 || start_byte >= len_bytes {
            return BTreeMap::new();
        }
        let first_line = rope.byte_to_line(start_byte);
        let last_byte = end_byte.saturating_sub(1).min(len_bytes - 1);
        let last_line = rope.byte_to_line(last_byte);
        let visible_rows = rows.range(BufferRow(first_line)..=BufferRow(last_line));
        self.project_rows(buf, visible_rows, current)
    }

    /// All search matches by block across the full buffer.
    #[cfg(test)]
    pub(crate) fn matches_by_block(&self, editor: &EditorState) -> BTreeMap<usize, Vec<ChatMatch>> {
        if editor.active_buffer_id() != self.buffer {
            return BTreeMap::new();
        }
        let Some(buf) = editor.buffer(self.buffer) else {
            return BTreeMap::new();
        };
        let (rows, current) = editor.search_matches();
        self.project_rows(buf, rows.iter(), current)
    }
}

#[cfg(test)]
#[path = "chat_mirror_tests.rs"]
mod tests;
