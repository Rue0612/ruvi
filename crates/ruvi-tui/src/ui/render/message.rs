//! Drawing the message area: a status or error message on the command row,
//! or wrapped over the rows above it with the hit-enter or more prompt
//! (see [`ruvi_core::message_pager`]). Every row is sanitized before it
//! reaches the grid.

use ruvi_core::editor::RenderSnapshot;
use ruvi_core::message_pager::{
    MessageLayout, MessagePrompt, MessageSeverity, format_status_message,
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::write_span;
use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::render::UiTheme;
use crate::ui::sanitize::sanitize_text;

/// Maximum display columns reserved on the right side of the command row for
/// pending Normal/Visual/Operator-Pending keystrokes (`showcmd`).
const PENDING_CMD_MAX_COLS: usize = 12;

/// `message` laid out for a screen `cols` cells wide, measured after
/// sanitizing, exactly as the message area draws it.
#[must_use]
pub fn message_layout(message: &str, cols: u16) -> MessageLayout {
    MessageLayout::new(message, usize::from(cols), sanitize_text)
}

/// Foreground color for a status message severity.
const fn severity_fg(severity: MessageSeverity, theme: &UiTheme) -> Color {
    match severity {
        MessageSeverity::Info => theme.cmdline_fg,
        MessageSeverity::Warn => theme.diagnostic_warn_fg,
        MessageSeverity::Error => theme.diagnostic_error_fg,
    }
}

/// Draws the `:confirm` prompt on `row`, or else the status message and/or
/// right-aligned pending keys on the bottom rows. Returns where the cursor
/// waits when a prompt is shown.
pub(super) fn render_messages(
    snapshot: &RenderSnapshot,
    grid: &mut CellGrid,
    row: u16,
    theme: &UiTheme,
) -> Option<(u16, u16)> {
    if let Some(prompt) = &snapshot.confirm_prompt {
        render_message_row(prompt, theme.cmdline_fg, grid, row, grid.width(), theme);
        return None;
    }

    let pending_slot = snapshot
        .pending_cmd
        .as_deref()
        .and_then(|pending| pending_cmd_slot(pending, grid.width()));

    if let Some(message) = snapshot.status_msg.as_deref() {
        let display = format_status_message(
            message,
            snapshot.status_msg_severity,
            snapshot.status_msg_unread,
        );
        let layout = message_layout(&display, grid.width());
        let view = layout.view(snapshot.status_msg_top, usize::from(grid.height()));
        let msg_fg = severity_fg(snapshot.status_msg_severity, theme);
        if view.prompt != MessagePrompt::None {
            return render_message_area_view(&view, msg_fg, grid, theme);
        }
        let msg_limit = pending_slot
            .as_ref()
            .map_or(grid.width(), |&(_, start, _)| start.saturating_sub(1));
        if let Some(text) = view.rows.first() {
            render_message_row(text, msg_fg, grid, row, msg_limit, theme);
        } else {
            clear_message_row(grid, row, theme);
        }
        if let Some((text, start, end)) = pending_slot {
            let _ = write_span(
                grid,
                row,
                start,
                end,
                &text,
                theme.cmdline_fg,
                theme.cmdline_bg,
                CellModifiers::NONE,
            );
        }
        return None;
    }

    if let Some((view, _)) = snapshot.debug.as_ref().filter(|_| pending_slot.is_none()) {
        render_message_row(&view.hints, theme.gutter_fg, grid, row, grid.width(), theme);
    }
    if let Some((text, start, end)) = pending_slot {
        clear_message_row(grid, row, theme);
        let _ = write_span(
            grid,
            row,
            start,
            end,
            &text,
            theme.cmdline_fg,
            theme.cmdline_bg,
            CellModifiers::NONE,
        );
    }
    None
}

/// Computes `(sanitized_tail, start_col, end_col)` for right-aligned
/// `pending_cmd` within a bounded right-side slot on a row of `width` cells.
fn pending_cmd_slot(pending: &str, width: u16) -> Option<(String, u16, u16)> {
    if width == 0 {
        return None;
    }
    let clean = sanitize_text(pending);
    if clean.is_empty() {
        return None;
    }
    let right_margin = u16::from(width >= 3);
    let max_cols = usize::from(width.saturating_sub(right_margin)).min(PENDING_CMD_MAX_COLS);
    if max_cols == 0 {
        return None;
    }
    let mut kept = Vec::new();
    let mut used = 0usize;
    for g in clean.graphemes(true).rev() {
        let gw = UnicodeWidthStr::width(g);
        if gw == 0 {
            continue;
        }
        if used + gw > max_cols {
            break;
        }
        used += gw;
        kept.push(g);
    }
    if used == 0 {
        return None;
    }
    let text: String = kept.into_iter().rev().collect();
    let text_w = u16::try_from(used).ok()?;
    let end_col = width.saturating_sub(right_margin);
    let start_col = end_col.saturating_sub(text_w);
    Some((text, start_col, end_col))
}

/// Draws a multi-row `view` on the bottom rows in `msg_fg` (with prompt rows
/// in `theme.more_msg_fg`) and returns where the cursor waits when a prompt is
/// shown.
fn render_message_area_view(
    view: &ruvi_core::message_pager::MessageView<'_>,
    msg_fg: Color,
    grid: &mut CellGrid,
    theme: &UiTheme,
) -> Option<(u16, u16)> {
    let height = u16::try_from(view.height()).ok()?;
    let first_row = grid.height().checked_sub(height)?;
    let rows = view.rows.iter().map(|text| (text, msg_fg));
    let prompts = view
        .prompt_rows
        .iter()
        .map(|text| (text, theme.more_msg_fg));
    let mut cursor = None;
    for (row, (text, fg)) in (first_row..).zip(rows.chain(prompts)) {
        let end = render_message_row(text, fg, grid, row, grid.width(), theme);
        cursor = Some((row, end.min(grid.width().saturating_sub(1))));
    }
    if view.prompt == MessagePrompt::None {
        None
    } else {
        cursor
    }
}

/// Clears `row` to the message background.
fn clear_message_row(grid: &mut CellGrid, row: u16, theme: &UiTheme) {
    for col in 0..grid.width() {
        grid.set_cell_with_char(
            row,
            col,
            ' ',
            theme.cmdline_fg,
            theme.cmdline_bg,
            None,
            CellModifiers::NONE,
        );
    }
}

/// Clears `row` to the message background and draws `text` from column `0` up to
/// `max_col`. Returns the column after the text.
fn render_message_row(
    text: &str,
    fg: Color,
    grid: &mut CellGrid,
    row: u16,
    max_col: u16,
    theme: &UiTheme,
) -> u16 {
    clear_message_row(grid, row, theme);
    write_span(
        grid,
        row,
        0,
        max_col.min(grid.width()),
        sanitize_text(text).as_ref(),
        fg,
        theme.cmdline_bg,
        CellModifiers::NONE,
    )
}

#[cfg(test)]
mod contrast_tests {
    use super::super::theme::contrast_tests::{
        WCAG_AA_TEXT, WCAG_AAA_TEXT, assert_min_contrast, opaque_high_contrast,
    };
    use crate::ui::grid::Color;
    use crate::ui::render::UiTheme;

    #[test]
    fn status_message_severity_colors_meet_wcag_contrast_in_builtin_themes() {
        let mut mocha = UiTheme::catppuccin_mocha_transparent();
        mocha.cmdline_bg = Color::Rgb(30, 30, 46); // Catppuccin Mocha Base #1E1E2E
        let hc = opaque_high_contrast();

        for (name, theme, min_ratio) in [
            ("catppuccin-mocha status messages", &mocha, WCAG_AA_TEXT),
            ("high-contrast status messages", &hc, WCAG_AAA_TEXT),
        ] {
            let pairs = [
                (
                    "info (cmdline_fg on cmdline_bg)",
                    theme.cmdline_fg,
                    theme.cmdline_bg,
                ),
                (
                    "warn (diagnostic_warn_fg on cmdline_bg)",
                    theme.diagnostic_warn_fg,
                    theme.cmdline_bg,
                ),
                (
                    "error (diagnostic_error_fg on cmdline_bg)",
                    theme.diagnostic_error_fg,
                    theme.cmdline_bg,
                ),
                (
                    "prompt (more_msg_fg on cmdline_bg)",
                    theme.more_msg_fg,
                    theme.cmdline_bg,
                ),
            ];
            assert_min_contrast(name, &pairs, min_ratio);
        }
    }
}
