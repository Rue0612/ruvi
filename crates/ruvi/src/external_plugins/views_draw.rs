//! Rendering, soft-wrap reflow, legend layout, and small-viewport fallback for
//! [`super::views::PluginViews`].

use ruvi_core::layout::Rect;
use ruvi_protocols::plugin::{Span, Style, View, ViewKind};
use ruvi_tui::ui::responsive::{wrap_styled_spans, wrap_text};
use ruvi_tui::ui::{
    Block, BlockRow, CellGrid, CellModifiers, CellStyle, Color, PluginRole, UiTheme,
    card_block_row, draw_block, select_block_row,
};

#[path = "views_rows.rs"]
mod rows;
pub(super) use rows::{RowIndex, row_index};
#[path = "views_legend.rs"]
mod legend;
use legend::{draw_legend, layout_legend};
#[path = "views_layout.rs"]
mod layout;
pub(super) use layout::Layout;
#[path = "views_details.rs"]
pub(super) mod details;

use super::view_style::{card_span_cell, selected_span_cell, span_cell, style_color};
use super::views::field::{FIELD_ROWS, Field, lines_above};
use super::views::{RESERVED_BOTTOM_ROWS, can_stop};
use super::views::{cards, copy};
use crate::features::file_tree::display_width;

/// Full notice shown when the terminal is too small for the normal plugin view.
pub(super) const TOO_SMALL_NOTICE: &str = "Too small: Esc/q closes";
/// Compact fallback notice when the viewport cannot fit [`TOO_SMALL_NOTICE`].
const TOO_SMALL_SHORT: &str = "Esc/q closes";
/// Minimal fallback notice for tiny viewports.
const TOO_SMALL_TINY: &str = "Esc/q";
/// Fewest columns of a block that has room for [`TOO_SMALL_TINY`].
const TOO_SMALL_COLS: u16 = 9;

/// What [`draw_view`] shows of an open view.
#[derive(Clone, Copy)]
pub(super) struct Shown<'a> {
    pub(super) view: &'a View,
    /// Says which plugin it is from.
    pub(super) asker: &'a str,
    /// The text of the view's field.
    pub(super) field: Option<&'a Field>,
    pub(super) cursor: usize,
    /// The view's text to copy shows as selected.
    pub(super) copied: bool,
    pub(super) scroll: usize,
}

impl Shown<'_> {
    /// Whether the keys go to the field.
    fn in_field(&self) -> bool {
        self.field.is_some_and(Field::has_keys)
    }
}

type SpanStyle = (Style, Option<Style>);

fn wrap_line(line: &[Span], width: usize) -> Vec<Vec<(String, SpanStyle)>> {
    let borrowed: Vec<(&str, SpanStyle)> = line
        .iter()
        .map(|s| (s.text.as_str(), (s.style, s.bg)))
        .collect();
    wrap_styled_spans(&borrowed, width)
}

/// The display-row scroll offset that keeps an item spanning
/// `[item_start .. item_start + item_height)` visible in a window of `rows`.
pub(super) const fn scroll_for_span(
    stored: usize,
    item_start: usize,
    item_height: usize,
    total: usize,
    rows: usize,
) -> usize {
    if rows == 0 || total <= rows {
        return 0;
    }
    let max_scroll = total - rows;
    let mut scroll = if stored > max_scroll {
        max_scroll
    } else {
        stored
    };
    if item_start < scroll {
        scroll = item_start;
    } else if item_start + item_height > scroll + rows {
        if item_height >= rows {
            scroll = item_start;
        } else {
            scroll = item_start + item_height - rows;
        }
    }
    if scroll > max_scroll {
        max_scroll
    } else {
        scroll
    }
}

/// The first display row on screen, in a window of `rows` content rows: the
/// stored `scroll`, moved so the field with the keyboard (unless manually
/// scrolled away), or else the cursor line of a list, stays visible.
pub(super) fn shown_scroll(
    shown: Shown<'_>,
    index: &RowIndex,
    scroll: usize,
    rows: usize,
) -> usize {
    let total = index.total();
    let pin = if shown.in_field() {
        let scrolled_away = shown.field.is_some_and(Field::is_scrolled_away);
        (!scrolled_away).then(|| index.field()).flatten()
    } else {
        can_stop(shown.view, shown.cursor)
            .then(|| cards::chosen_rows(shown.view, index, shown.cursor))
    };
    match pin {
        Some(card) if !shown.view.cards.is_empty() => {
            cards::scroll_for_card(scroll, card, total, rows)
        }
        Some((start, height)) => scroll_for_span(scroll, start, height, total, rows),
        None => scroll.min(total.saturating_sub(rows)),
    }
}

