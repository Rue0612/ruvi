//! The box every card, dialog, list and menu is drawn in (decision 0099): a
//! filled block without a border, with a bar on its left. The caller computes
//! where it goes; a [`Block`] says what it holds, and [`draw_block`] answers
//! with the area left for the caller's own rows. Clicks read the same area
//! from [`Block::content`]. Callers draw only there and assume no bar or edge.

use ruvi_core::layout::Rect;
use ruvi_core::overlays::DialogKind;

use crate::ui::grid::{CellGrid, CellModifiers, Color, CursorShape};
use crate::ui::overlays::{Span, put_spans, width};
use crate::ui::render::{PluginRole, UiTheme};

/// The bar on the left of a block.
pub(super) const BAR: &str = "\u{258e}";
/// Columns of a block before its text: the bar and a blank.
pub(super) const TEXT_AT: u16 = 2;
/// Blank columns after a block's text.
pub(super) const RIGHT_PAD: u16 = 2;
/// Before the title of a question that needs care.
pub(super) const CARE_MARK: &str = "\u{25b2} ";
/// Between two keys of a [`put_keys`] line.
const KEYS_GAP: &str = "   ";

/// Fewest columns between a title and what is written beside it.
pub(super) const BESIDE_GAP: usize = 2;

/// A key and what it does.
pub type KeyHint<'a> = (&'a str, &'a str);

/// What a block says around its content, without colors or places.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Block<'a> {
    /// What the bar and the title mean, such as the severity of a problem;
    /// `None` for an ordinary block.
    pub role: Option<PluginRole>,
    /// The first row; empty for a block without a title.
    pub title: &'a str,
    /// Muted text at the right end of the title's row. It is never cut off:
    /// the title is.
    pub beside: &'a str,
    /// The last row; empty for a block without one.
    pub keys: &'a [KeyHint<'a>],
    /// Whether empty rows separate the title, the content, the keys and the
    /// block's edges.
    pub airy: bool,
}

impl Block<'_> {
    const fn has_head(&self) -> bool {
        !self.title.is_empty() || !self.beside.is_empty()
    }

    /// Rows above the content.
    fn rows_above(&self) -> u16 {
        let head = u16::from(self.has_head());
        head + u16::from(self.airy) * (1 + head)
    }

    /// Rows under the content.
    fn rows_below(&self) -> u16 {
        let keys = u16::from(!self.keys.is_empty());
        keys + u16::from(self.airy) * (1 + keys)
    }

    /// Rows a block needs besides its content.
    fn extra_rows(&self) -> u16 {
        self.rows_above() + self.rows_below()
    }

    /// Columns and rows of the block whose content is `text_width` columns
    /// and `rows` rows, wide enough for the title and the keys too.
    #[must_use]
    pub fn size(&self, text_width: usize, rows: usize) -> (u16, u16) {
        let around = head_width(self.title, self.beside).max(keys_width(self.keys));
        let cells = |n: usize| u16::try_from(n).unwrap_or(u16::MAX);
        let width = cells(text_width.max(around)).saturating_add(TEXT_AT + RIGHT_PAD);
        (width, cells(rows).saturating_add(self.extra_rows()))
    }

    /// The part of `area` for the content: without the bar, the title, the
    /// keys and the empty rows. Its height is 0 when there is no room.
    #[must_use]
    pub fn content(&self, area: Rect) -> Rect {
        Rect {
            row: area.row.saturating_add(self.rows_above()),
            col: area.col.saturating_add(TEXT_AT),
            width: area.width.saturating_sub(TEXT_AT + RIGHT_PAD),
            height: area.height.saturating_sub(self.extra_rows()),
        }
    }
}

/// Draws `block` over `area` and answers where its content goes, as
/// [`Block::content`] does.
pub fn draw_block(grid: &mut CellGrid, area: Rect, block: &Block, theme: &UiTheme) -> Rect {
    let bar = block.role.map(|role| theme.plugin_fg(role));
    fill_block(
        grid,
        area,
        bar.unwrap_or_else(|| theme.block_bar_fg()),
        theme,
    );
    let content = block.content(area);
    let end = area.row.saturating_add(area.height);
    let room = usize::from(content.width);
    let head = area.row.saturating_add(u16::from(block.airy));
    if block.has_head() && head < end {
        let texts = (block.title, block.beside);
        let fg = bar.unwrap_or(theme.float_fg);
        put_head(grid, (head, content.col), texts, room, fg, theme);
    }
    let keys = end.saturating_sub(1 + u16::from(block.airy));
    if !block.keys.is_empty() && keys >= content.row {
        put_keys(grid, (keys, content.col), block.keys, room, theme);
    }
    content
}

impl UiTheme {
    /// The color of the mark, title and bar of a question of `kind`; `None`
    /// for an ordinary one.
    #[must_use]
    pub const fn care_fg(&self, kind: DialogKind) -> Option<Color> {
        match kind {
            DialogKind::Plain => None,
            DialogKind::Caution => Some(self.plugin_fg(PluginRole::Warn)),
            DialogKind::Danger => Some(self.plugin_fg(PluginRole::Error)),
        }
    }
}

