//! Viewport renderer, theme palette, and rounded floating box primitives.

use std::borrow::Cow;

use ropey::RopeSlice;
use ruvi_core::coords::VisualRow;
use ruvi_core::editor::{RenderSnapshot, WindowOptions};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::ui::grid::{CellGrid, CellModifiers, Color, CursorShape};
use crate::ui::sanitize::{sanitize_char, sanitize_grapheme, sanitize_text};

/// Color palette used by [`render_snapshot_to_grid`] and UI chrome primitives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiTheme {
    /// Normal buffer text foreground color.
    pub fg: Color,
    /// Normal buffer background color (`Color::Reset` preserves terminal transparency).
    pub bg: Color,
    /// Background color for the active visual cursor line.
    pub cursorline_bg: Color,
    /// Foreground color for inactive line numbers in the gutter.
    pub gutter_fg: Color,
    /// Foreground color for the active cursor line number in the gutter.
    pub gutter_active_fg: Color,
    /// Foreground color for signcolumn glyphs.
    pub sign_fg: Color,
    /// Statusline text foreground color.
    pub statusline_fg: Color,
    /// Statusline bar background color.
    pub statusline_bg: Color,
    /// Statusline mode badge foreground color.
    pub statusline_mode_fg: Color,
    /// Statusline mode badge background color.
    pub statusline_mode_bg: Color,
    /// Command-line and message row foreground color.
    pub cmdline_fg: Color,
    /// Command-line and message row background color.
    pub cmdline_bg: Color,
    /// Floating window border color.
    pub float_border_fg: Color,
    /// Floating window title color.
    pub float_title_fg: Color,
    /// Floating window interior text foreground color.
    pub float_fg: Color,
    /// Floating window interior background color.
    pub float_bg: Color,
    /// Foreground color for visible `listchars` whitespace glyphs (`» `, `·`, `␣`).
    pub whitespace_fg: Color,
    /// Foreground color for post-EOF `~` filler lines.
    pub tilde_fg: Color,
    /// Diagnostic warning undercurl color.
    pub undercurl_warn: Color,
    /// Diagnostic error undercurl color.
    pub undercurl_error: Color,
    /// Diagnostic info undercurl color.
    pub undercurl_info: Color,
    /// Diagnostic hint undercurl color.
    pub undercurl_hint: Color,
}

impl UiTheme {
    /// Returns the built-in Catppuccin Mocha theme with transparent (`Color::Reset`) background.
    #[must_use]
    pub const fn catppuccin_mocha_transparent() -> Self {
        Self {
            fg: Color::Rgb(205, 214, 244),                 // Text #CDD6F4
            bg: Color::Reset,                              // Transparent terminal bg
            cursorline_bg: Color::Rgb(49, 50, 68),         // Surface0 #313244
            gutter_fg: Color::Rgb(108, 112, 134),          // Overlay0 #6C7086
            gutter_active_fg: Color::Rgb(180, 190, 254),   // Lavender #B4BEFE
            sign_fg: Color::Rgb(127, 132, 156),            // Overlay1 #7F849C
            statusline_fg: Color::Rgb(205, 214, 244),      // Text #CDD6F4
            statusline_bg: Color::Rgb(24, 24, 37),         // Mantle #181825
            statusline_mode_fg: Color::Rgb(17, 17, 27),    // Crust #11111B
            statusline_mode_bg: Color::Rgb(137, 180, 250), // Blue #89B4FA
            cmdline_fg: Color::Rgb(205, 214, 244),         // Text #CDD6F4
            cmdline_bg: Color::Reset,                      // Transparent terminal bg
            float_border_fg: Color::Rgb(137, 180, 250),    // Blue #89B4FA
            float_title_fg: Color::Rgb(180, 190, 254),     // Lavender #B4BEFE
            float_fg: Color::Rgb(205, 214, 244),           // Text #CDD6F4
            float_bg: Color::Rgb(24, 24, 37),              // Mantle #181825
            whitespace_fg: Color::Rgb(88, 91, 112),        // Surface2 #585B70
            tilde_fg: Color::Rgb(69, 71, 90),              // Surface1 #45475A
            undercurl_warn: Color::Rgb(249, 226, 175),     // Yellow #F9E2AF
            undercurl_error: Color::Rgb(243, 139, 168),    // Red #F38BA8
            undercurl_info: Color::Rgb(137, 220, 235),     // Sky #89DCEB
            undercurl_hint: Color::Rgb(148, 226, 213),     // Teal #94E2D5
        }
    }
}

