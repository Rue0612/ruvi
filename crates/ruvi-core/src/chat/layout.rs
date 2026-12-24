//! Rows of a chat at one width: each block's text wrapped to the cells left
//! after its lead, panels padded by a row above and below, and one gap row
//! between blocks.

use super::{ChatBlock, ChatBlockKind};
use crate::visible_text::visible_width;
use unicode_segmentation::UnicodeSegmentation;

/// Cells before a block's text: a panel's bar and a space, or the indent of
/// plain text.
pub const LEAD_COLS: u16 = 2;
/// Extra cells before the text of a block with a mark on its first row
/// (a tool, the end of a turn): the mark and a space.
pub const MARK_COLS: u16 = 2;
/// Rows between two blocks.
pub const GAP_ROWS: usize = 1;

/// What one row of the chat holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatRowKind {
    /// The empty row between two blocks.
    Gap,
    /// A panel's empty row above or below its text.
    Pad,
    /// A piece of the block's text, as a byte range of it.
    Text {
        /// Whether this is the block's first text row (where a mark goes).
        first: bool,
        /// Start byte in the block's text.
        start: usize,
        /// End byte in the block's text.
        end: usize,
    },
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
        ChatBlockKind::Tool | ChatBlockKind::TurnMeta => LEAD_COLS + MARK_COLS,
        _ => LEAD_COLS,
    }
}

impl ChatLayout {
    /// Lays out `blocks` for a view `width` cells wide.
    #[must_use]
    pub fn new(blocks: &[ChatBlock], width: u16) -> Self {
        let mut layout = Self::default();
        for (index, block) in blocks.iter().enumerate() {
            if index > 0 {
                for _ in 0..GAP_ROWS {
                    layout.rows.push(ChatRow {
                        block: index,
                        kind: ChatRowKind::Gap,
                    });
                }
            }
            layout.starts.push(layout.rows.len());
            let panel = block.kind.is_panel();
            if panel {
                layout.push(index, ChatRowKind::Pad);
            }
            let cells = usize::from(width.saturating_sub(text_col(block.kind)).max(1));
            // Blank lines around the text are the plugin's spacing; the
            // layout spaces blocks itself.
            let shown = block.text.trim_matches('\n');
            let skipped = block.text.len() - block.text.trim_start_matches('\n').len();
            let mut first = true;
            for (start, end) in wrap(shown, cells) {
                let (start, end) = (start + skipped, end + skipped);
                layout.push(index, ChatRowKind::Text { first, start, end });
                first = false;
            }
            if panel {
                layout.push(index, ChatRowKind::Pad);
            }
            layout.ends.push(layout.rows.len());
        }
        layout
    }

    fn push(&mut self, block: usize, kind: ChatRowKind) {
        self.rows.push(ChatRow { block, kind });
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
