//! The message area under the windows (decision 0099). A status or error
//! message that fits on the command row stays there; a longer one opens a box
//! over the rows above it, with the keys that go on. A message taller than
//! the screen is shown a page at a time (`:help more-prompt`).
//!
//! Frontend- and mode-agnostic: it lays a message out in cells and scrolls it.
//! Drawing and turning keys into [`PagerScroll`] steps stay with the frontend
//! and the input layer.

use std::borrow::Cow;

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// Severity of a status message shown on the command line or in `:messages`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MessageSeverity {
    /// Informational status update.
    #[default]
    Info,
    /// Non-fatal warning.
    Warn,
    /// Error or failure.
    Error,
}

impl MessageSeverity {
    /// Bracketed severity tag for `:messages` entries and accessible status cues.
    #[must_use]
    pub const fn tag(self) -> &'static str {
        match self {
            Self::Info => "[INFO]",
            Self::Warn => "[WARN]",
            Self::Error => "[ERROR]",
        }
    }

    /// Concise non-color cue prepended on the command line for non-info messages.
    #[must_use]
    pub const fn status_prefix(self) -> &'static str {
        match self {
            Self::Info => "",
            Self::Warn => "[WARN] ",
            Self::Error => "[ERROR] ",
        }
    }
}

/// One status message with its severity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusMessage {
    /// Message text.
    pub text: String,
    /// Message severity.
    pub severity: MessageSeverity,
}

impl StatusMessage {
    /// Creates a status message with an explicit severity.
    #[must_use]
    pub const fn new(text: String, severity: MessageSeverity) -> Self {
        Self { text, severity }
    }

    /// Creates an informational status message.
    #[must_use]
    pub const fn info(text: String) -> Self {
        Self::new(text, MessageSeverity::Info)
    }

    /// Creates a warning status message.
    #[must_use]
    pub const fn warn(text: String) -> Self {
        Self::new(text, MessageSeverity::Warn)
    }

    /// Creates an error status message.
    #[must_use]
    pub const fn error(text: String) -> Self {
        Self::new(text, MessageSeverity::Error)
    }
}

/// Formats a status message for the command line with its accessible severity
/// cue (for `Warn` and `Error`) and an optional compact unread badge.
#[must_use]
pub fn format_status_message(
    text: &str,
    severity: MessageSeverity,
    unread_more: usize,
) -> Cow<'_, str> {
    if text.is_empty() && unread_more == 0 {
        return Cow::Borrowed("");
    }
    let prefix = if text.is_empty() {
        ""
    } else {
        severity.status_prefix()
    };
    if prefix.is_empty() && unread_more == 0 {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(prefix.len() + text.len() + 24);
    out.push_str(prefix);
    out.push_str(text);
    if unread_more > 0 {
        use std::fmt::Write as _;
        let _ = write!(out, " (+{unread_more} more, :messages)");
    }
    Cow::Owned(out)
}

/// Rows of the box besides the message: the keys, with an empty row around
/// them and over the message.
const AIRY_ROWS: usize = 4;
/// The same on a short screen: only the keys.
const TIGHT_ROWS: usize = 1;
/// Fewest screen rows for the empty rows.
const MIN_AIRY_SCREEN_ROWS: usize = 12;
/// Fewest screen rows that leave room for a message row above the keys.
const MIN_PROMPT_SCREEN_ROWS: usize = 2;

/// What the box under a message waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessagePrompt {
    /// The message fits on the command row: no box, keys go to the editor.
    None,
    /// The whole message, or its last page: a key closes it.
    HitEnter,
    /// One page of the message, with more under it.
    More,
}

/// What the message area shows on a screen of a given size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageView<'a> {
    /// Message rows, top to bottom.
    pub rows: &'a [String],
    /// What the box waits for.
    pub prompt: MessagePrompt,
    /// Whether the box has empty rows around the message and the keys.
    pub airy: bool,
}