impl Default for UiTheme {
    fn default() -> Self {
        Self::catppuccin_mocha_transparent()
    }
}

/// Computes the gutter column width (`signcolumn` + line numbers) for `line_count` and `options`.
#[must_use]
pub fn gutter_width(line_count: usize, options: &WindowOptions) -> u16 {
    let sign_cols: u16 = if options.signcolumn { 2 } else { 0 };
    let num_cols: u16 = if options.number || options.relativenumber {
        let digits = u16::try_from(line_count.max(1).ilog10() + 1).unwrap_or(6);
        digits.max(3) + 1
    } else {
        0
    };
    sign_cols.saturating_add(num_cols)
}

/// Computes the editable text viewport `(cols, rows)` inside a terminal of `(term_cols, term_rows)`.
///
/// Matches the layout used by [`render_snapshot_to_grid`] so callers can synchronize
/// `EditorState::set_viewport` with rendering.
#[must_use]
pub fn viewport_text_size(
    term_cols: u16,
    term_rows: u16,
    line_count: usize,
    options: &WindowOptions,
) -> (u16, u16) {
    if term_cols == 0 || term_rows == 0 {
        return (0, 0);
    }

    let gutter = gutter_width(line_count, options).min(term_cols.saturating_sub(1));
    let text_cols = term_cols.saturating_sub(gutter).max(1);
    let reserved_bottom: u16 = if term_rows >= 3 {
        2
    } else if term_rows == 2 {
        1
    } else {
        0
    };
    let text_rows = term_rows.saturating_sub(reserved_bottom).max(1);
    (text_cols, text_rows)
}

/// Draws a rounded-corner border box (`╭ ─ ╮ │ ╰ ╯`) and clears its interior to `bg`.
///
/// Any unsafe control characters in `title` are stripped by the sanitizer. Out-of-bounds
/// coordinates are clipped safely to `grid` dimensions.
#[allow(clippy::too_many_arguments)]
pub fn draw_rounded_box(
    grid: &mut CellGrid,
    row: u16,
    col: u16,
    width: u16,
    height: u16,
    title: Option<&str>,
    border_fg: Color,
    bg: Color,
) {
    if width < 2 || height < 2 || row >= grid.height() || col >= grid.width() {
        return;
    }

    let right = col.saturating_add(width - 1);
    let bottom = row.saturating_add(height - 1);

    // Clear interior
    for r in (row + 1)..bottom {
        if r >= grid.height() {
            break;
        }
        for c in (col + 1)..right {
            if c >= grid.width() {
                break;
            }
            grid.set_cell_with_char(r, c, ' ', border_fg, bg, None, CellModifiers::NONE);
        }
    }

    // Corners
    grid.set_cell_with_char(row, col, '╭', border_fg, bg, None, CellModifiers::NONE);
    grid.set_cell_with_char(row, right, '╮', border_fg, bg, None, CellModifiers::NONE);
    grid.set_cell_with_char(bottom, col, '╰', border_fg, bg, None, CellModifiers::NONE);
    grid.set_cell_with_char(bottom, right, '╯', border_fg, bg, None, CellModifiers::NONE);

    // Horizontal borders
    for c in (col + 1)..right {
        if c >= grid.width() {
            break;
        }
        grid.set_cell_with_char(row, c, '─', border_fg, bg, None, CellModifiers::NONE);
        grid.set_cell_with_char(bottom, c, '─', border_fg, bg, None, CellModifiers::NONE);
    }

    // Vertical borders
    for r in (row + 1)..bottom {
        if r >= grid.height() {
            break;
        }
        grid.set_cell_with_char(r, col, '│', border_fg, bg, None, CellModifiers::NONE);
        grid.set_cell_with_char(r, right, '│', border_fg, bg, None, CellModifiers::NONE);
    }

    // Optional sanitized title on top border
    if let Some(raw_title) = title
        && width >= 4
    {
        let clean = sanitize_text(raw_title);
        let max_title_cols = usize::from(width - 4);
        let mut cur_col = col + 2;
        let mut used = 0usize;
        let mut wrote_any = false;
        for g in clean.graphemes(true) {
            let gw = UnicodeWidthStr::width(g);
            if gw == 0 {
                continue;
            }
            if used + gw > max_title_cols || cur_col >= right {
                break;
            }
            if gw == 2 && cur_col + 1 >= right {
                break;
            }
            if !wrote_any {
                grid.set_cell_with_char(
                    row,
                    col + 1,
                    ' ',
                    border_fg,
                    bg,
                    None,
                    CellModifiers::NONE,
                );
                wrote_any = true;
            }
            grid.set_cell(row, cur_col, g, border_fg, bg, None, CellModifiers::BOLD);
            if gw == 2 {
                grid.set_continuation(row, cur_col + 1, border_fg, bg, None, CellModifiers::BOLD);
            }
            cur_col = cur_col.saturating_add(u16::try_from(gw).unwrap_or(1));
            used += gw;
        }
        if wrote_any && cur_col < right {
            grid.set_cell_with_char(row, cur_col, ' ', border_fg, bg, None, CellModifiers::NONE);
        }
    }
}

