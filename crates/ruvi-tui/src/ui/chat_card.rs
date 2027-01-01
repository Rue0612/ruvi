//! The answers of a question asked in the chat (decision 0045), under its
//! text: each after its key, in as many rows as it needs, and the keys that
//! answer it.

use ruvi_core::chat::ChatRowKind;
use ruvi_core::chat::layout_cols::{LEAD_COLS, answer_indent, answers_fit};
use ruvi_core::layout::Rect;
use ruvi_core::overlays::DialogChoice;

use crate::ui::block::{KeyHint, put_keys_in};
use crate::ui::block_row::{BlockRow, select_care_row};
use crate::ui::grid::{CellGrid, CellModifiers};
use crate::ui::overlays::width;
use crate::ui::{Color, PluginRole, UiTheme};

const KEYS_IDLE: &[KeyHint] = &[("Enter", "answer")];
const KEYS_CHOOSING: &[KeyHint] = &[("j/k", "move"), ("Enter", "choose"), ("Esc", "back")];
/// What to do before it takes an answer, and the same in few cells.
const HINT_UNREAD: [&str; 2] = ["Read it from the top to answer", "Read it all"];
const HINT_NARROW: [&str; 2] = ["Widen the window to answer", "Widen"];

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

/// Draws `kind`, a row of `card` at screen row `row` of the chat's `area`:
/// each key before its answer, and the rows of the chosen one filled across
/// the chat.
/// `look` has the colors of the message, and `care` is its bar when the
/// question needs care.
pub(super) fn render_card_row(
    grid: &mut CellGrid,
    (row, area): (u16, Rect),
    kind: ChatRowKind,
    card: &ChatCard<'_>,
    (look, care): (BlockRow, Option<Color>),
    theme: &UiTheme,
) {
    let room = usize::from(area.width.saturating_sub(LEAD_COLS));
    let col = area.col.saturating_add(LEAD_COLS);
    let muted = theme.plugin_fg(PluginRole::Muted);
    let fits = answers_fit(card.choices, area.width);
    match kind {
        ChatRowKind::Hint => {
            let said = match card.state {
                _ if !fits => HINT_NARROW,
                ChatCardState::Unread => HINT_UNREAD,
                ChatCardState::Idle | ChatCardState::Selected => {
                    return put_keys_in(grid, (row, col), KEYS_IDLE, room, look, theme);
                }
                ChatCardState::Choosing(_) => {
                    return put_keys_in(grid, (row, col), KEYS_CHOOSING, room, look, theme);
                }
            };
            let [long, short] = said;
            let said = if width(long) <= room { long } else { short };
            let said = [(said.to_owned(), muted, CellModifiers::NONE)];
            look.put(grid, (row, col), &said, room);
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
            let Some(piece) = choice.label.get(start..end) else {
                return;
            };
            let live = fits
                && matches!(
                    card.state,
                    ChatCardState::Selected | ChatCardState::Choosing(_)
                );
            let (fg, key_fg) = if live {
                (theme.fg, theme.dialog_key_fg)
            } else {
                (muted, muted)
            };
            let (look, mods) = if live && card.state == ChatCardState::Choosing(index) {
                let line = Rect {
                    row,
                    height: 1,
                    ..area
                };
                let chosen = select_care_row(grid, row, line, care, theme);
                (chosen, CellModifiers::BOLD)
            } else {
                (look, CellModifiers::NONE)
            };
            let key = choice.shortcut.filter(|_| first).map(String::from);
            let key = key.unwrap_or_default();
            let pad = answer_indent(card.choices).saturating_sub(width(&key));
            let spans = [
                (key, key_fg, CellModifiers::BOLD),
                (" ".repeat(pad), fg, CellModifiers::NONE),
                (piece.to_owned(), fg, mods),
            ];
            look.put(grid, (row, col), &spans, room);
        }
        _ => {}
    }
}