/// Draws a view in the parts of `layout`: its title and the plugin it is
/// from, the wrapped lines with the field, and the keys.
pub(super) fn draw_view(
    shown: Shown<'_>,
    index: &RowIndex,
    layout: &Layout,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let view = shown.view;
    // A panel stands beside the text, which stays readable.
    if view.kind == ViewKind::Float {
        grid.dim(theme);
    }
    let title = layout::title(view);
    let block = Block {
        title: &title,
        beside: if layout.asker.is_none() {
            shown.asker
        } else {
            ""
        },
        airy: layout.airy,
        ..Block::default()
    };
    draw_block(grid, layout.area, &block, theme);
    if let Some(row) = layout.asker {
        let muted = theme.plugin_fg(PluginRole::Muted);
        let at = (row, layout.text.col);
        put_text(grid, at, layout.cols(), shown.asker, muted, theme);
    }

    let scroll = shown_scroll(shown, index, shown.scroll, layout.rows());
    draw_content(shown, index, scroll, layout, grid, theme);
    draw_field(shown, index, scroll, layout, grid, theme);
    details::draw(shown, layout, grid, theme);
    let place = place(shown, index, scroll, layout.rows());
    let legend = layout_legend(view, shown.in_field(), layout.cols(), layout.key_rows);
    draw_legend(&legend, place.as_deref(), layout, grid, theme);
}

/// Which part of a list, or of a long text, is on the screen (`1–10 of 24`).
/// `None` when all of it is.
fn place(shown: Shown<'_>, index: &RowIndex, scroll: usize, rows: usize) -> Option<String> {
    let total = index.total();
    if total <= rows {
        return None;
    }
    let end = scroll + rows;
    let view = shown.view;
    let chosen = cards::chosen_rows(view, index, shown.cursor);
    if !view.list || (!view.cards.is_empty() && chosen.1 > rows) {
        return Some(format!("{}\u{2013}{end} of {total}", scroll + 1));
    }
    let (from, to) = (index.line_at(scroll), index.line_at(end - 1));
    let choices = |lines: std::ops::Range<usize>| lines.filter(|&l| can_stop(view, l)).count();
    let (before, seen) = (choices(0..from), choices(from..to + 1));
    let all = before + seen + choices(to + 1..view.lines.len());
    (seen > 0 && seen < all).then(|| format!("{}\u{2013}{} of {all}", before + 1, before + seen))
}

/// Writes `text` at `(row, col)`, in at most `cols` columns of a block.
fn put_text(
    grid: &mut CellGrid,
    (row, col): (u16, u16),
    cols: usize,
    text: &str,
    fg: Color,
    theme: &UiTheme,
) {
    let bg = theme.block_bg();
    let _ = grid.write_text(
        row,
        col,
        cols,
        text,
        CellStyle::new(fg, bg, CellModifiers::NONE),
    );
}

/// Draws the rows of the view's field that are on the screen.
fn draw_field(
    shown: Shown<'_>,
    index: &RowIndex,
    scroll: usize,
    layout: &Layout,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let Some(((state, field), (start, _))) = shown
        .field
        .zip(shown.view.field.as_ref())
        .zip(index.field())
    else {
        return;
    };
    for row in 0..FIELD_ROWS {
        let painted = (start + row).checked_sub(scroll);
        if let Some(screen_row) = painted.and_then(|below| layout.row_of(below)) {
            let at = (screen_row, layout.text.col);
            state.draw_row(field, row, at, layout.cols(), grid, theme);
        }
    }
}

fn draw_content(
    shown: Shown<'_>,
    index: &RowIndex,
    scroll: usize,
    layout: &Layout,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let Shown { view, cursor, .. } = shown;
    let end = scroll + layout.rows();

    for (line_idx, line) in view.lines.iter().enumerate().skip(index.line_at(scroll)) {
        let line_start = index.span(line_idx).0;
        if line_start >= end {
            break;
        }
        let card = view.card_at(line_idx);
        let is_selected = !shown.in_field()
            && can_stop(view, cursor)
            && card.map_or(line_idx, |card| card.first) == cursor;
        let look = match (copy::is_text(view, line_idx), shown.copied) {
            (true, true) => Look::Copied,
            (true, false) => Look::Copyable,
            _ if card.is_some() => Look::Card,
            _ if is_selected => Look::Selected,
            _ => Look::Plain,
        };
        for (sub_idx, segments) in wrap_line(line, layout.cols()).into_iter().enumerate() {
            let painted = (line_start + sub_idx).checked_sub(scroll);
            let Some(row) = painted.and_then(|below| layout.row_of(below)) else {
                continue;
            };
            let row_look = if let Some(card) = card {
                let state = (is_selected, card.waits);
                card_block_row(grid, row, layout.area, state, theme)
            } else if is_selected {
                select_block_row(grid, row, layout.area, theme)
            } else {
                BlockRow::plain(theme.block_bg())
            };
            let mut off = 0;
            for (text, (style, span_bg)) in segments {
                let span = Span {
                    text,
                    style,
                    bg: span_bg,
                };
                let at = (row, layout.text.col);
                off = put_span(grid, at, off, layout.cols(), &span, row_look, look, theme);
            }
        }
    }
}