/// Renders an immutable [`RenderSnapshot`] into `grid` using `theme`.
///
/// Renders:
/// - Sign column and line numbers (`number` / `relativenumber`, blank on continuation rows)
/// - `cursorline` highlight across the active visual row
/// - `DisplayMap` visual rows with `breakindent` and horizontal `left_col` slicing
/// - `listchars` (`tab`, `trail`, `nbsp`) respecting `tabstop`
/// - Sanitized statusline, command-line/status message, and rounded floating boxes
/// - Terminal cursor screen position and mode-dependent [`CursorShape`]
pub fn render_snapshot_to_grid(snapshot: &RenderSnapshot, grid: &mut CellGrid, theme: &UiTheme) {
    grid.clear(theme.fg, theme.bg);
    let term_cols = grid.width();
    let term_rows = grid.height();
    if term_cols == 0 || term_rows == 0 {
        grid.set_cursor(None, CursorShape::Block);
        return;
    }

    let line_count = snapshot.rope.len_lines().max(1);
    let (text_cols, text_rows) =
        viewport_text_size(term_cols, term_rows, line_count, &snapshot.options);
    let gutter = term_cols.saturating_sub(text_cols);

    let sign_cols: u16 = if snapshot.options.signcolumn {
        2.min(gutter)
    } else {
        0
    };
    let num_cols: u16 = gutter.saturating_sub(sign_cols);

    let tab_chars = TabListGlyphs::from_options(&snapshot.options);
    let trail_char = sanitize_char(snapshot.options.listchars.trail).unwrap_or(' ');
    let nbsp_char = sanitize_char(snapshot.options.listchars.nbsp).unwrap_or(' ');
    let tabstop = usize::from(snapshot.options.tabstop.max(1));

    let left_col = if snapshot.options.wrap {
        0usize
    } else {
        snapshot.left_col.0
    };
    let text_cols_usize = usize::from(text_cols);

    for screen_row in 0..text_rows {
        let vrow_idx = snapshot.top_visual_row.0 + usize::from(screen_row);
        let Some(entry) = snapshot.display_map.visual_row(VisualRow(vrow_idx)) else {
            // Post-EOF tilde row
            if gutter < term_cols {
                grid.set_cell_with_char(
                    screen_row,
                    gutter,
                    '~',
                    theme.tilde_fg,
                    theme.bg,
                    None,
                    CellModifiers::NONE,
                );
            }
            continue;
        };

        let is_cursorline = snapshot.options.cursorline && vrow_idx == snapshot.cursor.2.row.0;
        let row_bg = if is_cursorline {
            theme.cursorline_bg
        } else {
            theme.bg
        };

        if is_cursorline {
            for c in 0..term_cols {
                grid.set_cell_with_char(
                    screen_row,
                    c,
                    ' ',
                    theme.fg,
                    row_bg,
                    None,
                    CellModifiers::NONE,
                );
            }
        }

        // Render gutter (signcolumn + line number)
        if sign_cols > 0 {
            for c in 0..sign_cols {
                grid.set_cell_with_char(
                    screen_row,
                    c,
                    ' ',
                    theme.sign_fg,
                    row_bg,
                    None,
                    CellModifiers::NONE,
                );
            }
        }

        if num_cols > 0 && !entry.is_continuation {
            let line_num = compute_display_line_number(
                entry.buffer_row.0,
                snapshot.cursor.0.0,
                &snapshot.options,
            );
            let num_fg = if entry.buffer_row == snapshot.cursor.0 {
                theme.gutter_active_fg
            } else {
                theme.gutter_fg
            };
            write_gutter_number(
                grid, screen_row, sign_cols, num_cols, line_num, num_fg, row_bg,
            );
        }

        // Render text content
        if entry.buffer_row.0 >= snapshot.rope.len_lines() {
            continue;
        }
        let line_cow = line_content_str(snapshot.rope.line(entry.buffer_row.0));
        let line = line_cow.as_ref();

        let seg_start = entry.byte_range.start.min(line.len());
        let seg_end = entry.byte_range.end.min(line.len());
        if seg_start > seg_end
            || !line.is_char_boundary(seg_start)
            || !line.is_char_boundary(seg_end)
        {
            continue;
        }

        let trailing_space_start = if snapshot.options.list {
            line.len() - line.bytes().rev().take_while(|&b| b == b' ').count()
        } else {
            usize::MAX
        };

        let mut vis_col = 0usize;
        // Breakindent spaces
        for _ in 0..entry.breakindent_cols {
            if vis_col >= left_col && vis_col < left_col + text_cols_usize {
                let sc = gutter + u16::try_from(vis_col - left_col).unwrap_or(0);
                grid.set_cell_with_char(
                    screen_row,
                    sc,
                    ' ',
                    theme.fg,
                    row_bg,
                    None,
                    CellModifiers::NONE,
                );
            }
            vis_col += 1;
        }

        let mut logical_col = display_width_prefix(line, seg_start, tabstop);
        let segment = &line[seg_start..seg_end];

        for (rel_byte, g) in segment.grapheme_indices(true) {
            let abs_byte = seg_start + rel_byte;
            if g == "\t" {
                let tab_w = tabstop - (logical_col % tabstop);
                for step in 0..tab_w {
                    if vis_col >= left_col && vis_col < left_col + text_cols_usize {
                        let sc = gutter + u16::try_from(vis_col - left_col).unwrap_or(0);
                        let (ch, fg) = if snapshot.options.list {
                            let ch = if step == 0 {
                                tab_chars.first
                            } else {
                                tab_chars.rest
                            };
                            (ch, theme.whitespace_fg)
                        } else {
                            (' ', theme.fg)
                        };
                        grid.set_cell_with_char(
                            screen_row,
                            sc,
                            ch,
                            fg,
                            row_bg,
                            None,
                            CellModifiers::NONE,
                        );
                    }
                    vis_col += 1;
                }
                logical_col += tab_w;
                continue;
            }

            if snapshot.options.list && g == "\u{00A0}" {
                if vis_col >= left_col && vis_col < left_col + text_cols_usize {
                    let sc = gutter + u16::try_from(vis_col - left_col).unwrap_or(0);
                    grid.set_cell_with_char(
                        screen_row,
                        sc,
                        nbsp_char,
                        theme.whitespace_fg,
                        row_bg,
                        None,
                        CellModifiers::NONE,
                    );
                }
                vis_col += 1;
                logical_col += 1;
                continue;
            }

            if snapshot.options.list && g == " " && abs_byte >= trailing_space_start {
                if vis_col >= left_col && vis_col < left_col + text_cols_usize {
                    let sc = gutter + u16::try_from(vis_col - left_col).unwrap_or(0);
                    grid.set_cell_with_char(
                        screen_row,
                        sc,
                        trail_char,
                        theme.whitespace_fg,
                        row_bg,
                        None,
                        CellModifiers::NONE,
                    );
                }
                vis_col += 1;
                logical_col += 1;
                continue;
            }

            let cleaned = sanitize_grapheme(g);
            if cleaned.is_empty() {
                continue;
            }

            let gw = UnicodeWidthStr::width(cleaned.as_ref());
            if gw == 0 {
                continue;
            }

            if gw == 1 {
                if vis_col >= left_col && vis_col < left_col + text_cols_usize {
                    let sc = gutter + u16::try_from(vis_col - left_col).unwrap_or(0);
                    grid.set_cell(
                        screen_row,
                        sc,
                        cleaned.as_ref(),
                        theme.fg,
                        row_bg,
                        None,
                        CellModifiers::NONE,
                    );
                }
            } else {
                // Wide (2-column) grapheme
                if vis_col + 1 == left_col {
                    // Right half clipped into left viewport boundary -> draw blank spacer
                    grid.set_cell_with_char(
                        screen_row,
                        gutter,
                        ' ',
                        theme.fg,
                        row_bg,
                        None,
                        CellModifiers::NONE,
                    );
                } else if vis_col >= left_col && vis_col < left_col + text_cols_usize {
                    let rel_col = vis_col - left_col;
                    let sc = gutter + u16::try_from(rel_col).unwrap_or(0);
                    if rel_col + 1 < text_cols_usize {
                        grid.set_cell(
                            screen_row,
                            sc,
                            cleaned.as_ref(),
                            theme.fg,
                            row_bg,
                            None,
                            CellModifiers::NONE,
                        );
                        grid.set_continuation(
                            screen_row,
                            sc + 1,
                            theme.fg,
                            row_bg,
                            None,
                            CellModifiers::NONE,
                        );
                    } else if text_cols_usize == 1 {
                        grid.set_cell(
                            screen_row,
                            sc,
                            cleaned.as_ref(),
                            theme.fg,
                            row_bg,
                            None,
                            CellModifiers::NONE,
                        );
                    } else {
                        grid.set_cell_with_char(
                            screen_row,
                            sc,
                            ' ',
                            theme.fg,
                            row_bg,
                            None,
                            CellModifiers::NONE,
                        );
                    }
                }
            }

            vis_col += gw;
            logical_col += gw;
        }
    }

    // Statusline on row term_rows - 2 (when term_rows >= 3)
    if term_rows >= 3 {
        render_statusline(snapshot, grid, term_rows - 2, theme);
    }

    // Command line or status message on bottom row (when term_rows >= 2)
    let cmd_row = if term_rows >= 2 {
        Some(term_rows - 1)
    } else {
        None
    };
    let mut cmd_cursor: Option<(u16, u16)> = None;

    if let Some(row) = cmd_row {
        if let Some(cmd) = &snapshot.cmdline {
            cmd_cursor = render_cmdline(cmd, grid, row, theme);
        } else if let Some(msg) = &snapshot.status_msg {
            render_status_message(msg, grid, row, theme);
        }
    }

    // Floating windows
    for float in &snapshot.floats {
        draw_rounded_box(
            grid,
            float.row,
            float.col,
            float.width,
            float.height,
            float.title.as_deref(),
            theme.float_border_fg,
            theme.float_bg,
        );
        if float.width >= 3 && float.height >= 3 {
            let max_lines = usize::from(float.height - 2);
            let max_cols = usize::from(float.width - 2);
            for (idx, line) in float.lines.iter().take(max_lines).enumerate() {
                let r = float
                    .row
                    .saturating_add(1 + u16::try_from(idx).unwrap_or(0));
                if r >= grid.height() {
                    break;
                }
                let clean = sanitize_text(line);
                let mut col_offset = 0usize;
                for g in clean.graphemes(true) {
                    let gw = UnicodeWidthStr::width(g);
                    if gw == 0 {
                        continue;
                    }
                    if col_offset + gw > max_cols {
                        break;
                    }
                    let c = float
                        .col
                        .saturating_add(1 + u16::try_from(col_offset).unwrap_or(0));
                    if c >= grid.width() || (gw == 2 && c + 1 >= grid.width()) {
                        break;
                    }
                    grid.set_cell(
                        r,
                        c,
                        g,
                        theme.float_fg,
                        theme.float_bg,
                        None,
                        CellModifiers::NONE,
                    );
                    if gw == 2 {
                        grid.set_continuation(
                            r,
                            c + 1,
                            theme.float_fg,
                            theme.float_bg,
                            None,
                            CellModifiers::NONE,
                        );
                    }
                    col_offset += gw;
                }
            }
        }
    }

    // Terminal cursor position and mode-appropriate shape
    let mode_upper = snapshot.mode.trim();
    let shape = if mode_upper.eq_ignore_ascii_case("INSERT")
        || mode_upper.eq_ignore_ascii_case("COMMAND")
        || snapshot.cmdline.is_some()
    {
        CursorShape::Bar
    } else {
        CursorShape::Block
    };

    if let Some(pos) = cmd_cursor {
        grid.set_cursor(Some(pos), CursorShape::Bar);
    } else {
        let vis = snapshot.cursor.2;
        if vis.row.0 >= snapshot.top_visual_row.0 {
            let rel_row = vis.row.0 - snapshot.top_visual_row.0;
            if rel_row < usize::from(text_rows) && vis.col.0 >= left_col {
                let mut rel_col = vis.col.0 - left_col;
                if snapshot.options.wrap && rel_col >= text_cols_usize {
                    rel_col = text_cols_usize.saturating_sub(1);
                }
                if rel_col < text_cols_usize {
                    let sr = u16::try_from(rel_row).unwrap_or(0);
                    let sc = gutter + u16::try_from(rel_col).unwrap_or(0);
                    grid.set_cursor(Some((sr, sc)), shape);
                    return;
                }
            }
        }
        grid.set_cursor(None, shape);
    }
}

