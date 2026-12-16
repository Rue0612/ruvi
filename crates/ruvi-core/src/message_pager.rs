//! The message area under the windows, like Vim's (`:help hit-enter`,
//! `:help more-prompt`). A status or error message that fits on the command
//! row stays there; a longer one wraps over as many rows as it needs and grows
//! upward over the windows, with the hit-enter prompt under it. A message
//! taller than the screen is shown a page at a time above the more prompt.
//!
//! Frontend- and mode-agnostic: it lays a message out in cells and scrolls it.
//! Drawing and turning keys into [`PagerScroll`] steps stay with the frontend
//! and the input layer.

use std::borrow::Cow;

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// Prompt under a message that takes more than the command row.
pub const HIT_ENTER_PROMPT: &str = "Press ENTER or type command to continue";
/// Prompt under each page of a message taller than the screen.
pub const MORE_PROMPT: &str = "-- More --";
/// Rows the more prompt takes under a page.
const MORE_PROMPT_ROWS: usize = 1;
/// Fewest screen rows that leave room for a message row above a prompt.
const MIN_PROMPT_SCREEN_ROWS: usize = 2;

/// The prompt shown under a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessagePrompt {
    /// The message fits on the command row: no prompt, keys go to the editor.
    None,
    /// The whole message (or its tail) above [`HIT_ENTER_PROMPT`].
    HitEnter,
    /// One page of the message above [`MORE_PROMPT`].
    More,
}

/// What the message area shows on a screen of a given size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageView<'a> {
    /// Message rows, top to bottom.
    pub rows: &'a [String],
    /// Prompt rows under `rows`; empty when `prompt` is [`MessagePrompt::None`].
    pub prompt_rows: &'a [String],
    /// Which prompt `prompt_rows` holds.
    pub prompt: MessagePrompt,
}

impl MessageView<'_> {
    /// Screen rows the message area takes, counted up from the bottom row.
    #[must_use]
    pub const fn height(&self) -> usize {
        self.rows.len() + self.prompt_rows.len()
    }
}

/// A message wrapped to a screen width, with the hit-enter prompt wrapped the
/// same way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageLayout {
    rows: Vec<String>,
    hit_enter_rows: Vec<String>,
    more_rows: Vec<String>,
    fits_command_row: bool,
}

impl MessageLayout {
    /// Wraps `message` to `cols` cells. `sanitize` removes terminal control
    /// characters from each line before it is measured, so the layout matches
    /// what is drawn. Embedded newlines start new rows; trailing newlines are
    /// dropped so a message ending in one does not ask for the hit-enter prompt.
    #[must_use]
    pub fn new(message: &str, cols: usize, sanitize: impl Fn(&str) -> Cow<'_, str>) -> Self {
        let mut rows = Vec::new();
        for line in message.trim_end_matches(['\n', '\r']).split('\n') {
            let line = line.strip_suffix('\r').unwrap_or(line);
            wrap_into(&sanitize(line), cols, &mut rows);
        }
        // Like Vim, a message must leave the last column free to stay on the
        // command row. A zero-width screen has no room for a prompt either.
        let fits_command_row = cols == 0 || (rows.len() == 1 && rows[0].width() < cols);
        Self {
            rows,
            hit_enter_rows: wrapped(HIT_ENTER_PROMPT, cols),
            more_rows: vec![MORE_PROMPT.to_owned()],
            fits_command_row,
        }
    }

    /// Rows of the wrapped message.
    #[must_use]
    pub fn rows(&self) -> &[String] {
        &self.rows
    }

