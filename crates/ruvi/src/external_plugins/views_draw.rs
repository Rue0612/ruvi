//! Rendering, soft-wrap reflow, legend layout, and small-viewport fallback for
//! [`super::views::PluginViews`].

use ruvi_protocols::plugin::{Span, Style, View};
use ruvi_tui::ui::responsive::{wrap_styled_spans, wrap_text, wrapped_styled_row_count};
use ruvi_tui::ui::{
    CellGrid, CellModifiers, Color, SELECTION_MARKER_WIDTH, UiTheme, draw_rounded_box,
    draw_selection_marker,
};

use super::view_style::{selected_span_cell, span_cell, style_color};
use super::views::{CLOSE_DESC, CLOSE_KEY, LEGEND_GAP, RESERVED_BOTTOM_ROWS, Rect, TEXT_PADDING};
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

/// Packs legend entries (`view.keys` plus `q close`) into rows that fit within
/// `inner_cols`, capped to leave at least one content row while prioritizing
/// `q close` when vertical space is tight.
pub(super) fn layout_legend(
    view: &View,
    inner_cols: usize,
    inner_rows: usize,
) -> Vec<Vec<(&str, &str)>> {
    let budget = inner_cols.saturating_sub(2 * TEXT_PADDING).max(1);
    let gap_w = LEGEND_GAP.len();
    let entries = view
        .keys
        .iter()
        .map(|k| (k.key.as_str(), k.desc.as_str()))
        .chain(std::iter::once((CLOSE_KEY, CLOSE_DESC)));

    let mut rows: Vec<Vec<(&str, &str)>> = Vec::new();
    let mut current: Vec<(&str, &str)> = Vec::new();
    let mut current_w = 0usize;

    for (key, desc) in entries {
        let entry_w = display_width(key) + 1 + display_width(desc);
        let needed = if current.is_empty() {
            entry_w
        } else {
            gap_w + entry_w
        };
        if !current.is_empty() && current_w.saturating_add(needed) > budget {
            rows.push(std::mem::take(&mut current));
            current_w = 0;
        }
        current_w = current_w.saturating_add(if current.is_empty() {
            entry_w
        } else {
            gap_w + entry_w
        });
        current.push((key, desc));
    }
    if !current.is_empty() {
        rows.push(current);
    }

    let max_legend_rows = inner_rows.saturating_sub(1).max(1);
    if rows.len() > max_legend_rows {
        let close_row = rows.pop().unwrap_or_else(|| vec![(CLOSE_KEY, CLOSE_DESC)]);
        rows.truncate(max_legend_rows.saturating_sub(1));
        rows.push(close_row);
    }
    rows
}

/// Number of inner rows available for content above the wrapped key legend.
pub(super) fn content_rows(view: &View, rect: Rect) -> usize {
    let inner_cols = usize::from(rect.width.saturating_sub(2));
    let inner_rows = usize::from(rect.height.saturating_sub(2));
    let legend_count = layout_legend(view, inner_cols, inner_rows).len();
    inner_rows.saturating_sub(legend_count).max(1)
}

type SpanStyle = (Style, Option<Style>);

fn line_wrapped_count(line: &[Span], width: usize) -> usize {
    let borrowed: Vec<(&str, SpanStyle)> = line
        .iter()
        .map(|s| (s.text.as_str(), (s.style, s.bg)))
        .collect();
    wrapped_styled_row_count(&borrowed, width)
}

fn wrap_line(line: &[Span], width: usize) -> Vec<Vec<(String, SpanStyle)>> {
    let borrowed: Vec<(&str, SpanStyle)> = line
        .iter()
        .map(|s| (s.text.as_str(), (s.style, s.bg)))
        .collect();
    wrap_styled_spans(&borrowed, width)
}