fn render_statusline(snapshot: &RenderSnapshot, grid: &mut CellGrid, row: u16, theme: &UiTheme) {
    let width = grid.width();
    for c in 0..width {
        grid.set_cell_with_char(
            row,
            c,
            ' ',
            theme.statusline_fg,
            theme.statusline_bg,
            None,
            CellModifiers::NONE,
        );
    }

    let mut col = 0u16;
    // Mode badge
    let mode_clean = sanitize_text(&snapshot.mode);
    col = write_span(
        grid,
        row,
        col,
        width,
        " ",
        theme.statusline_mode_fg,
        theme.statusline_mode_bg,
        CellModifiers::BOLD,
    );
    col = write_span(
        grid,
        row,
        col,
        width,
        mode_clean.as_ref(),
        theme.statusline_mode_fg,
        theme.statusline_mode_bg,
        CellModifiers::BOLD,
    );
    col = write_span(
        grid,
        row,
        col,
        width,
        " ",
        theme.statusline_mode_fg,
        theme.statusline_mode_bg,
        CellModifiers::BOLD,
    );

    // Filename & status flags
    let raw_name = snapshot.file_name.as_deref().unwrap_or("[No Name]");
    let clean_name = sanitize_text(raw_name);
    col = write_span(
        grid,
        row,
        col,
        width,
        " ",
        theme.statusline_fg,
        theme.statusline_bg,
        CellModifiers::NONE,
    );
    col = write_span(
        grid,
        row,
        col,
        width,
        clean_name.as_ref(),
        theme.statusline_fg,
        theme.statusline_bg,
        CellModifiers::NONE,
    );
    if snapshot.dirty {
        col = write_span(
            grid,
            row,
            col,
            width,
            " [+]",
            theme.statusline_fg,
            theme.statusline_bg,
            CellModifiers::BOLD,
        );
    }
    if snapshot.readonly {
        let _ = write_span(
            grid,
            row,
            col,
            width,
            " [RO]",
            theme.statusline_fg,
            theme.statusline_bg,
            CellModifiers::NONE,
        );
    }

    // Right-aligned 1-based cursor coordinates (row:col)
    let buf_row = snapshot.cursor.0.0;
    let line_1 = buf_row + 1;
    let line_start_char = if buf_row < snapshot.rope.len_lines() {
        snapshot.rope.line_to_char(buf_row)
    } else {
        0
    };
    let col_1 = snapshot.cursor.1.0.saturating_sub(line_start_char) + 1;

    let mut pos_buf = [0u8; 48];
    let pos_str = format_cursor_pos(&mut pos_buf, line_1, col_1);
    let pos_len = u16::try_from(pos_str.len()).unwrap_or(0);
    if pos_len < width {
        let start_col = width - pos_len;
        let _ = write_span(
            grid,
            row,
            start_col,
            width,
            pos_str,
            theme.statusline_fg,
            theme.statusline_bg,
            CellModifiers::NONE,
        );
    }
}

