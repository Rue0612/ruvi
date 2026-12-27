//! The answers of a question asked in the chat (decision 0045), under its
//! text: one row each, with its key, and the keys that answer it.

use ruvi_core::chat::ChatRowKind;
use ruvi_core::chat::layout_cols::{LEAD_COLS, answer_row_width};
use ruvi_core::layout::Rect;
use ruvi_core::overlays::DialogChoice;

use crate::ui::grid::{CellGrid, CellModifiers};
use crate::ui::overlays::{put_spans, width};
use crate::ui::selection::{SELECTION_MARKER, SELECTION_MARKER_WIDTH, SELECTION_PADDING};
use crate::ui::{Color, PluginRole, UiTheme};

/// Cells after the key.
const END_PAD: usize = 1;
const HINT_ENTER: &str = "Enter answer";
const HINT_ENTERED: &str = "j/k move · Enter choose · Esc back";
const HINT_UNREAD: &str = "Read it from the top to answer";

/// What the user can do with a question in the chat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatCardState {
    /// Some of its text was not on the screen yet.
    Unread,
    /// Another message or the text box has the keys.
    Idle,
    /// It is selected, so its keys answer it.
    Selected,
    /// The user is choosing; the answer at this index is highlighted.
    Choosing(usize),
}

/// A question in the chat, as drawn.
#[derive(Clone, Copy, Debug)]
pub struct ChatCard<'a> {
    /// Its answers.
    pub choices: &'a [DialogChoice],
    /// What the user can do with it.
    pub state: ChatCardState,
}

/// Whether column `col` of a chat of width `cols`, counted from its left edge,
/// is on an answer.
#[must_use]
pub fn chat_card_hit(choices: &[DialogChoice], cols: u16, col: u16) -> bool {
    let from = usize::from(LEAD_COLS);
    (from..from + answer_row_width(choices, cols)).contains(&usize::from(col))
}

/// Draws `kind`, a row of `card` at screen row `row` of the chat's `area`.
pub(super) fn render_card_row(
    grid: &mut CellGrid,
    (row, area): (u16, Rect),
    kind: ChatRowKind,
    card: &ChatCard<'_>,
    bg: Color,
    theme: &UiTheme,
) {
    let room = usize::from(area.width.saturating_sub(LEAD_COLS));
    let col = area.col.saturating_add(LEAD_COLS);
    let muted = theme.plugin_fg(PluginRole::Muted);
    match kind {
        ChatRowKind::Hint => {
            let hint = match card.state {
                ChatCardState::Unread => HINT_UNREAD,
                ChatCardState::Idle | ChatCardState::Selected => HINT_ENTER,
                ChatCardState::Choosing(_) => HINT_ENTERED,
            };
            let hint = [(hint.to_owned(), muted, CellModifiers::NONE)];
            put_spans(grid, row, col, &hint, room, bg);
        }
        ChatRowKind::Answer {
            index,
            first,
            start,
            end,
        } => {
            let Some(choice) = card.choices.get(index) else {
                return;
            };
            let live = matches!(
                card.state,
                ChatCardState::Selected | ChatCardState::Choosing(_)
            );
            let (fg, key_fg) = if live {
                (theme.fg, theme.dialog_key_fg)
            } else {
                (muted, muted)
            };
            let chosen = live && card.state == ChatCardState::Choosing(index);
            let (marker, mods, bg) = if chosen {
                (
                    if first {
                        SELECTION_MARKER
                    } else {
                        SELECTION_PADDING
                    },
                    CellModifiers::BOLD,
                    theme.dialog_selected_bg,
                )
            } else {
                (SELECTION_PADDING, CellModifiers::NONE, bg)
            };
            let label = choice.label.get(start..end).unwrap_or("");
            let row_w = answer_row_width(card.choices, area.width);
            if first {
                let key = choice.shortcut.map(String::from).unwrap_or_default();
                let used = SELECTION_MARKER_WIDTH + width(label) + width(&key) + END_PAD;
                let gap = row_w.saturating_sub(used);
                let spans = [
                    (marker.to_owned(), theme.dialog_key_fg, mods),
                    (label.to_owned(), fg, mods),
                    (" ".repeat(gap), fg, CellModifiers::NONE),
                    (key, key_fg, CellModifiers::BOLD),
                    (" ".repeat(END_PAD), fg, CellModifiers::NONE),
                ];
                put_spans(grid, row, col, &spans, room, bg);
            } else {
                let used = SELECTION_MARKER_WIDTH + width(label);
                let pad = row_w.saturating_sub(used);
                let spans = [
                    (marker.to_owned(), theme.dialog_key_fg, mods),
                    (label.to_owned(), fg, mods),
                    (" ".repeat(pad), fg, CellModifiers::NONE),
                ];
                put_spans(grid, row, col, &spans, room, bg);
            }
        }
        _ => {}
    }
}