/// Returns `(cursor_start_row, cursor_height, total_display_rows)` for `lines`
/// wrapped at `width`.
pub(super) fn wrapped_metrics(
    lines: &[Vec<Span>],
    cursor: usize,
    width: usize,
) -> (usize, usize, usize) {
    let mut total = 0usize;
    let mut cursor_start = 0usize;
    let mut cursor_height = 1usize;
    for (idx, line) in lines.iter().enumerate() {
        let count = line_wrapped_count(line, width);
        if idx == cursor {
            cursor_start = total;
            cursor_height = count;
        }
        total = total.saturating_add(count);
    }
    (cursor_start, cursor_height, total)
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

/// Draws a full plugin view inside `rect` with soft-wrapped content, selection
/// markers for list views, and a multi-row key legend.
pub(super) fn draw_view(
    view: &View,
    cursor: usize,
    scroll: usize,
    rect: Rect,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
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
    let legend = layout_legend(view, inner_cols, inner_rows);
    let rows = inner_rows.saturating_sub(legend.len());
    let width = text_width(inner_cols, view.list);

    let (item_start, item_height, total_rows) = wrapped_metrics(&view.lines, cursor, width);
    let display_scroll = if view.list {
        scroll_for_span(scroll, item_start, item_height, total_rows, rows)
    } else {
        scroll.min(total_rows.saturating_sub(rows))
    };

    draw_content(view, cursor, display_scroll, rect, rows, width, grid, theme);
    draw_legend(&legend, rect, base_col, inner_cols, grid, theme);
}

#[expect(
    clippy::too_many_arguments,
    reason = "content painter receives view layout geometry, scroll state, and render target"
)]
fn draw_content(
    view: &View,
    cursor: usize,
    display_scroll: usize,
    rect: Rect,
    rows: usize,
    width: usize,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let inner_cols = usize::from(rect.width.saturating_sub(2));
    let base_col = rect.left + 1;
    let mut display_row = 0usize;
    let mut painted = 0usize;

    for (line_idx, line) in view.lines.iter().enumerate() {
        if painted >= rows {
            break;
        }
        let count = line_wrapped_count(line, width);
        if display_row.saturating_add(count) <= display_scroll {
            display_row = display_row.saturating_add(count);
            continue;
        }
        let wrapped = wrap_line(line, width);
        let is_selected = view.list && line_idx == cursor;
        let row_bg = if is_selected {
            theme.cursorline_bg
        } else {
            theme.float_bg
        };

        for (sub_idx, segments) in wrapped.into_iter().enumerate() {
            let abs_row = display_row + sub_idx;
            if abs_row < display_scroll {
                continue;
            }
            if painted >= rows {
                break;
            }
            let screen_row = rect.top + 1 + u16::try_from(painted).unwrap_or(0);
            fill_row(grid, screen_row, base_col, inner_cols, row_bg, theme);
            let mut off = TEXT_PADDING;
            if view.list {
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
                    is_selected,
                    theme,
                );
            }
            painted += 1;
        }
        display_row = display_row.saturating_add(count);
    }
}

fn draw_legend(
    legend: &[Vec<(&str, &str)>],
    rect: Rect,
    base_col: u16,
    inner_cols: usize,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let legend_count = u16::try_from(legend.len()).unwrap_or(0);
    let legend_top = rect.top + rect.height - 1 - legend_count;
    let limit = inner_cols.saturating_sub(TEXT_PADDING);
    let key_fg = style_color(Style::Key, theme);
    let muted_fg = style_color(Style::Muted, theme);

    for (i, row_entries) in legend.iter().enumerate() {
        let legend_row = legend_top + u16::try_from(i).unwrap_or(0);
        fill_row(
            grid,
            legend_row,
            base_col,
            inner_cols,
            theme.float_bg,
            theme,
        );
        let mut off = TEXT_PADDING;
        for (idx, &(key, desc)) in row_entries.iter().enumerate() {
            if idx > 0 {
                off = write_sanitized_graphemes(
                    grid,
                    legend_row,
                    base_col,
                    off,
                    limit,
                    LEGEND_GAP,
                    muted_fg,
                    theme.float_bg,
                    CellModifiers::NONE,
                );
            }
            off = write_sanitized_graphemes(
                grid,
                legend_row,
                base_col,
                off,
                limit,
                key,
                key_fg,
                theme.float_bg,
                CellModifiers::BOLD,
            );
            let desc_text = format!(" {desc}");
            off = write_sanitized_graphemes(
                grid,
                legend_row,
                base_col,
                off,
                limit,
                &desc_text,
                muted_fg,
                theme.float_bg,
                CellModifiers::NONE,
            );
            if off >= limit {
                break;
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

fn fill_row(grid: &mut CellGrid, row: u16, base_col: u16, cols: usize, bg: Color, theme: &UiTheme) {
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
    selected: bool,
    theme: &UiTheme,
) -> usize {
    let (fg, bg, modifiers) = if selected {
        selected_span_cell(span, bg, theme)
    } else {
        span_cell(span, bg, theme, style_color)
    };
    write_sanitized_graphemes(
        grid, row, base_col, off, max_cols, &span.text, fg, bg, modifiers,
    )
}