/// Fills `area` as an empty block whose bar is `bar`.
pub(super) fn fill_block(grid: &mut CellGrid, area: Rect, bar: Color, theme: &UiTheme) {
    for row in area.row..area.row.saturating_add(area.height) {
        fill_block_row(grid, row, area, bar, theme.block_bg(), theme);
    }
}

/// Colors the bar of the block drawn in `area`, for a box whose bar says more
/// than its title does.
pub fn tint_bar(grid: &mut CellGrid, area: Rect, bar: Color, theme: &UiTheme) {
    for row in area.row..area.row.saturating_add(area.height) {
        let bg = theme.block_bg();
        grid.set_cell(row, area.col, BAR, bar, bg, None, CellModifiers::NONE);
    }
}

/// Fills `row` of the block in `area` as the selected one: another
/// background, and the bar in the color of the keys. Without colors the row
/// is in reverse video. Answers the background for the row's text.
pub fn select_block_row(grid: &mut CellGrid, row: u16, area: Rect, theme: &UiTheme) -> Color {
    let bar = theme.float_border_fg;
    fill_block_row(grid, row, area, bar, theme.dialog_selected_bg, theme);
    theme.dialog_selected_bg
}

fn fill_block_row(
    grid: &mut CellGrid,
    row: u16,
    area: Rect,
    bar: Color,
    bg: Color,
    theme: &UiTheme,
) {
    let modifiers = if bg == theme.dialog_selected_bg {
        CellModifiers::MARKED
    } else {
        CellModifiers::NONE
    };
    for col in area.col..area.col.saturating_add(area.width) {
        grid.set_cell_with_char(row, col, ' ', theme.float_fg, bg, None, modifiers);
    }
    grid.set_cell(row, area.col, BAR, bar, bg, None, modifiers);
}

/// Columns of [`put_head`] with nothing cut off.
pub(super) fn head_width(title: &str, beside: &str) -> usize {
    let gap = if title.is_empty() || beside.is_empty() {
        0
    } else {
        BESIDE_GAP
    };
    width(title) + gap + width(beside)
}

/// Writes a title in `fg`, and the text beside it at the right end of `room`.
pub(super) fn put_head(
    grid: &mut CellGrid,
    (row, col): (u16, u16),
    (title, beside): (&str, &str),
    room: usize,
    fg: Color,
    theme: &UiTheme,
) {
    let bg = theme.block_bg();
    let beside_at = room.saturating_sub(width(beside));
    let title_room = if beside.is_empty() {
        room
    } else {
        beside_at.saturating_sub(BESIDE_GAP)
    };
    let title = [(title.to_owned(), fg, CellModifiers::BOLD)];
    put_spans(grid, row, col, &title, title_room, bg);
    let muted = theme.block_muted_fg();
    let beside = [(beside.to_owned(), muted, CellModifiers::NONE)];
    let at = col.saturating_add(u16::try_from(beside_at).unwrap_or(u16::MAX));
    put_spans(grid, row, at, &beside, room, bg);
}

/// Columns of [`put_keys`] with its words.
pub(super) fn keys_width(keys: &[KeyHint]) -> usize {
    let texts = keys.iter().map(|(key, does)| width(key) + 1 + width(does));
    texts.sum::<usize>() + keys.len().saturating_sub(1) * width(KEYS_GAP)
}

/// Writes what `keys` do (`Enter choose   Esc cancel`), or only the keys when
/// the words don't fit in `room` columns.
pub fn put_keys(
    grid: &mut CellGrid,
    (row, col): (u16, u16),
    keys: &[KeyHint],
    room: usize,
    theme: &UiTheme,
) {
    put_keys_on(grid, (row, col), keys, room, theme.block_bg(), theme);
}

/// [`put_keys`] on a box that has a background of its own, such as a card
/// of the chat.
pub fn put_keys_on(
    grid: &mut CellGrid,
    (row, col): (u16, u16),
    keys: &[KeyHint],
    room: usize,
    bg: Color,
    theme: &UiTheme,
) {
    let words = keys_width(keys) <= room;
    let muted = theme.block_muted_fg();
    let mut spans: Vec<Span> = Vec::new();
    for (index, (key, does)) in keys.iter().enumerate() {
        if index > 0 {
            let gap = if words { KEYS_GAP } else { " " };
            spans.push((gap.to_owned(), muted, CellModifiers::NONE));
        }
        spans.push(((*key).to_owned(), theme.dialog_key_fg, CellModifiers::BOLD));
        if words {
            spans.push((format!(" {does}"), muted, CellModifiers::NONE));
        }
    }
    put_spans(grid, row, col, &spans, room, bg);
}

impl CellGrid {
    /// Dims every cell drawn so far and hides the cursor, for a block that
    /// takes the keyboard and is drawn on top next.
    pub fn dim(&mut self) {
        for cell in &mut self.cells {
            cell.modifiers.remove(CellModifiers::BOLD);
            cell.modifiers.insert(CellModifiers::DIM);
        }
        self.set_cursor(None, CursorShape::Block);
    }
}

#[cfg(test)]
#[path = "block_tests.rs"]
mod tests;
