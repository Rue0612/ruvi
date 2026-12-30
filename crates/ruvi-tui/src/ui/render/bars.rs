//! Drawing of the bars around the windows: dividers, the tabline, the
//! statuslines, and the message line.

use std::path::Path;

use super::*;
use ruvi_core::debug_view::DebugView;
use ruvi_core::file_lines::line_count;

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

    let layout = layout_tabline(tabs, width, tab_close);
    for span in &layout.spans {
        super::tab_draw::draw_tab(grid, span, tab_close, theme);
    }
    for hidden in [&layout.before, &layout.after].into_iter().flatten() {
        let _ = write_span(
            grid,
            0,
            hidden.start,
            hidden.end,
            &hidden.text,
            theme.tabline.hidden_fg,
            theme.tabline.fill_bg,
            CellModifiers::NONE,
        );
    }
}

pub(super) fn render_statusline(
    pane: &PaneView<'_>,
    snapshot: &RenderSnapshot,
    grid: &mut CellGrid,
    row: u16,
    col_start: u16,
    col_end: u16,
    theme: &UiTheme,
) {
    if snapshot.statusline.style == StatuslineStyle::Modern {
        render_modern_statusline(pane, snapshot, grid, row, col_start, col_end, theme);
    } else {
        render_pane_statusline(pane, snapshot, grid, row, col_start, col_end, theme);
    }
}

#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
fn render_pane_statusline(
    pane: &PaneView<'_>,
    snapshot: &RenderSnapshot,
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
    let line_start_char = if buf_row < line_count(pane.rope) {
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
        let mode_clean = sanitize_text(&snapshot.mode);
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
        if let Some(reg) = snapshot.macro_recording {
            let rec_raw = format!(" REC @{reg} ");
            let rec_clean = sanitize_text(&rec_raw);
            col = write_span(
                grid,
                row,
                col,
                left_limit,
                rec_clean.as_ref(),
                theme.statusline_mode_fg,
                theme.statusline_replace_bg,
                CellModifiers::BOLD,
            );
        }
    }

    let raw_name = pane.file_name.map_or("[No Name]", |name| {
        snapshot
            .statusline
            .cwd
            .as_deref()
            .and_then(|cwd| Path::new(name).strip_prefix(cwd).ok()?.to_str())
            .unwrap_or(name)
    });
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

    if pane.active
        && let Some((view, _)) = &snapshot.debug
    {
        let at = (row, col + 1, left_limit);
        write_debug_status(view, at, grid, theme);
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

/// The color of what the debugger is doing.
fn debug_status_fg(view: Option<&DebugView>, theme: &UiTheme) -> Color {
    let failed = view.and_then(|view| view.stop.as_ref()?.problem.as_ref());
    match failed {
        Some(_) => theme.diagnostic_error_fg,
        None => theme.debug.stopped_fg,
    }
}

fn write_debug_status(
    view: &DebugView,
    (row, col, end): (u16, u16, u16),
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let (fg, bg) = (debug_status_fg(Some(view), theme), theme.statusline_bg);
    let _ = write_span(
        grid,
        row,
        col,
        end,
        &view.status,
        fg,
        bg,
        CellModifiers::NONE,
    );
}

/// Draws one window's statusline in the `modern` style (see [`crate::ui::statusline`]).
#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
pub(super) fn render_modern_statusline(
    pane: &PaneView<'_>,
    snapshot: &RenderSnapshot,
    grid: &mut CellGrid,
    row: u16,
    col_start: u16,
    col_end: u16,
    theme: &UiTheme,
) {
    if col_start >= col_end || row >= grid.height() {
        return;
    }
    let settings = &snapshot.statusline;
    let full_path = pane.file_name.map(|name| {
        let path = Path::new(name);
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
    let (line_text, cursor_byte) = if buf_row < line_count(pane.rope) {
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

    let search = pane.search_match_count;

    let newline_bytes = match pane.line_ending {
        LineEnding::Lf => 0,
        LineEnding::CrLf => pane.rope.len_lines().saturating_sub(1),
    };
    let input = ModernInput {
        width: col_end - col_start,
        active: pane.active,
        mode: &snapshot.mode,
        macro_recording: snapshot.macro_recording,
        icons: settings.icons,
        git_head: settings.git_head.as_deref().filter(|_| in_repo),
        diagnostics: pane.diagnostic_counts,
        git_counts: pane.git_counts,
        full_path: full_clean.as_deref(),
        relative_path: relative_clean.as_deref(),
        view: pane.view,
        debug: snapshot.debug.as_ref().map_or("", |(view, _)| &view.status),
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
            Role::Recording => (
                theme.statusline_mode_fg,
                theme.statusline_replace_bg,
                CellModifiers::BOLD,
            ),
            Role::Devinfo | Role::Fileinfo => (
                theme.statusline_devinfo_fg,
                theme.statusline_devinfo_bg,
                CellModifiers::NONE,
            ),
            Role::Debug => (
                debug_status_fg(snapshot.debug.as_ref().map(|(view, _)| view), theme),
                theme.statusline_bg,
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
