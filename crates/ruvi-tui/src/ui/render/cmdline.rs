//! Drawing of the command line and its Ex completion popup.

use super::*;

/// Draws the command line on `row` and its completion popup above it, and
/// returns the cursor position.
pub(super) fn render_cmdline(
    cmd: &ruvi_core::editor::CmdlineSnapshot,
    grid: &mut CellGrid,
    row: u16,
    theme: &UiTheme,
) -> (u16, u16) {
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
    if let Some(completion) = &cmd.completion {
        render_cmdline_completion(completion, &cmd.text, grid, row, theme);
    }
    (row, u16::try_from(cursor_col).unwrap_or(0))
}

/// Draws the Ex completion popup in the rows right above the command line,
/// left-aligned with the word being completed. Styled like the key hints
/// panel: panel background, key-colored labels, muted details.
fn render_cmdline_completion(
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
