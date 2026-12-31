//! The answers of a question asked in the chat (decision 0045), under its
//! text: one row each, with its key, and the keys that answer it.

use ruvi_core::chat::ChatRowKind;
use ruvi_core::chat::layout_cols::{LEAD_COLS, answer_key_gap};
use ruvi_core::layout::Rect;
use ruvi_core::overlays::DialogChoice;

use crate::ui::block::{KeyHint, put_keys_in};
use crate::ui::block_row::{BlockRow, select_care_row};
use crate::ui::grid::{CellGrid, CellModifiers};
use crate::ui::overlays::width;
use crate::ui::{Color, PluginRole, UiTheme};

const KEYS_IDLE: &[KeyHint] = &[("Enter", "answer")];
const KEYS_CHOOSING: &[KeyHint] = &[("j/k", "move"), ("Enter", "choose"), ("Esc", "back")];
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

/// Columns of the widest key.
fn key_cols(choices: &[DialogChoice]) -> usize {
    let key = |c: &DialogChoice| c.shortcut.map_or(0, |s| width(&s.to_string()));
    choices.iter().map(key).max().unwrap_or(0)
}

/// Draws `kind`, a row of `card` at screen row `row` of the chat's `area`:
/// each key before its answer, wrapping long labels across continuation rows,
/// and the chosen row filled across the chat. `look` has the colors of the
/// message, and `care` is its bar when the question needs care.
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
    match kind {
        ChatRowKind::Hint => {
            let said = match card.state {
                ChatCardState::Unread => HINT_UNREAD,
                ChatCardState::Idle | ChatCardState::Selected => {
                    return put_keys_in(grid, (row, col), KEYS_IDLE, room, look, theme);
                }
                ChatCardState::Choosing(_) => {
                    return put_keys_in(grid, (row, col), KEYS_CHOOSING, room, look, theme);
                }
            };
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
            let live = matches!(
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
            let label = choice.label.get(start..end).unwrap_or("");
            let gap = answer_key_gap(card.choices, area.width);
            let kcols = key_cols(card.choices);
            if first {
                let key = choice.shortcut.map(String::from).unwrap_or_default();
                let pad = kcols.saturating_sub(width(&key)) + gap;
                let spans = [
                    (key, key_fg, CellModifiers::BOLD),
                    (" ".repeat(pad), fg, CellModifiers::NONE),
                    (label.to_owned(), fg, mods),
                ];
                look.put(grid, (row, col), &spans, room);
            } else {
                let indent = kcols + gap;
                let spans = [
                    (" ".repeat(indent), fg, CellModifiers::NONE),
                    (label.to_owned(), fg, mods),
                ];
                look.put(grid, (row, col), &spans, room);
            }
        }
        _ => {}
    }
}
