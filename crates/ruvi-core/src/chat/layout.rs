//! Rows of a chat at one width: each block's text wrapped to the cells left
//! after its lead, panels padded by a row above and below, and one gap row
//! between blocks. A task takes one row, cut and not wrapped, and one for its
//! keys, which is the gap after it. A branch of the message above has no gap
//! before it.

use super::{ChatBlock, ChatBlockKind, ChatDelta};
use crate::visible_text::visible_width;
use unicode_segmentation::UnicodeSegmentation;

/// Cells before a block's text: a panel's bar and a space, or the indent of
/// plain text.
pub const LEAD_COLS: u16 = 2;
/// Extra cells before the text of a block with a mark on its first row
/// (the agent's text, a tool, the end of a turn): the mark and a space.
pub const MARK_COLS: u16 = 2;
/// Extra cells before the title of a permission that waits: its `▲` and a
/// space.
pub const CARE_COLS: u16 = 2;
/// Extra cells before the mark of a branch: `├─` and a space.
pub const BRANCH_COLS: u16 = 3;
/// Rows between two blocks.
pub const GAP_ROWS: usize = 1;

/// What one row of the chat holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatRowKind {
    /// The empty row between two blocks.
    Gap,
    /// A panel's empty row above or below its text.
    Pad,
    /// What the message was about.
    Subject,
    /// A piece of the block's text, as a byte range of it.
    Text {
        /// Whether this is the block's first text row (where a mark goes).
        first: bool,
        /// Start byte in the block's text.
        start: usize,
        /// End byte in the block's text.
        end: usize,
    },
    /// The answer at this index of a question.
    Answer(usize),
    /// The keys that answer a question, or those of a task.
    Hint,
}

/// One row of the chat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChatRow {
    /// The block it belongs to (for a gap, the block after it).
    pub block: usize,
    /// What it holds.
    pub kind: ChatRowKind,
}

/// The rows of a chat at one width.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChatLayout {
    /// Every row, top to bottom.
    pub rows: Vec<ChatRow>,
    /// The first row of each block.
    pub starts: Vec<usize>,
    /// The row after the last row of each block.
    pub ends: Vec<usize>,
}

/// Cells before the text of a block of `kind`.
#[must_use]
pub const fn text_col(kind: ChatBlockKind) -> u16 {
    match kind {
        ChatBlockKind::Agent
        | ChatBlockKind::Tool
        | ChatBlockKind::TurnMeta
        | ChatBlockKind::Task => LEAD_COLS + MARK_COLS,
        ChatBlockKind::Subtask => LEAD_COLS + BRANCH_COLS + MARK_COLS,
        _ => LEAD_COLS,
    }
}

impl ChatLayout {
    /// Lays out `blocks` for a view `width` cells wide.
    #[must_use]
    pub fn new(blocks: &[ChatBlock], width: u16) -> Self {
        let mut layout = Self::default();
        layout.push_blocks(blocks, 0, width);
        layout
    }

    /// Incrementally updates `self` for `delta` at `width` without re-wrapping
    /// unchanged blocks.
    pub fn apply_delta(&mut self, blocks: &[ChatBlock], width: u16, delta: ChatDelta) {
        match delta {
            ChatDelta::None => {}
            ChatDelta::Appended { evicted, added } => {
                self.evict_front(evicted);
                if added > 0 {
                    let first_new = blocks.len().saturating_sub(added);
                    self.push_blocks(blocks, first_new, width);
                }
            }
            ChatDelta::Written { index, old_len } => {
                if let Some(block) = blocks.get(index)
                    && block.text.len() != old_len
                {
                    self.update_block(index, block, width);
                }
            }
            ChatDelta::Updated { index, .. } => {
                if let Some(block) = blocks.get(index) {
                    self.update_block(index, block, width);
                }
            }
        }
    }

    /// Drops `evicted` oldest blocks from the front of the layout and shifts
    /// remaining row and block indices down.
    fn evict_front(&mut self, evicted: usize) {
        if evicted == 0 {
            return;
        }
        if evicted >= self.starts.len() {
            self.rows.clear();
            self.starts.clear();
            self.ends.clear();
            return;
        }
        let drop_rows = self.starts[evicted];
        self.rows.drain(..drop_rows);
        self.starts.drain(..evicted);
        self.ends.drain(..evicted);
        for start in &mut self.starts {
            *start -= drop_rows;
        }
        for end in &mut self.ends {
            *end -= drop_rows;
        }
        for row in &mut self.rows {
            row.block -= evicted;
        }
    }