fn render_cmdline(
    cmd: &ruvi_core::editor::CmdlineSnapshot,
    grid: &mut CellGrid,
    row: u16,
    theme: &UiTheme,
) -> Option<(u16, u16)> {
    let width = grid.width();
    for c in 0..width {
        grid.set_cell_with_char(
            row,
            c,
            ' ',
            theme.cmdline_fg,
            theme.cmdline_bg,
            None,
            CellModifiers::NONE,
        );
    }

    let prompt = sanitize_char(cmd.prompt).unwrap_or(':');
    grid.set_cell_with_char(
        row,
        0,
        prompt,
        theme.cmdline_fg,
        theme.cmdline_bg,
        None,
        CellModifiers::NONE,
    );

    let clean = sanitize_text(&cmd.text);
    let _ = write_span(
        grid,
        row,
        1,
        width,
        clean.as_ref(),
        theme.cmdline_fg,
        theme.cmdline_bg,
        CellModifiers::NONE,
    );

    let clamped_byte = cmd.cursor_byte.min(cmd.text.len());
    let mut boundary = clamped_byte;
    while boundary > 0 && !cmd.text.is_char_boundary(boundary) {
        boundary -= 1;
    }
    let clean_prefix = sanitize_text(&cmd.text[..boundary]);
    let prefix_width = UnicodeWidthStr::width(clean_prefix.as_ref());
    let cursor_col = 1usize
        .saturating_add(prefix_width)
        .min(usize::from(width.saturating_sub(1)));
    Some((row, u16::try_from(cursor_col).unwrap_or(0)))
}

