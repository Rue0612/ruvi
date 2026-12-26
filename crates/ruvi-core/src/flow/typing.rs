//! The text box of a card of an [`super::FlowLayout::Around`] map, for an
//! action that asks for a line of text first.

use super::types::{FlowNodeState, MAX_INPUT_CHARS};
use crate::text_input::TextInput;

/// An open text box. It keeps the card and action it opened for, so an
/// update from the plugin never sends the text somewhere else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardTyping {
    /// Id of the card's node.
    pub node: String,
    /// Who gets the text: the heading the action is under, else the card.
    pub title: String,
    /// Id of the action that gets the text.
    pub action: String,
    /// What the action does.
    pub label: String,
    /// Shown while nothing is typed.
    pub placeholder: String,
    /// The text and its cursor. Never more than one line.
    pub input: TextInput,
}

impl CardTyping {
    /// The text box of action `action` of `node`. `None` when the node has
    /// no such action, or one that asks for no text.
    #[must_use]
    pub fn new(node: &FlowNodeState, action: &str) -> Option<Self> {
        let mut actions = node.actions.iter();
        let action = actions.find(|a| a.id == action && a.input)?;
        Some(Self {
            node: node.id.clone(),
            title: action.section.as_ref().unwrap_or(&node.title).clone(),
            action: action.id.clone(),
            label: action.label.clone(),
            placeholder: action.placeholder.clone().unwrap_or_default(),
            input: TextInput::default(),
        })
    }

    /// Inserts `text` at the cursor, as far as it fits. A line break in it
    /// becomes a space.
    pub fn insert(&mut self, text: &str) {
        let room = MAX_INPUT_CHARS.saturating_sub(self.input.text().chars().count());
        let one_line = text.trim_end().lines().collect::<Vec<_>>().join(" ");
        let text = if text.contains(['\n', '\r']) {
            one_line
        } else {
            text.to_owned()
        };
        let fits: String = text.chars().take(room).collect();
        self.input.insert(&fits.replace('\r', " "));
    }

    /// The text to send, or `None` when there is none.
    #[must_use]
    pub fn text(&self) -> Option<&str> {
        let text = self.input.text();
        (!text.trim().is_empty()).then_some(text)
    }
}

#[cfg(test)]
#[path = "typing_tests.rs"]
mod tests;