    /// Appends wrapped rows for `blocks[first_new..]` at `width`.
    fn push_blocks(&mut self, blocks: &[ChatBlock], first_new: usize, width: u16) {
        for (index, block) in blocks.iter().enumerate().skip(first_new) {
            let before = index.checked_sub(1).map(|before| blocks[before].kind);
            if before.is_some_and(|before| has_gap(before, block.kind)) {
                for _ in 0..GAP_ROWS {
                    self.rows.push(ChatRow {
                        block: index,
                        kind: ChatRowKind::Gap,
                    });
                }
            }
            self.starts.push(self.rows.len());
            layout_block(block, index, width, &mut self.rows);
            self.ends.push(self.rows.len());
        }
    }

    /// Re-wraps a single block in place and shifts subsequent `starts`/`ends`
    /// if its row count changed.
    fn update_block(&mut self, index: usize, block: &ChatBlock, width: u16) {
        let old_start = self.starts[index];
        let old_end = self.ends[index];
        if index + 1 == self.starts.len() {
            self.rows.truncate(old_start);
            layout_block(block, index, width, &mut self.rows);
            self.ends[index] = self.rows.len();
            return;
        }
        let old_len = old_end - old_start;
        let mut replacement = Vec::with_capacity(old_len);
        layout_block(block, index, width, &mut replacement);
        let new_len = replacement.len();
        self.rows.splice(old_start..old_end, replacement);
        self.ends[index] = old_start + new_len;
        if new_len > old_len {
            let delta = new_len - old_len;
            for start in &mut self.starts[index + 1..] {
                *start += delta;
            }
            for end in &mut self.ends[index + 1..] {
                *end += delta;
            }
        } else if old_len > new_len {
            let delta = old_len - new_len;
            for start in &mut self.starts[index + 1..] {
                *start -= delta;
            }
            for end in &mut self.ends[index + 1..] {
                *end -= delta;
            }
        }
    }

    /// Rows of block `index`.
    #[must_use]
    pub fn height(&self, index: usize) -> usize {
        self.ends[index] - self.starts[index]
    }

    /// The text row of block `index` that holds byte `byte` of its text:
    /// the first or last one for a byte in the blank lines around it.
    #[must_use]
    pub fn row_of(&self, index: usize, byte: usize) -> Option<usize> {
        let rows = *self.starts.get(index)?..*self.ends.get(index)?;
        let mut found = None;
        for row in rows {
            if let ChatRowKind::Text { start, .. } = self.rows[row].kind {
                if found.is_some() && start > byte {
                    break;
                }
                found = Some(row);
            }
        }
        found
    }

    /// The block row `row` belongs to, `None` on a gap.
    #[must_use]
    pub fn block_at(&self, row: usize) -> Option<usize> {
        let r = self.rows.get(row)?;
        (r.kind != ChatRowKind::Gap).then_some(r.block)
    }
}

/// The end byte of the title of `text`, its first line after the blank ones
/// before it: what a waiting question shows apart from the rest.
#[must_use]
pub fn title_end(text: &str) -> usize {
    let start = text.len() - text.trim_start_matches('\n').len();
    text[start..]
        .find('\n')
        .map_or_else(|| text.trim_end_matches('\n').len(), |at| start + at)
}