fn render_status_message(msg: &str, grid: &mut CellGrid, row: u16, theme: &UiTheme) {
    let width = grid.width();
    for c in 0..width {
        grid.set_cell_with_char(
            row,
            c,
            ' ',
            theme.cmdline_fg,
            theme.cmdline_bg,
            None,
            CellModifiers::NONE,
        );
    }
    let clean = sanitize_text(msg);
    let _ = write_span(
        grid,
        row,
        0,
        width,
        clean.as_ref(),
        theme.cmdline_fg,
        theme.cmdline_bg,
        CellModifiers::NONE,
    );
}

#[allow(clippy::too_many_arguments)]
fn write_span(
    grid: &mut CellGrid,
    row: u16,
    start_col: u16,
    max_col: u16,
    text: &str,
    fg: Color,
    bg: Color,
    modifiers: CellModifiers,
) -> u16 {
    let mut col = start_col;
    for g in text.graphemes(true) {
        let gw = UnicodeWidthStr::width(g);
        if gw == 0 {
            continue;
        }
        if col.saturating_add(u16::try_from(gw).unwrap_or(1)) > max_col {
            break;
        }
        grid.set_cell(row, col, g, fg, bg, None, modifiers);
        if gw == 2 {
            grid.set_continuation(row, col + 1, fg, bg, None, modifiers);
        }
        col = col.saturating_add(u16::try_from(gw).unwrap_or(1));
    }
    col
}

