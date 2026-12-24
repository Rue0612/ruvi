//! Drawing of the bars around the windows: dividers, the tabline, the
//! statuslines, and the message line.

use super::*;

/// Drawn in the first cell of the current tab, before its label, so the tab
/// on top stands out like a raised page.
const TABLINE_INDICATOR: &str = "▎";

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

pub(super) fn render_tabline(
    tabs: &[TabSnapshot],
    tab_close: &TabClose,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let width = grid.width();
    if width == 0 || grid.height() == 0 {
        return;
    }
    for c in 0..width {
        grid.set_cell_with_char(
            0,
            c,
            ' ',
            theme.tabline.active_fg,
            theme.tabline.fill_bg,
            None,
            CellModifiers::NONE,
        );
    }

    let (spans, close) = layout_tabline(tabs, width, tab_close);
    for span in &spans {
        draw_tab(grid, span, tab_close, theme);
    }
    if close {
        grid.set_cell_with_char(
            0,
            width - 1,
            'X',
            theme.tabline.fg,
            theme.tabline.bg,
            None,
            CellModifiers::NONE,
        );
    }
}

/// Draws one tab. Every tab starts with a `▎` mark, so neighbouring tabs
/// read as separate tabs: the current tab's mark has its own color and its
/// label is bold, as Neovim's `TabLineSel`; the other marks are gray. A tab
/// under the mouse is lighter, and the close icon shows on the tabs
/// [`TabClose::shows`] picks, in the room every tab keeps for it.
fn draw_tab(grid: &mut CellGrid, span: &TabSpan, tab_close: &TabClose, theme: &UiTheme) {
    let t = &theme.tabline;
    let (fg, bg, label_mods, lead_fg) = if span.active {
        (
            t.active_fg,
            t.active_bg,
            CellModifiers::BOLD,
            t.indicator_fg,
        )
    } else if span.hovered {
        (
            t.active_fg,
            t.hover_bg,
            CellModifiers::NONE,
            t.inactive_indicator_fg,
        )
    } else {
        (t.fg, t.bg, CellModifiers::NONE, t.inactive_indicator_fg)
    };
    let none = CellModifiers::NONE;
    let (start, end) = (span.start, span.end);
    let mut col = write_span(grid, 0, start, end, TABLINE_INDICATOR, lead_fg, bg, none);
    if let Some(count) = &span.count {
        col = write_span(
            grid,
            0,
            col,
            end,
            count,
            t.count_fg,
            bg,
            CellModifiers::BOLD,
        );
    }
    if span.modified {
        col = write_span(grid, 0, col, end, "+", fg, bg, none);
    }
    if span.count.is_some() || span.modified {
        col = write_span(grid, 0, col, end, " ", fg, bg, none);
    }
    col = write_span(grid, 0, col, end, &span.label, fg, bg, label_mods);
    let blank = " ".repeat(usize::from(end.saturating_sub(col)));
    let _ = write_span(grid, 0, col, end, &blank, fg, bg, none);
    if let Some(close_col) = span.close
        && tab_close.shows(span.active, span.hovered)
    {
        let _ = write_span(
            grid,
            0,
            close_col,
            end,
            &tab_close.icon,
            t.close_fg,
            bg,
            none,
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
    for (active, badge) in [
        (pane.readonly, " [RO]"),
        (pane.truncated, " [TRUNC 10MiB]"),
        (pane.large_file_guard && !pane.truncated, " [LARGE]"),
        (pane.binary_guard, " [BIN]"),
        (pane.encoding_lossy, " [LOSSY]"),
    ] {
        if active {
            col = write_span(
                grid,
                row,
                col,
                left_limit,
                badge,
                fg,
                bg,
                CellModifiers::NONE,
            );
        }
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
#[expect(
    clippy::too_many_arguments,
    reason = "statusline renderer receives pane, bounds, settings, and theme directly"
)]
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
            Some(cwd) if path.is_relative() && !pane.view => cwd.join(path),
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
    let in_repo = !pane.view
        && match (settings.git_root.as_deref(), full_path.as_deref()) {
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
        view: pane.view,
        dirty: pane.dirty,
        readonly: pane.readonly,
        truncated: pane.truncated,
        large_file_guard: pane.large_file_guard,
        binary_guard: pane.binary_guard,
        encoding_lossy: pane.encoding_lossy,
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