    /// What a screen `screen_rows` high shows when the more prompt's page
    /// starts at message row `top`.
    #[must_use]
    pub fn view(&self, top: usize, screen_rows: usize) -> MessageView<'_> {
        let total = self.rows.len();
        if self.fits_command_row || screen_rows < MIN_PROMPT_SCREEN_ROWS {
            return MessageView {
                rows: &self.rows[..total.min(1)],
                prompt_rows: &[],
                prompt: MessagePrompt::None,
            };
        }
        let prompt_rows = &self.hit_enter_rows[..self.hit_enter_rows.len().min(screen_rows - 1)];
        let page = screen_rows - MORE_PROMPT_ROWS;
        if total + prompt_rows.len() > screen_rows && top + page < total {
            return MessageView {
                rows: &self.rows[top..top + page],
                prompt_rows: &self.more_rows,
                prompt: MessagePrompt::More,
            };
        }
        // Everything fits, or the last page: the tail of the message, the
        // way Vim scrolls the top rows away once the prompt is drawn.
        let shown = total.min(screen_rows - prompt_rows.len());
        MessageView {
            rows: &self.rows[total - shown..],
            prompt_rows,
            prompt: MessagePrompt::HitEnter,
        }
    }

    /// Rows per more-prompt page on a screen `screen_rows` high.
    fn page(screen_rows: usize) -> usize {
        screen_rows.saturating_sub(MORE_PROMPT_ROWS).max(1)
    }
}

/// One scroll step at the more prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PagerScroll {
    /// One row down (`j`, `<CR>`, `<Down>`).
    LineDown,
    /// One row up (`k`, `<Up>`).
    LineUp,
    /// Half a page down (`d`).
    HalfPageDown,
    /// Half a page up (`u`).
    HalfPageUp,
    /// A page down (`<Space>`, `f`, `<PageDown>`).
    PageDown,
    /// A page up (`b`, `<PageUp>`).
    PageUp,
    /// To the first page (`g`).
    Top,
    /// To the last page, which shows the hit-enter prompt (`G`).
    Bottom,
}

/// Where the more prompt's page starts, for the message it was scrolled on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MessagePager {
    message: Option<String>,
    top: usize,
}

impl MessagePager {
    /// First message row of the page for `message`: `0` for a message the
    /// pager has not scrolled yet, so every new message starts at the top.
    #[must_use]
    pub fn top_for(&self, message: &str) -> usize {
        if self.message.as_deref() == Some(message) {
            self.top
        } else {
            0
        }
    }

    /// Scrolls `message`, laid out as `layout`, by one `step` on a screen
    /// `screen_rows` high. Scrolling past the last page lands on it.
    pub fn scroll(
        &mut self,
        message: &str,
        layout: &MessageLayout,
        screen_rows: usize,
        step: PagerScroll,
    ) {
        let top = self.top_for(message);
        let page = MessageLayout::page(screen_rows);
        let half = (page / 2).max(1);
        let last = layout.rows().len().saturating_sub(page);
        let top = match step {
            PagerScroll::LineDown => top + 1,
            PagerScroll::LineUp => top.saturating_sub(1),
            PagerScroll::HalfPageDown => top + half,
            PagerScroll::HalfPageUp => top.saturating_sub(half),
            PagerScroll::PageDown => top + page,
            PagerScroll::PageUp => top.saturating_sub(page),
            PagerScroll::Top => 0,
            PagerScroll::Bottom => last,
        };
        self.top = top.min(last);
        if self.message.as_deref() != Some(message) {
            self.message = Some(message.to_owned());
        }
    }

    /// Forgets the scrolled message, when it is dismissed.
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// `text` wrapped to `cols` cells.
fn wrapped(text: &str, cols: usize) -> Vec<String> {
    let mut rows = Vec::new();
    wrap_into(text, cols, &mut rows);
    rows
}

/// Appends `line` to `rows`, broken into rows at most `cols` cells wide. A
/// grapheme wider than the screen gets a row to itself.
fn wrap_into(line: &str, cols: usize, rows: &mut Vec<String>) {
    let mut row = String::new();
    let mut row_width = 0;
    for grapheme in line.graphemes(true) {
        let width = grapheme.width();
        if row_width + width > cols && !row.is_empty() {
            rows.push(std::mem::take(&mut row));
            row_width = 0;
        }
        row.push_str(grapheme);
        row_width += width;
    }
    rows.push(row);
}

#[cfg(test)]
#[path = "message_pager_tests.rs"]
mod tests;
