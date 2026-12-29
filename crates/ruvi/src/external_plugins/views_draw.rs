//! Rendering, soft-wrap reflow, legend layout, and small-viewport fallback for
//! [`super::views::PluginViews`].

use ruvi_protocols::plugin::{Span, Style, View};
use ruvi_tui::ui::responsive::{wrap_styled_spans, wrap_text};
use ruvi_tui::ui::{
    CellGrid, CellModifiers, Color, SELECTION_MARKER_WIDTH, UiTheme, draw_rounded_box,
    draw_selection_marker,
};

#[path = "views_rows.rs"]
mod rows;
pub(super) use rows::{RowIndex, row_index};
#[path = "views_legend.rs"]
mod legend;
pub(in crate::external_plugins) use legend::legend_rows;
use legend::{draw_legend, layout_legend};

use super::view_style::{selected_span_cell, span_cell, style_color};
use super::views::copy;
use super::views::field::{FIELD_ROWS, Field, is_choice, line_width, lines_above};
use super::views::{RESERVED_BOTTOM_ROWS, Rect, TEXT_PADDING, can_stop};
use crate::features::file_tree::{display_width, write_sanitized_graphemes};

/// Full notice shown when the terminal is too small for the normal plugin view.
pub(super) const TOO_SMALL_NOTICE: &str = "Too small: Esc/q closes";
/// Compact fallback notice when the viewport cannot fit [`TOO_SMALL_NOTICE`].
const TOO_SMALL_SHORT: &str = "Esc/q closes";
/// Minimal fallback notice for tiny viewports.
const TOO_SMALL_TINY: &str = "Esc/q";

/// Available text columns inside a view border, excluding padding and (for
/// `list` views) the leading selection marker gutter.
pub(super) fn text_width(inner_cols: usize, is_list: bool) -> usize {
    let gutter = if is_list { SELECTION_MARKER_WIDTH } else { 0 };
    inner_cols.saturating_sub(2 * TEXT_PADDING + gutter).max(1)
}

/// What [`draw_view`] shows of an open view.
#[derive(Clone, Copy)]
pub(super) struct Shown<'a> {
    pub(super) view: &'a View,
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