struct TabListGlyphs {
    first: char,
    rest: char,
}

impl TabListGlyphs {
    fn from_options(options: &WindowOptions) -> Self {
        let mut chars = options.listchars.tab.chars().filter_map(sanitize_char);
        let first = chars.next().unwrap_or(' ');
        let rest = chars.next().unwrap_or(' ');
        Self { first, rest }
    }
}

fn compute_display_line_number(
    buffer_row: usize,
    cursor_row: usize,
    options: &WindowOptions,
) -> usize {
    if options.relativenumber {
        if buffer_row == cursor_row {
            if options.number { buffer_row + 1 } else { 0 }
        } else {
            buffer_row.abs_diff(cursor_row)
        }
    } else {
        buffer_row + 1
    }
}

fn write_gutter_number(
    grid: &mut CellGrid,
    row: u16,
    start_col: u16,
    num_cols: u16,
    value: usize,
    fg: Color,
    bg: Color,
) {
    let digit_cols = usize::from(num_cols.saturating_sub(1));
    let mut digits = [b' '; 24];
    let len = format_usize_to_buf(&mut digits, value);

    for i in 0..digit_cols {
        let ch = if i + len >= digit_cols {
            char::from(digits[i + len - digit_cols])
        } else {
            ' '
        };
        let col = start_col + u16::try_from(i).unwrap_or(0);
        grid.set_cell_with_char(row, col, ch, fg, bg, None, CellModifiers::NONE);
    }

    if num_cols > 0 {
        let sep_col = start_col + num_cols - 1;
        grid.set_cell_with_char(row, sep_col, ' ', fg, bg, None, CellModifiers::NONE);
    }
}

