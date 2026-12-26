//! Drawing the message area: a status or error message on the command row,
//! or wrapped over the rows above it with the hit-enter or more prompt
//! (see [`ruvi_core::message_pager`]). Every row is sanitized before it
//! reaches the grid.

use ruvi_core::editor::RenderSnapshot;
use ruvi_core::message_pager::{
    MessageLayout, MessagePrompt, MessageSeverity, format_status_message,
};

use super::write_span;
use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::render::UiTheme;
use crate::ui::sanitize::sanitize_text;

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

/// Draws the `:confirm` prompt on `row`, or else the status message on the
/// bottom rows. Returns where the cursor waits when a prompt is shown.
pub(super) fn render_messages(
    snapshot: &RenderSnapshot,
    grid: &mut CellGrid,
    row: u16,
    theme: &UiTheme,
) -> Option<(u16, u16)> {
    if let Some(prompt) = &snapshot.confirm_prompt {
        render_message_row(prompt, theme.cmdline_fg, grid, row, theme);
        None
    } else {
        let message = snapshot.status_msg.as_deref()?;
        render_message_area(
            message,
            snapshot.status_msg_severity,
            snapshot.status_msg_unread,
            snapshot.status_msg_top,
            grid,
            theme,
        )
    }
}

/// Draws `message` on the bottom rows in its severity color with an accessible
/// severity cue and optional unread badge, its more-prompt page starting at
/// message row `top`. Returns where the cursor waits when a prompt is shown.
fn render_message_area(
    message: &str,
    severity: MessageSeverity,
    unread_more: usize,
    top: usize,
    grid: &mut CellGrid,
    theme: &UiTheme,
) -> Option<(u16, u16)> {
    let display = format_status_message(message, severity, unread_more);
    let layout = message_layout(&display, grid.width());
    let view = layout.view(top, usize::from(grid.height()));
    let height = u16::try_from(view.height()).ok()?;
    let first_row = grid.height().checked_sub(height)?;
    let msg_fg = severity_fg(severity, theme);
    let rows = view.rows.iter().map(|text| (text, msg_fg));
    let prompts = view
        .prompt_rows
        .iter()
        .map(|text| (text, theme.more_msg_fg));
    let mut cursor = None;
    for (row, (text, fg)) in (first_row..).zip(rows.chain(prompts)) {
        let end = render_message_row(text, fg, grid, row, theme);
        cursor = Some((row, end.min(grid.width().saturating_sub(1))));
    }
    if view.prompt == MessagePrompt::None {
        None
    } else {
        cursor
    }
}

/// Clears `row` to the message background and draws `text` from its first
/// column. Returns the column after the text.
fn render_message_row(
    text: &str,
    fg: Color,
    grid: &mut CellGrid,
    row: u16,
    theme: &UiTheme,
) -> u16 {
    let width = grid.width();
    for col in 0..width {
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
    write_span(
        grid,
        row,
        0,
        width,
        sanitize_text(text).as_ref(),
        fg,
        theme.cmdline_bg,
        CellModifiers::NONE,
    )
}