/// Number of inner rows available for content above the wrapped key legend.
pub(super) fn content_rows(view: &View, rect: Rect) -> usize {
    let inner_cols = usize::from(rect.width.saturating_sub(2));
    let inner_rows = usize::from(rect.height.saturating_sub(2));
    inner_rows
        .saturating_sub(legend_rows(view, inner_cols, inner_rows))
        .max(1)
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
/// stored `scroll`, moved so the field with the keyboard, or else the cursor
/// line of a list, stays visible.
pub(super) fn shown_scroll(
    shown: Shown<'_>,
    index: &RowIndex,
    scroll: usize,
    rows: usize,
) -> usize {
    let total = index.total();
    let in_field = index.field().filter(|_| shown.in_field());
    let on_cursor = || can_stop(shown.view, shown.cursor).then(|| index.span(shown.cursor));
    match in_field.or_else(on_cursor) {
        Some((start, height)) => scroll_for_span(scroll, start, height, total, rows),
        None => scroll.min(total.saturating_sub(rows)),
    }
}

/// Draws a full plugin view inside `rect` with soft-wrapped content, selection
/// markers for list views, and a multi-row key legend.
pub(super) fn draw_view(
    shown: Shown<'_>,
    cache: &mut Option<RowIndex>,
    rect: Rect,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let Shown { view, scroll, .. } = shown;
    draw_rounded_box(
        grid,
        rect.top,
        rect.left,
        rect.width,
        rect.height,
        view.title.as_deref(),
        theme.float_border_fg,
        theme.float_bg,
    );
    let inner_cols = usize::from(rect.width.saturating_sub(2));
    let inner_rows = usize::from(rect.height.saturating_sub(2));
    let base_col = rect.left + 1;
    let legend = layout_legend(view, shown.in_field(), inner_cols, inner_rows);
    let rows = inner_rows.saturating_sub(legend_rows(view, inner_cols, inner_rows));

    let index = row_index(cache, view, inner_cols);
    let display_scroll = shown_scroll(shown, index, scroll, rows);

    draw_content(shown, index, display_scroll, rect, rows, grid, theme);
    draw_field(shown, index, display_scroll, rect, rows, grid, theme);
    draw_legend(&legend, rect, base_col, inner_cols, grid, theme);
}

/// Draws the rows of the view's field that are on the screen.
fn draw_field(
    shown: Shown<'_>,
    index: &RowIndex,
    display_scroll: usize,
    rect: Rect,
    rows: usize,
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
    let inner_cols = usize::from(rect.width.saturating_sub(2));
    for row in 0..FIELD_ROWS {
        let Some(painted) = (start + row).checked_sub(display_scroll) else {
            continue;
        };
        if painted < rows {
            let screen_row = rect.top + 1 + u16::try_from(painted).unwrap_or(0);
            let at = (screen_row, rect.left + 1);
            state.draw_row(field, row, at, inner_cols, grid, theme);
        }
    }
}

fn draw_content(
    shown: Shown<'_>,
    index: &RowIndex,
    display_scroll: usize,
    rect: Rect,
    rows: usize,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let inner_cols = usize::from(rect.width.saturating_sub(2));
    let base_col = rect.left + 1;
    let Shown { view, cursor, .. } = shown;
    let first = index.line_at(display_scroll);
    let end = display_scroll + rows;

    for (line_idx, line) in view.lines.iter().enumerate().skip(first) {
        let line_start = index.span(line_idx).0;
        if line_start >= end {
            break;
        }
        let wrapped = wrap_line(line, line_width(view, line_idx, inner_cols));
        let is_list = is_choice(view, line_idx);
        let is_selected = line_idx == cursor && !shown.in_field() && can_stop(view, line_idx);
        let look = match (copy::is_text(view, line_idx), shown.copied) {
            (true, true) => Look::Copied,
            (true, false) => Look::Copyable,
            _ if is_selected => Look::Selected,
            _ => Look::Plain,
        };
        let row_bg = if is_selected {
            theme.cursorline_bg
        } else {
            theme.float_bg
        };

        for (sub_idx, segments) in wrapped.into_iter().enumerate() {
            let abs_row = line_start + sub_idx;
            if abs_row < display_scroll {
                continue;
            }
            if abs_row >= end {
                break;
            }
            let painted = abs_row - display_scroll;
            let screen_row = rect.top + 1 + u16::try_from(painted).unwrap_or(0);
            fill_row(grid, screen_row, base_col, inner_cols, row_bg, theme);
            let mut off = TEXT_PADDING;
            if is_list {
                let marker_col = base_col.saturating_add(u16::try_from(off).unwrap_or(0));
                let marker_budget = inner_cols.saturating_sub(off);
                off += draw_selection_marker(
                    grid,
                    screen_row,
                    marker_col,
                    marker_budget,
                    is_selected && sub_idx == 0,
                    row_bg,
                    theme,
                );
            }
            let write_limit = inner_cols.saturating_sub(TEXT_PADDING).max(off);
            for (text, (style, bg)) in segments {
                let span = Span { text, style, bg };
                off = put_span(
                    grid,
                    screen_row,
                    base_col,
                    off,
                    write_limit,
                    &span,
                    row_bg,
                    look,
                    theme,
                );
            }
        }
    }
}

/// Draws a compact fallback notice when the viewport is smaller than the
/// minimum view size so keyboard focus is never invisible.
pub(super) fn draw_too_small(title: Option<&str>, grid: &mut CellGrid, theme: &UiTheme) {
    let (cols, rows) = (grid.width(), grid.height());
    if cols == 0 || rows == 0 {
        return;
    }
    let cols_usize = usize::from(cols);
    if rows < 3 || cols < 4 {
        let notice = if cols_usize >= display_width(TOO_SMALL_NOTICE) {
            TOO_SMALL_NOTICE
        } else if cols_usize >= display_width(TOO_SMALL_SHORT) {
            TOO_SMALL_SHORT
        } else {
            TOO_SMALL_TINY
        };
        fill_row(grid, 0, 0, cols_usize, theme.float_bg, theme);
        write_sanitized_graphemes(
            grid,
            0,
            0,
            0,
            cols_usize,
            notice,
            theme.more_msg_fg,
            theme.float_bg,
            CellModifiers::BOLD,
        );
        return;
    }

    let usable = if rows > RESERVED_BOTTOM_ROWS && rows - RESERVED_BOTTOM_ROWS >= 3 {
        rows - RESERVED_BOTTOM_ROWS
    } else {
        rows
    };
    let max_inner_rows = usize::from(usable - 2);
    let inner_cols = cols_usize.saturating_sub(2);
    let pad = usize::from(inner_cols >= 4);
    let text_w = inner_cols.saturating_sub(2 * pad).max(1);

    let wrapped = [TOO_SMALL_NOTICE, TOO_SMALL_SHORT, TOO_SMALL_TINY]
        .into_iter()
        .map(|msg| wrap_text(msg, text_w))
        .find(|lines| lines.len() <= max_inner_rows)
        .unwrap_or_else(|| wrap_text(TOO_SMALL_TINY, text_w));

    let shown_rows = wrapped.len().min(max_inner_rows).max(1);
    let max_line_w = wrapped
        .iter()
        .take(shown_rows)
        .map(|l| display_width(l))
        .max()
        .unwrap_or(1);
    let title_w = title.map_or(0, |t| display_width(t) + 2);
    let box_w = u16::try_from(max_line_w.max(title_w) + 2 + 2 * pad)
        .unwrap_or(cols)
        .min(cols)
        .max(4);
    let box_h = u16::try_from(shown_rows + 2).unwrap_or(usable).min(usable);
    let left = (cols - box_w) / 2;
    let top = (usable - box_h) / 2;

    draw_rounded_box(
        grid,
        top,
        left,
        box_w,
        box_h,
        title,
        theme.float_border_fg,
        theme.float_bg,
    );
    let box_inner = usize::from(box_w.saturating_sub(2));
    let base_col = left + 1;
    let limit = box_inner.saturating_sub(pad).max(pad);
    for (idx, line) in wrapped.iter().take(shown_rows).enumerate() {
        let row = top + 1 + u16::try_from(idx).unwrap_or(0);
        fill_row(grid, row, base_col, box_inner, theme.float_bg, theme);
        write_sanitized_graphemes(
            grid,
            row,
            base_col,
            pad,
            limit,
            line,
            theme.more_msg_fg,
            theme.float_bg,
            CellModifiers::BOLD,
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
    row: u16,
    base_col: u16,
    off: usize,
    max_cols: usize,
    span: &Span,
    bg: Color,
    look: Look,
    theme: &UiTheme,
) -> usize {
    let (fg, bg, modifiers) = match look {
        Look::Plain => span_cell(span, bg, theme, style_color),
        Look::Selected => selected_span_cell(span, bg, theme),
        Look::Copyable => (style_color(Style::Accent, theme), bg, CellModifiers::NONE),
        Look::Copied => (theme.float_fg, theme.visual_bg, CellModifiers::MARKED),
    };
    write_sanitized_graphemes(
        grid, row, base_col, off, max_cols, &span.text, fg, bg, modifiers,
    )
}
