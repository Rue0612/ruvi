//! The line over a docked input that says what its next messages are about,
//! and the key that drops it (decision 0141).

use ruvi_core::layout::Rect;

use crate::ui::grid::{CellGrid, CellModifiers};
use crate::ui::overlays::{put_spans, spans_width};
use crate::ui::{PluginRole, UiTheme};

/// What the line says (plugin text).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubjectLine {
    /// What the subject is, such as `GOAL`.
    pub label: String,
    /// Its name.
    pub text: String,
    /// What dropping it does.
    pub without: String,
}

/// The bar at the left, as in the user's messages.
const BAR: &str = "▎";
/// Before the subject.
const ABOUT: &str = "About ";
/// The key that drops it.
const DROP_KEY: &str = "Backspace";
/// Columns before the text: the bar and a space.
const LEAD_COLS: u16 = 2;
/// Columns after the text.
const END_COLS: u16 = 1;
/// Least columns between the name and the key.
const KEY_GAP: usize = 2;

/// Draws `line` in the first row of `area`. Without room for both, the key
/// goes first, and then the name is cut.
pub(super) fn render_subject(line: &SubjectLine, area: Rect, grid: &mut CellGrid, theme: &UiTheme) {
    let bg = theme.chat_panel_bg();
    let accent = theme.plugin_fg(PluginRole::Accent);
    let muted = theme.plugin_fg(PluginRole::Muted);
    for col in area.col..area.col + area.width {
        grid.set_cell(area.row, col, " ", theme.fg, bg, None, CellModifiers::NONE);
    }
    let bar = [(BAR.to_owned(), accent, CellModifiers::NONE)];
    put_spans(grid, area.row, area.col, &bar, area.width.into(), bg);
    let name = [
        (ABOUT.to_owned(), muted, CellModifiers::NONE),
        (format!("{} ", line.label), accent, CellModifiers::BOLD),
        (line.text.clone(), theme.fg, CellModifiers::BOLD),
    ];
    let key = [
        (
            DROP_KEY.to_owned(),
            theme.plugin_fg(PluginRole::Key),
            CellModifiers::NONE,
        ),
        (format!(" {}", line.without), muted, CellModifiers::NONE),
    ];
    let col = area.col + LEAD_COLS;
    let room = usize::from(area.width.saturating_sub(LEAD_COLS + END_COLS));
    if room == 0 {
        return;
    }
    put_spans(grid, area.row, col, &name, room, bg);
    let before_key = room.checked_sub(spans_width(&key));
    if let Some(at) = before_key
        && at >= spans_width(&name) + KEY_GAP
        && let Ok(at) = u16::try_from(at)
    {
        put_spans(grid, area.row, col + at, &key, room, bg);
    }
}

#[cfg(test)]
#[path = "docked_subject_tests.rs"]
mod tests;
