//! The key that says yes to a question, `[keymaps.dialog]`.

use super::{KeymapValue, RuviConfig};

/// The `[keymaps]` context of the choice dialog and the chat's questions.
pub const DIALOG_CONTEXT: &str = "dialog";
/// Its one action: pick the answer that says yes.
pub const APPROVE_ACTION: &str = "dialog.approve";
/// The approve key without one in `config.toml`. In a chat it copies, and
/// approves only on the selected open question.
pub const DEFAULT_APPROVE_KEY: char = 'y';
/// Keys that move or cancel in every question.
const TAKEN: [char; 3] = ['j', 'k', 'q'];

/// `keys` when it is one letter that can be the approve key.
#[must_use]
pub fn approve_letter(keys: &str) -> Option<char> {
    let mut chars = keys.chars();
    let (Some(letter), None) = (chars.next(), chars.next()) else {
        return None;
    };
    (letter.is_alphabetic() && !TAKEN.contains(&letter.to_ascii_lowercase())).then_some(letter)
}

/// Whether `value` binds the approve action.
#[must_use]
pub fn is_approve(value: &KeymapValue) -> bool {
    match value {
        KeymapValue::Action(action) | KeymapValue::Detailed { action, .. } => {
            action == APPROVE_ACTION
        }
        KeymapValue::Off(_) => false,
    }
}

impl RuviConfig {
    /// The key that picks the yes of a question.
    #[must_use]
    pub fn approve_key(&self) -> char {
        let keys = self.keymaps.contexts.get(DIALOG_CONTEXT);
        keys.into_iter()
            .flatten()
            .filter(|(_, value)| is_approve(value))
            .find_map(|(keys, _)| approve_letter(keys))
            .unwrap_or(DEFAULT_APPROVE_KEY)
    }
}
