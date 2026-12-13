//! Drawing of the bars around the windows: dividers, the tabline, the
//! statuslines, the command line and its completion menu, and the message
//! line.

use super::*;

pub(super) fn render_dividers(
    dividers: &[ruvi_core::layout::Divider],
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let term_cols = grid.width();
    let term_rows = grid.height();
    for div in dividers {
        if div.vertical {
            if div.col >= term_cols {
                continue;
            }
            for offset in 0..div.len {
                let r = div.row.saturating_add(offset);
                if r >= term_rows {
                    break;
                }
                grid.set_cell_with_char(
                    r,
                    div.col,
                    '│',
                    theme.divider_fg,
                    theme.bg,
                    None,
                    CellModifiers::NONE,
                );
            }
        } else {
            if div.row >= term_rows {
                continue;
            }
            for offset in 0..div.len {
                let c = div.col.saturating_add(offset);
                if c >= term_cols {
                    break;
                }
                grid.set_cell_with_char(
                    div.row,
                    c,
                    '─',
                    theme.divider_fg,
                    theme.bg,
                    None,
                    CellModifiers::NONE,
                );
            }
        }
    }
}

pub(super) fn render_tabline(tabs: &[TabSnapshot], grid: &mut CellGrid, theme: &UiTheme) {
    let width = grid.width();
    if width == 0 || grid.height() == 0 {
        return;
    }
    for c in 0..width {
        grid.set_cell_with_char(
            0,
            c,
            ' ',
            theme.tabline_active_fg,
            theme.tabline_fill_bg,
            None,
            CellModifiers::NONE,
        );
    }

    let (spans, close) = layout_tabline(tabs, width);
    for span in &spans {
        let (fg, bg) = if span.active {
            (theme.tabline_active_fg, theme.tabline_active_bg)
        } else {
            (theme.tabline_fg, theme.tabline_bg)
        };
        let mut col = write_span(
            grid,
            0,
            span.start,
            span.end,
            " ",
            fg,
            bg,
            CellModifiers::NONE,
        );
        if let Some(count) = &span.count {
            col = write_span(
                grid,
                0,
                col,
                span.end,
                count,
                theme.tabline_count_fg,
                bg,
                CellModifiers::BOLD,
            );
        }
        if span.modified {
            col = write_span(grid, 0, col, span.end, "+", fg, bg, CellModifiers::NONE);
        }
        if span.count.is_some() || span.modified {
            col = write_span(grid, 0, col, span.end, " ", fg, bg, CellModifiers::NONE);
        }
        col = write_span(
            grid,
            0,
            col,
            span.end,
            &span.label,
            fg,
            bg,
            CellModifiers::NONE,
        );
        let _ = write_span(grid, 0, col, span.end, " ", fg, bg, CellModifiers::NONE);
    }
    if close {
        grid.set_cell_with_char(
            0,
            width - 1,
            'X',
            theme.tabline_fg,
            theme.tabline_bg,
            None,
            CellModifiers::NONE,
        );
    }
}

#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
pub(super) fn render_pane_statusline(
    pane: &PaneView<'_>,
    mode: &str,
    grid: &mut CellGrid,
    row: u16,
    col_start: u16,
    col_end: u16,
    theme: &UiTheme,
) {
    if col_start >= col_end || row >= grid.height() {
        return;
    }
    let pane_width = col_end - col_start;
    let (fg, bg) = if pane.active {
        (theme.statusline_fg, theme.statusline_bg)
    } else {
        (theme.statusline_inactive_fg, theme.statusline_inactive_bg)
    };

    for c in col_start..col_end {
        grid.set_cell_with_char(row, c, ' ', fg, bg, None, CellModifiers::NONE);
    }

    // Right-aligned 1-based cursor coordinates (row:col)
    let buf_row = pane.cursor.0.0;
    let line_1 = buf_row + 1;
    let line_start_char = if buf_row < pane.rope.len_lines() {
        pane.rope.line_to_char(buf_row)
    } else {
        0
    };
    let col_1 = pane.cursor.1.0.saturating_sub(line_start_char) + 1;

    let mut pos_buf = [0u8; 48];
    let pos_str = format_cursor_pos(&mut pos_buf, line_1, col_1);
    let pos_len = u16::try_from(pos_str.len()).unwrap_or(0);
    let left_limit = if pos_len < pane_width {
        col_end - pos_len
    } else {
        col_end
    };

    let mut col = col_start;
    if pane.active {
        let mode_clean = sanitize_text(mode);
        col = write_span(
            grid,
            row,
            col,
            left_limit,
            " ",
            theme.statusline_mode_fg,
            theme.statusline_mode_bg,
            CellModifiers::BOLD,
        );
        col = write_span(
            grid,
            row,
            col,
            left_limit,
            mode_clean.as_ref(),
            theme.statusline_mode_fg,
            theme.statusline_mode_bg,
            CellModifiers::BOLD,
        );
        col = write_span(
            grid,
            row,
            col,
            left_limit,
            " ",
            theme.statusline_mode_fg,
            theme.statusline_mode_bg,
            CellModifiers::BOLD,
        );
    }

    let raw_name = pane.file_name.unwrap_or("[No Name]");
    let clean_name = sanitize_text(raw_name);
    col = write_span(grid, row, col, left_limit, " ", fg, bg, CellModifiers::NONE);
    col = write_span(
        grid,
        row,
        col,
        left_limit,
        clean_name.as_ref(),
        fg,
        bg,
        CellModifiers::NONE,
    );
    if pane.dirty {
        col = write_span(
            grid,
            row,
            col,
            left_limit,
            " [+]",
            fg,
            bg,
            CellModifiers::BOLD,
        );
    }
    if pane.readonly {
        let _ = write_span(
            grid,
            row,
            col,
            left_limit,
            " [RO]",
            fg,
            bg,
            CellModifiers::NONE,
        );
    }

    if pos_len < pane_width {
        let start_col = col_end - pos_len;
        let _ = write_span(
            grid,
            row,
            start_col,
            col_end,
            pos_str,
            fg,
            bg,
            CellModifiers::NONE,
        );
    }
}

