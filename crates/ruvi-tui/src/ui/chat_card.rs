//! The answers of a question asked in the chat (decision 0045), under its
//! text: one row each, with its key, and the keys that answer it.

use ruvi_core::chat::ChatRowKind;
use ruvi_core::chat::layout_cols::LEAD_COLS;
use ruvi_core::layout::Rect;
use ruvi_core::overlays::DialogChoice;

use crate::ui::grid::{CellGrid, CellModifiers};
use crate::ui::overlays::{put_spans, width};
use crate::ui::selection::{SELECTION_MARKER, SELECTION_MARKER_WIDTH, SELECTION_PADDING};
use crate::ui::{Color, PluginRole, UiTheme};

/// Cells between an answer and its key, and after the key.
const KEY_GAP: usize = 4;
/// Cells after the key.
const END_PAD: usize = 1;
const HINT_ENTER: &str = "Enter answer";
const HINT_ENTERED: &str = "j/k move · Enter choose · Esc back";
const HINT_UNREAD: &str = "Read it from the top to answer";
const HINT_NARROW: &str = "Widen the window to answer";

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

/// Cells an answer's row takes: the widest answer, its marker and its key.
fn row_width(choices: &[DialogChoice]) -> usize {
    let label = choices.iter().map(|c| width(&c.label)).max().unwrap_or(0);
    let key = |c: &DialogChoice| c.shortcut.map_or(0, |s| width(&s.to_string()));
    let key = choices.iter().map(key).max().unwrap_or(0);
    SELECTION_MARKER_WIDTH + label + KEY_GAP + key + END_PAD
}

/// Whether a chat `cols` cells wide shows every answer whole.
#[must_use]
pub fn chat_card_fits(choices: &[DialogChoice], cols: u16) -> bool {
    row_width(choices) <= usize::from(cols.saturating_sub(LEAD_COLS))
}

/// Whether column `col` of a chat, counted from its left edge, is on an answer.
#[must_use]
pub fn chat_card_hit(choices: &[DialogChoice], col: u16) -> bool {
    let from = usize::from(LEAD_COLS);
    (from..from + row_width(choices)).contains(&usize::from(col))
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
    let fits = chat_card_fits(card.choices, area.width);
    match kind {
        ChatRowKind::Hint => {
            let hint = match card.state {
                _ if !fits => HINT_NARROW,
                ChatCardState::Unread => HINT_UNREAD,
                ChatCardState::Idle | ChatCardState::Selected => HINT_ENTER,
                ChatCardState::Choosing(_) => HINT_ENTERED,
            };
            let hint = [(hint.to_owned(), muted, CellModifiers::NONE)];
            put_spans(grid, row, col, &hint, room, bg);
        }
        ChatRowKind::Answer(index) => {
            let Some(choice) = card.choices.get(index) else {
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
            let chosen = live && card.state == ChatCardState::Choosing(index);
            let (marker, mods, bg) = if chosen {
                (
                    SELECTION_MARKER,
                    CellModifiers::BOLD,
                    theme.dialog_selected_bg,
                )
            } else {
                (SELECTION_PADDING, CellModifiers::NONE, bg)
            };
            let key = choice.shortcut.map(String::from).unwrap_or_default();
            let used = SELECTION_MARKER_WIDTH + width(&choice.label) + width(&key) + END_PAD;
            let gap = row_width(card.choices).saturating_sub(used);
            let spans = [
                (marker.to_owned(), theme.dialog_key_fg, mods),
                (choice.label.clone(), fg, mods),
                (" ".repeat(gap), fg, CellModifiers::NONE),
                (key, key_fg, CellModifiers::BOLD),
                (" ".repeat(END_PAD), fg, CellModifiers::NONE),
            ];
            put_spans(grid, row, col, &spans, room, bg);
        }
        _ => {}
    }
}
