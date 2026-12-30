//! Drawing the message area: a status or error message on the command row,
//! or in a box over the rows above it (see [`ruvi_core::message_pager`]), and
//! the question of `:s///c`. Every row is sanitized before it reaches the grid.

use ruvi_core::editor::{RenderSnapshot, ReplaceQuestion};
use ruvi_core::layout::Rect;
use ruvi_core::message_pager::{
    MessageLayout, MessagePrompt, MessageSeverity, MessageView, format_status_message,
};
use ruvi_core::visible_text::visible_text;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::write_span;
use crate::ui::block::{Block, KeyHint, RIGHT_PAD, TEXT_AT, draw_block, put_head, tint_bar};
use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::render::{PluginRole, UiTheme};
use crate::ui::sanitize::sanitize_text;

/// Maximum display columns reserved on the right side of the command row for
/// pending Normal/Visual/Operator-Pending keystrokes (`showcmd`).
const PENDING_CMD_MAX_COLS: usize = 12;

/// Keys of a message that is shown whole, or of its last page.
const LAST_PAGE_KEYS: &[KeyHint] = &[("Enter", "continue"), (":", "type a command")];
/// Keys of a page with more under it.
const MORE_KEYS: &[KeyHint] = &[
    ("Space", "next page"),
    ("b", "back"),
    ("j", "down"),
    ("k", "up"),
    ("q", "close"),
];
/// What answers the question about one match of `:s///c`.
const REPLACE_KEYS: &[KeyHint] = &[
    ("y", "replace"),
    ("n", "skip"),
    ("a", "replace all"),
    ("l", "replace and stop"),
    ("q", "stop"),
];
/// Rows of that question.
const REPLACE_ROWS: u16 = 2;

/// `message` laid out for a screen `cols` cells wide, measured after
/// sanitizing, exactly as the message area draws it.
#[must_use]
pub fn message_layout(message: &str, cols: u16) -> MessageLayout {
    MessageLayout::new(
        message,
        usize::from(cols),
        usize::from(TEXT_AT + RIGHT_PAD),
        sanitize_text,
    )
}

/// Plugin color role for a status message severity (`None` for `Info`).
const fn severity_role(severity: MessageSeverity) -> Option<PluginRole> {
    match severity {
        MessageSeverity::Info => None,
        MessageSeverity::Warn => Some(PluginRole::Warn),
        MessageSeverity::Error => Some(PluginRole::Error),
    }
}

/// Foreground color for a status message severity on the command row.
const fn severity_fg(severity: MessageSeverity, theme: &UiTheme) -> Color {
    match severity_role(severity) {
        Some(role) => theme.plugin_fg(role),
        None => theme.cmdline_fg,
    }
}

/// Draws the `:confirm` prompt or the question of `:s///c`, or else the
/// status message and/or right-aligned pending keys, on the bottom rows
/// ending at `row`. Returns whether a box there takes the cursor away from
/// the text.
pub(super) fn render_messages(
    snapshot: &RenderSnapshot,
    grid: &mut CellGrid,
    row: u16,
    theme: &UiTheme,
) -> bool {
    if let Some(prompt) = &snapshot.confirm_prompt {
        render_message_row(prompt, theme.cmdline_fg, grid, row, grid.width(), theme);
        return false;
    }
    if let Some(question) = &snapshot.replace_question {
        render_replace_question(question, grid, theme);
        return false;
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
        if view.prompt != MessagePrompt::None {
            render_message_box(&view, snapshot.status_msg_severity, grid, theme);
            return true;
        }
        let msg_fg = severity_fg(snapshot.status_msg_severity, theme);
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
        return false;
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
    false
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

/// Draws `view` in a box over the bottom rows.
fn render_message_box(
    view: &MessageView<'_>,
    severity: MessageSeverity,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let role = severity_role(severity);
    let block = Block {
        role,
        keys: match view.prompt {
            MessagePrompt::More => MORE_KEYS,
            MessagePrompt::None | MessagePrompt::HitEnter => LAST_PAGE_KEYS,
        },
        airy: view.airy,
        ..Block::default()
    };
    let (_, height) = block.size(0, view.rows.len());
    let content = draw_block(grid, bottom_rows(grid, height), &block, theme);
    let fg = role.map_or(theme.float_fg, |r| theme.plugin_fg(r));
    let end = content.col.saturating_add(content.width);
    let rows = content.row..content.row.saturating_add(content.height);
    for (row, text) in rows.zip(view.rows) {
        let bg = theme.block_bg();
        write_span(
            grid,
            row,
            content.col,
            end,
            text,
            fg,
            bg,
            CellModifiers::NONE,
        );
    }
}

/// Draws the question about one match over the statusline and the command
/// row, where it covers no text.
fn render_replace_question(question: &ReplaceQuestion, grid: &mut CellGrid, theme: &UiTheme) {
    let area = bottom_rows(grid, REPLACE_ROWS);
    let block = Block {
        keys: REPLACE_KEYS,
        ..Block::default()
    };
    draw_block(grid, area, &block, theme);
    tint_bar(grid, area, theme.float_border_fg, theme);
    if area.height < REPLACE_ROWS {
        return;
    }
    let title = format!("Replace with \"{}\"?", visible_text(&question.replacement));
    let count = format!("{}/{}", question.at, question.total);
    let room = usize::from(area.width.saturating_sub(TEXT_AT + RIGHT_PAD));
    let at = (area.row, area.col + TEXT_AT);
    put_head(grid, at, (&title, &count), room, theme.float_fg, theme);
}

/// The last `height` rows of the screen, or all of them.
fn bottom_rows(grid: &CellGrid, height: u16) -> Rect {
    let height = height.min(grid.height());
    Rect {
        row: grid.height() - height,
        col: 0,
        width: grid.width(),
        height,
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