fn format_usize_to_buf(buf: &mut [u8; 24], mut n: usize) -> usize {
    if n == 0 {
        buf[0] = b'0';
        return 1;
    }
    let mut rev = [0u8; 24];
    let mut count = 0usize;
    while n > 0 && count < rev.len() {
        rev[count] = b'0' + u8::try_from(n % 10).unwrap_or(0);
        n /= 10;
        count += 1;
    }
    for i in 0..count {
        buf[i] = rev[count - 1 - i];
    }
    count
}

fn format_cursor_pos(buf: &mut [u8; 48], line: usize, col: usize) -> &str {
    let mut tmp = [0u8; 24];
    let mut pos = 0usize;

    buf[pos] = b' ';
    pos += 1;

    let l_len = format_usize_to_buf(&mut tmp, line);
    buf[pos..pos + l_len].copy_from_slice(&tmp[..l_len]);
    pos += l_len;

    buf[pos] = b':';
    pos += 1;

    let c_len = format_usize_to_buf(&mut tmp, col);
    buf[pos..pos + c_len].copy_from_slice(&tmp[..c_len]);
    pos += c_len;

    buf[pos] = b' ';
    pos += 1;

    std::str::from_utf8(&buf[..pos]).unwrap_or(" ")
}

fn line_content_str(slice: RopeSlice<'_>) -> Cow<'_, str> {
    let raw: Cow<'_, str> = match slice.as_str() {
        Some(s) => Cow::Borrowed(s),
        None => Cow::Owned(slice.to_string()),
    };
    match raw {
        Cow::Borrowed(s) => Cow::Borrowed(trim_line_ending(s)),
        Cow::Owned(mut s) => {
            let trimmed_len = trim_line_ending(&s).len();
            s.truncate(trimmed_len);
            Cow::Owned(s)
        }
    }
}

fn trim_line_ending(s: &str) -> &str {
    let s = s.strip_suffix('\n').unwrap_or(s);
    s.strip_suffix('\r').unwrap_or(s)
}

fn display_width_prefix(line: &str, byte_end: usize, tabstop: usize) -> usize {
    let clamped = byte_end.min(line.len());
    if clamped == 0 || !line.is_char_boundary(clamped) {
        return 0;
    }
    let mut col = 0usize;
    for g in line[..clamped].graphemes(true) {
        if g == "\t" {
            col += tabstop - (col % tabstop);
        } else {
            let cleaned = sanitize_grapheme(g);
            col += UnicodeWidthStr::width(cleaned.as_ref());
        }
    }
    col
}