/// Draws one window's statusline in the `modern` style (see [`crate::ui::statusline`]).
#[allow(clippy::too_many_arguments)]
#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
pub(super) fn render_modern_statusline(
    pane: &PaneView<'_>,
    mode: &str,
    settings: &StatuslineSettings,
    grid: &mut CellGrid,
    row: u16,
    col_start: u16,
    col_end: u16,
    theme: &UiTheme,
) {
    if col_start >= col_end || row >= grid.height() {
        return;
    }
    let full_path = pane.file_name.map(|name| {
        let path = std::path::Path::new(name);
        match settings.cwd.as_deref() {
            Some(cwd) if path.is_relative() => cwd.join(path),
            _ => path.to_path_buf(),
        }
    });
    let relative_path = full_path.as_deref().map(|full| {
        settings
            .cwd
            .as_deref()
            .and_then(|cwd| full.strip_prefix(cwd).ok())
            .unwrap_or(full)
    });
    let in_repo = match (settings.git_root.as_deref(), full_path.as_deref()) {
        (None, Some(_)) => true,
        (Some(root), Some(full)) => full.starts_with(root),
        (_, None) => false,
    };
    let full_text = full_path.as_deref().map(|p| p.display().to_string());
    let relative_text = relative_path.map(|p| p.display().to_string());
    let full_clean = full_text.as_deref().map(sanitize_text);
    let relative_clean = relative_text.as_deref().map(sanitize_text);

    let buf_row = pane.cursor.0.0;
    let (line_text, cursor_byte) = if buf_row < pane.rope.len_lines() {
        let line = pane.rope.line(buf_row);
        let line_start = pane.rope.line_to_char(buf_row);
        let char_in_line = pane
            .cursor
            .1
            .0
            .saturating_sub(line_start)
            .min(line.len_chars());
        (Cow::from(line), line.char_to_byte(char_in_line))
    } else {
        (Cow::Borrowed(""), 0)
    };
    let tabstop = usize::from(pane.options.tabstop.max(1));
    let virtual_col = display_width_prefix(line_text.as_ref(), cursor_byte, tabstop) + 1;

    let search = pane.search_highlights.and_then(|hl| {
        let total: usize = hl.values().map(Vec::len).sum();
        (total > 0).then(|| {
            let current = hl
                .iter()
                .flat_map(|(r, ranges)| ranges.iter().map(move |(start, _)| (r.0, *start)))
                .filter(|&(r, start)| (r, start) <= (buf_row, cursor_byte))
                .count();
            (current, total)
        })
    });

    let newline_bytes = match pane.line_ending {
        LineEnding::Lf => 0,
        LineEnding::CrLf => pane.rope.len_lines().saturating_sub(1),
    };
    let input = ModernInput {
        width: col_end - col_start,
        active: pane.active,
        mode,
        icons: settings.icons,
        git_head: settings.git_head.as_deref().filter(|_| in_repo),
        diagnostics: pane.diagnostic_counts,
        full_path: full_clean.as_deref(),
        relative_path: relative_clean.as_deref(),
        dirty: pane.dirty,
        readonly: pane.readonly,
        filetype: pane.filetype,
        line_ending: pane.line_ending,
        size_bytes: pane.rope.len_bytes() + newline_bytes,
        search,
        line: buf_row + 1,
        virtual_col,
    };

    let mut col = col_start;
    for piece in modern_pieces(&input) {
        let (fg, bg, modifiers) = match piece.role {
            Role::Mode(kind) => {
                let bg = match kind {
                    ModeKind::Normal => theme.statusline_mode_bg,
                    ModeKind::Insert => theme.statusline_insert_bg,
                    ModeKind::Visual => theme.statusline_visual_bg,
                    ModeKind::Replace => theme.statusline_replace_bg,
                    ModeKind::Command => theme.statusline_command_bg,
                    ModeKind::Other => theme.statusline_other_bg,
                };
                (theme.statusline_mode_fg, bg, CellModifiers::BOLD)
            }
            Role::Devinfo | Role::Fileinfo => (
                theme.statusline_devinfo_fg,
                theme.statusline_devinfo_bg,
                CellModifiers::NONE,
            ),
            Role::Filename => (
                theme.statusline_fg,
                theme.statusline_bg,
                CellModifiers::NONE,
            ),
            Role::Inactive => (
                theme.statusline_inactive_fg,
                theme.statusline_inactive_bg,
                CellModifiers::NONE,
            ),
        };
        col = write_span(grid, row, col, col_end, &piece.text, fg, bg, modifiers);
    }
    // Wide glyphs that did not fit leave cells behind; paint them like the fill.
    for c in col..col_end {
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
}

pub(super) fn render_cmdline(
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

/// Draws the Ex completion popup in the rows right above the command line,
/// left-aligned with the word being completed. Styled like the key hints
/// panel: panel background, key-colored labels, muted details.
pub(super) fn render_cmdline_completion(
    completion: &ruvi_core::editor::CmdlineCompletionSnapshot,
    text: &str,
    grid: &mut CellGrid,
    cmd_row: u16,
    theme: &UiTheme,
) {
    let rows = u16::try_from(completion.items.len())
        .unwrap_or(u16::MAX)
        .min(cmd_row);
    if rows == 0 || grid.width() < 8 {
        return;
    }
    let label_width = completion
        .items
        .iter()
        .map(|(l, _)| UnicodeWidthStr::width(sanitize_text(l).as_ref()))
        .max()
        .unwrap_or(0);
    let detail_width = completion
        .items
        .iter()
        .map(|(_, d)| UnicodeWidthStr::width(sanitize_text(d).as_ref()))
        .max()
        .unwrap_or(0);
    let gap = if detail_width > 0 { 2 } else { 0 };
    // One cell of padding on each side.
    let wanted = label_width + gap + detail_width + 2;
    let width = u16::try_from(wanted).unwrap_or(u16::MAX).min(grid.width());
    let mut start = text.len().min(completion.start_byte);
    while start > 0 && !text.is_char_boundary(start) {
        start -= 1;
    }
    let word_col = 1 + UnicodeWidthStr::width(sanitize_text(&text[..start]).as_ref());
    let left = u16::try_from(word_col)
        .unwrap_or(u16::MAX)
        .min(grid.width().saturating_sub(width));
    let first_row = cmd_row - rows;
    for (i, (label, detail)) in completion.items.iter().take(usize::from(rows)).enumerate() {
        let row = first_row + u16::try_from(i).unwrap_or(0);
        let selected = completion.selected == Some(i);
        let bg = if selected {
            theme.cursorline_bg
        } else {
            theme.float_bg
        };
        for c in left..left + width {
            grid.set_cell_with_char(row, c, ' ', theme.float_fg, bg, None, CellModifiers::NONE);
        }
        let end = left + width;
        let mut col = write_span(
            grid,
            row,
            left + 1,
            end,
            sanitize_text(label).as_ref(),
            theme.which_key_group_fg,
            bg,
            CellModifiers::NONE,
        );
        if !detail.is_empty() {
            let detail_col = left + 1 + u16::try_from(label_width + gap).unwrap_or(0);
            col = col.max(detail_col);
            write_span(
                grid,
                row,
                col,
                end,
                sanitize_text(detail).as_ref(),
                theme.which_key_separator_fg,
                bg,
                CellModifiers::NONE,
            );
        }
    }
}

pub(super) fn render_status_message(msg: &str, grid: &mut CellGrid, row: u16, theme: &UiTheme) {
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

pub(super) fn format_usize_to_buf(buf: &mut [u8; 24], mut n: usize) -> usize {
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

pub(super) fn format_cursor_pos(buf: &mut [u8; 48], line: usize, col: usize) -> &str {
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