/// Appends the wrapped text rows of `block` at `index`, `cells` wide. A
/// question that waits has its title, then an empty row, then the rest.
fn layout_text(block: &ChatBlock, index: usize, cells: usize, out: &mut Vec<ChatRow>) {
    // Blank lines around the text are the plugin's spacing; the
    // layout spaces blocks itself.
    let shown = block.text.trim_matches('\n');
    let skipped = block.text.len() - block.text.trim_start_matches('\n').len();
    let waits = block.answers > 0;
    let title = if waits {
        title_end(&block.text)
            .saturating_sub(skipped)
            .min(shown.len())
    } else {
        shown.len()
    };
    let care = waits && block.kind == ChatBlockKind::Permission;
    let mark = if care { usize::from(CARE_COLS) } else { 0 };
    let mut first = true;
    let mut push = |(start, end): (usize, usize), from: usize| {
        let (start, end) = (start + from, end + from);
        out.push(ChatRow {
            block: index,
            kind: ChatRowKind::Text { first, start, end },
        });
        first = false;
    };
    for range in wrap(&shown[..title], cells.saturating_sub(mark).max(1)) {
        push(range, skipped);
    }
    let body = shown[title..].trim_start_matches('\n');
    if !body.is_empty() {
        out.push(ChatRow {
            block: index,
            kind: ChatRowKind::Pad,
        });
        let at = skipped + shown.len() - body.len();
        for (start, end) in wrap(body, cells) {
            out.push(ChatRow {
                block: index,
                kind: ChatRowKind::Text {
                    first: false,
                    start: start + at,
                    end: end + at,
                },
            });
        }
    }
}

/// Appends the wrapped rows (including panel padding, excluding leading gap)
/// for `block` at `index` and `width`.
fn layout_block(block: &ChatBlock, index: usize, width: u16, out: &mut Vec<ChatRow>) {
    if block.kind.is_task() {
        return layout_task(block, index, out);
    }
    let panel = block.kind.is_panel();
    if panel {
        out.push(ChatRow {
            block: index,
            kind: ChatRowKind::Pad,
        });
        if block.subject.is_some() {
            out.push(ChatRow {
                block: index,
                kind: ChatRowKind::Subject,
            });
        }
    }
    let cells = usize::from(width.saturating_sub(text_col(block.kind)).max(1));
    layout_text(block, index, cells, out);
    if block.answers > 0 {
        let row = |kind| ChatRow { block: index, kind };
        out.push(row(ChatRowKind::Pad));
        out.extend((0..block.answers).map(|i| row(ChatRowKind::Answer(i))));
        out.extend([row(ChatRowKind::Pad), row(ChatRowKind::Hint)]);
    }
    if panel {
        out.push(ChatRow {
            block: index,
            kind: ChatRowKind::Pad,
        });
    }
}

/// Whether a gap row is between a block and the next one. The row for the keys
/// of a task is one already, and a branch hangs from what is above it.
fn has_gap(above: ChatBlockKind, below: ChatBlockKind) -> bool {
    above != ChatBlockKind::Task && below != ChatBlockKind::Subtask
}

/// Appends the row of a task, its title. One that is no branch has a row under
/// it for its keys, always, so that selecting it moves nothing.
fn layout_task(block: &ChatBlock, index: usize, out: &mut Vec<ChatRow>) {
    let start = block.text.len() - block.text.trim_start_matches('\n').len();
    let end = title_end(&block.text).max(start);
    let row = |kind| ChatRow { block: index, kind };
    out.push(row(ChatRowKind::Text {
        first: true,
        start,
        end,
    }));
    if block.kind == ChatBlockKind::Task {
        out.push(row(ChatRowKind::Hint));
    }
}

/// Byte ranges of `text` wrapped to `cells`: at newlines, and at the last
/// space that fits, or mid-word when a word is wider than a row. An empty
/// text still gives one empty row.
fn wrap(text: &str, cells: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut line_start = 0;
    for line in text.split('\n') {
        wrap_line(line, line_start, cells, &mut out);
        line_start += line.len() + 1;
    }
    out
}

fn wrap_line(line: &str, offset: usize, cells: usize, out: &mut Vec<(usize, usize)>) {
    if line.is_empty() {
        out.push((offset, offset));
        return;
    }
    let mut row_start = 0;
    let mut width = 0;
    let mut last_space: Option<usize> = None;
    for (at, grapheme) in line.grapheme_indices(true) {
        let w = visible_width(grapheme);
        if width + w > cells && at > row_start {
            let cut = last_space.filter(|&s| s > row_start).unwrap_or(at);
            out.push((offset + row_start, offset + cut));
            row_start = if line[cut..].starts_with(' ') {
                cut + 1
            } else {
                cut
            };
            if row_start > at {
                width = 0;
                last_space = None;
                continue;
            }
            width = visible_width(&line[row_start..at]);
            last_space = line[row_start..at].rfind(' ').map(|i| row_start + i);
        }
        if grapheme == " " {
            last_space = Some(at);
        }
        width += w;
    }
    out.push((offset + row_start, offset + line.len()));
}
