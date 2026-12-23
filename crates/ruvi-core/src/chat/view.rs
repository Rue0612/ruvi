//! Where the user is in a chat: the row of the cursor, which picks the
//! selected block, and the first row on screen.

use super::layout::ChatLayout;

/// How j and k move (`chat_move` in `config.toml`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChatMove {
    /// A block that fits in [`ChatView::max_block_rows`] is one step; a
    /// taller one is walked row by row.
    #[default]
    Mixed,
    /// Always one block.
    Block,
    /// Always one row.
    Line,
}

/// The cursor and scroll of one chat view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChatView {
    /// The cursor's row in the layout; always on a block's row.
    pub cursor: usize,
    /// The first row on screen.
    pub top: usize,
    /// Whether the view stays on the last block as blocks arrive.
    pub follow: bool,
}

impl ChatView {
    /// A view that starts on the last block and follows new ones.
    #[must_use]
    pub const fn following() -> Self {
        Self {
            cursor: 0,
            top: 0,
            follow: true,
        }
    }

    /// The block the cursor is on.
    #[must_use]
    pub fn selected(&self, layout: &ChatLayout) -> Option<usize> {
        layout.block_at(self.cursor)
    }

    /// Rows a block may have and still be one step in [`ChatMove::Mixed`]:
    /// `fraction` of the `rows` on screen.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the fraction is in 0..=1, so the result fits the screen's rows"
    )]
    pub fn max_block_rows(rows: u16, fraction: f64) -> usize {
        (f64::from(rows) * fraction.clamp(0.0, 1.0)).floor() as usize
    }

    /// Moves one step down.
    pub fn down(&mut self, layout: &ChatLayout, how: ChatMove, max_rows: usize) {
        let Some(block) = self.selected(layout) else {
            return;
        };
        let walk = match how {
            ChatMove::Line => true,
            ChatMove::Block => false,
            ChatMove::Mixed => layout.height(block) > max_rows,
        };
        if walk && self.cursor + 1 < layout.ends[block] {
            self.cursor += 1;
        } else if block + 1 < layout.starts.len() {
            self.cursor = layout.starts[block + 1];
        }
        self.follow = self.on_last(layout);
    }

    /// Moves one step up.
    pub fn up(&mut self, layout: &ChatLayout, how: ChatMove, max_rows: usize) {
        let Some(block) = self.selected(layout) else {
            return;
        };
        let walks = |b: usize| match how {
            ChatMove::Line => true,
            ChatMove::Block => false,
            ChatMove::Mixed => layout.height(b) > max_rows,
        };
        if walks(block) && self.cursor > layout.starts[block] {
            self.cursor -= 1;
        } else if block > 0 {
            let prev = block - 1;
            self.cursor = if walks(prev) {
                layout.ends[prev] - 1
            } else {
                layout.starts[prev]
            };
        }
        self.follow = false;
    }

    /// Moves to the first block.
    pub fn first(&mut self, layout: &ChatLayout) {
        if let Some(&start) = layout.starts.first() {
            self.cursor = start;
            self.top = 0;
        }
        self.follow = self.on_last(layout);
    }

    /// Moves to the last block and follows new ones.
    pub fn last(&mut self, layout: &ChatLayout) {
        if let Some(&start) = layout.starts.last() {
            self.cursor = start;
        }
        self.follow = true;
    }

    /// Moves the cursor to `row` (a search match), following new blocks
    /// when it is on the last one.
    pub fn select_row(&mut self, layout: &ChatLayout, row: usize) {
        if layout.block_at(row).is_some() {
            self.cursor = row;
            self.follow = self.on_last(layout);
        }
    }

    /// Scrolls `delta` rows (down when positive), keeping the cursor on
    /// screen.
    pub fn scroll(&mut self, layout: &ChatLayout, delta: isize, rows: u16) {
        let max_top = layout.rows.len().saturating_sub(usize::from(rows));
        self.top = self.top.saturating_add_signed(delta).min(max_top);
        let bottom = self.top + usize::from(rows);
        if self.cursor < self.top || self.cursor >= bottom {
            let row =
                (self.top..bottom.min(layout.rows.len())).find(|&r| layout.block_at(r).is_some());
            if let Some(row) = row {
                self.cursor = row;
            }
        }
        self.follow = false;
    }

    /// Settles the view after the layout changed or before drawing: keeps
    /// the cursor on a block's row, goes to the last block when following,
    /// and scrolls so the cursor, and its whole block when it fits, show.
    pub fn settle(&mut self, layout: &ChatLayout, rows: u16) {
        if layout.starts.is_empty() {
            *self = Self {
                follow: self.follow,
                ..Self::default()
            };
            return;
        }
        if self.follow {
            self.cursor = *layout.starts.last().unwrap_or(&0);
        }
        self.cursor = self.cursor.min(layout.rows.len() - 1);
        if layout.block_at(self.cursor).is_none() {
            self.cursor += 1;
        }
        let rows = usize::from(rows.max(1));
        let block = layout.block_at(self.cursor).unwrap_or(0);
        let (start, end) = (layout.starts[block], layout.ends[block]);
        if end - start <= rows {
            if end > self.top + rows {
                self.top = end - rows;
            }
            if start < self.top {
                self.top = start;
            }
        } else if self.cursor >= self.top + rows {
            self.top = self.cursor + 1 - rows;
        } else if self.cursor < self.top {
            self.top = self.cursor;
        }
        if self.follow {
            self.top = layout.rows.len().saturating_sub(rows);
        }
    }

    fn on_last(&self, layout: &ChatLayout) -> bool {
        self.selected(layout)
            .is_some_and(|b| b + 1 == layout.starts.len())
    }
}