/// Draws a compact fallback notice when the viewport is smaller than the
/// minimum view size so keyboard focus is never invisible.
pub(super) fn draw_too_small(view: &View, grid: &mut CellGrid, theme: &UiTheme) {
    let (cols, rows) = (grid.width(), grid.height());
    if cols == 0 || rows == 0 {
        return;
    }
    let title = layout::title(view);
    let block = Block {
        title: &title,
        ..Block::default()
    };
    let (_, needed) = block.size(0, 1);
    if rows < needed || cols < TOO_SMALL_COLS {
        let room = usize::from(cols);
        let notice = [TOO_SMALL_NOTICE, TOO_SMALL_SHORT]
            .into_iter()
            .find(|notice| display_width(notice) <= room)
            .unwrap_or(TOO_SMALL_TINY);
        fill_row(grid, 0, 0, room, theme.block_bg(), theme);
        put_text(grid, (0, 0), room, notice, theme.more_msg_fg, theme);
        return;
    }

    let usable = if rows >= RESERVED_BOTTOM_ROWS + needed {
        rows - RESERVED_BOTTOM_ROWS
    } else {
        rows
    };
    let all = Rect {
        row: 0,
        col: 0,
        width: cols,
        height: usable,
    };
    let room = block.content(all);
    let wrapped = [TOO_SMALL_NOTICE, TOO_SMALL_SHORT, TOO_SMALL_TINY]
        .map(|notice| wrap_text(notice, usize::from(room.width)))
        .into_iter()
        .find(|lines| lines.len() <= usize::from(room.height))
        .unwrap_or_default();
    let widest = wrapped.iter().map(|line| display_width(line)).max();
    let (width, height) = block.size(widest.unwrap_or(0), wrapped.len());
    let (width, height) = (width.min(cols), height.min(usable));
    let area = Rect {
        row: (usable - height) / 2,
        col: (cols - width) / 2,
        width,
        height,
    };
    let text = draw_block(grid, area, &block, theme);
    for (row, line) in (text.row..).zip(&wrapped) {
        let at = (row, text.col);
        put_text(
            grid,
            at,
            usize::from(text.width),
            line,
            theme.more_msg_fg,
            theme,
        );
    }
}

pub(super) fn fill_row(
    grid: &mut CellGrid,
    row: u16,
    base_col: u16,
    cols: usize,
    bg: Color,
    theme: &UiTheme,
) {
    if row >= grid.height() {
        return;
    }
    let width = grid.width();
    for off in 0..cols {
        let col = base_col.saturating_add(u16::try_from(off).unwrap_or(u16::MAX));
        if col >= width {
            break;
        }
        grid.set_cell_with_char(row, col, ' ', theme.float_fg, bg, None, CellModifiers::NONE);
    }
}

/// How the text of a line is drawn.
#[derive(Clone, Copy)]
enum Look {
    /// In the plugin's styles.
    Plain,
    /// The same, on the cursor's line.
    Selected,
    /// In the plugin's styles on a card. The cursor's can be long, so only its
    /// titles are bold.
    Card,
    /// The text to copy: always in Ruvi's own style, so that the plugin can't
    /// hide what the user copies.
    Copyable,
    /// The text to copy, just copied.
    Copied,
}

#[expect(
    clippy::too_many_arguments,
    reason = "thin wrapper forwarding grid coordinates, span, selection state, and theme"
)]
fn put_span(
    grid: &mut CellGrid,
    (row, col): (u16, u16),
    off: usize,
    max_cols: usize,
    span: &Span,
    row_look: BlockRow,
    look: Look,
    theme: &UiTheme,
) -> usize {
    let bg = row_look.bg;
    let (fg, bg, modifiers) = match look {
        Look::Plain => span_cell(span, bg, theme, style_color),
        Look::Selected => selected_span_cell(span, row_look, CellModifiers::BOLD, theme),
        Look::Card => card_span_cell(span, row_look, theme),
        Look::Copyable => (
            row_look.fg(style_color(Style::Accent, theme)),
            bg,
            row_look.weight(CellModifiers::NONE),
        ),
        Look::Copied => (theme.float_fg, theme.visual_bg, CellModifiers::MARKED),
    };
    let start = col.saturating_add(u16::try_from(off).unwrap_or(u16::MAX));
    off + grid.write_text(
        row,
        start,
        max_cols.saturating_sub(off),
        &span.text,
        CellStyle::new(fg, bg, modifiers),
    )
}