/// A message wrapped to its place: the command row, or the box.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageLayout {
    rows: Vec<String>,
    fits_command_row: bool,
}

/// Rows of the box besides the message, on a screen `screen_rows` high.
const fn rows_around(screen_rows: usize) -> usize {
    if screen_rows < MIN_AIRY_SCREEN_ROWS {
        TIGHT_ROWS
    } else {
        AIRY_ROWS
    }
}

impl MessageLayout {
    /// Lays `message` out on a screen `cols` cells wide, where the box takes
    /// `edges` of them for itself. `sanitize` removes terminal control
    /// characters from each line before it is measured, so the layout matches
    /// what is drawn. Embedded newlines start new rows; trailing newlines are
    /// dropped so a message ending in one does not open the box.
    #[must_use]
    pub fn new(
        message: &str,
        cols: usize,
        edges: usize,
        sanitize: impl Fn(&str) -> Cow<'_, str>,
    ) -> Self {
        let lines = message.trim_end_matches(['\n', '\r']).split('\n');
        let lines: Vec<Cow<'_, str>> = lines
            .map(|line| sanitize(line.strip_suffix('\r').unwrap_or(line)))
            .collect();
        // Like Vim, a message must leave the last column free to stay on the
        // command row. A zero-width screen has no room for a box either.
        let fits_command_row = cols == 0 || (lines.len() == 1 && lines[0].width() < cols);
        let mut rows = Vec::new();
        for line in &lines {
            if fits_command_row {
                rows.push(line.to_string());
            } else {
                wrap_into(line, cols.saturating_sub(edges).max(1), &mut rows);
            }
        }
        Self {
            rows,
            fits_command_row,
        }
    }

    /// Rows of the wrapped message.
    #[must_use]
    pub fn rows(&self) -> &[String] {
        &self.rows
    }

    /// What a screen `screen_rows` high shows when the page starts at message
    /// row `top`.
    #[must_use]
    pub fn view(&self, top: usize, screen_rows: usize) -> MessageView<'_> {
        let total = self.rows.len();
        if self.fits_command_row || screen_rows < MIN_PROMPT_SCREEN_ROWS {
            return MessageView {
                rows: &self.rows[..total.min(1)],
                prompt: MessagePrompt::None,
                airy: false,
            };
        }
        let page = Self::page(screen_rows);
        let first = top.min(total.saturating_sub(page));
        let end = total.min(first + page);
        MessageView {
            rows: &self.rows[first..end],
            prompt: if end < total {
                MessagePrompt::More
            } else {
                MessagePrompt::HitEnter
            },
            airy: rows_around(screen_rows) == AIRY_ROWS,
        }
    }

    /// Message rows of a page on a screen `screen_rows` high.
    fn page(screen_rows: usize) -> usize {
        screen_rows.saturating_sub(rows_around(screen_rows)).max(1)
    }
}

/// One scroll step of a message taller than the screen.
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

/// Appends `line` to `rows`, broken at its spaces into rows at most `cols`
/// cells wide, and inside a word that is wider. A grapheme wider than the
/// screen gets a row to itself.
fn wrap_into(line: &str, cols: usize, rows: &mut Vec<String>) {
    let mut row = String::new();
    // Where the last word of `row` starts, after the first word.
    let mut word = None;
    for grapheme in line.graphemes(true) {
        if row.width() + grapheme.width() > cols && !row.is_empty() {
            let rest = match word.take() {
                _ if grapheme == " " => String::new(),
                Some(at) => row.split_off(at),
                None => String::new(),
            };
            rows.push(std::mem::replace(&mut row, rest).trim_end().to_owned());
            if grapheme == " " {
                continue;
            }
        }
        row.push_str(grapheme);
        if grapheme == " " && !row.trim_start().is_empty() {
            word = Some(row.len());
        }
    }
    rows.push(row);
}

#[cfg(test)]
#[path = "message_pager_tests.rs"]
mod tests;
