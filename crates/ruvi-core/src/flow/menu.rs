//! The menu of a card of an [`super::FlowLayout::Around`] map: everything
//! its node can do, with the key of each action.

use super::types::{FlowActionState, FlowNodeState};

/// One line of a [`CardMenu`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardMenuRow {
    /// Id of the action it runs.
    pub action: String,
    /// What it does.
    pub label: String,
    /// The key that runs it.
    pub key: Option<char>,
}

/// The open menu of one card. It keeps the lines it opened with, so an
/// update from the plugin never moves another action under the user's key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardMenu {
    /// Id of the card's node.
    pub node: String,
    /// Title of the card.
    pub title: String,
    /// The actions, in the plugin's order. Never empty.
    pub rows: Vec<CardMenuRow>,
    /// Index of the selected line.
    pub selected: usize,
}

impl CardMenu {
    /// The menu of `node`, with the keys that `has_key` lets an action have.
    /// `None` when the node has no actions.
    #[must_use]
    pub fn new(node: &FlowNodeState, has_key: impl Fn(char) -> bool) -> Option<Self> {
        let row = |action: &FlowActionState| CardMenuRow {
            action: action.id.clone(),
            label: action.label.clone(),
            key: action.key.filter(|key| has_key(*key)),
        };
        let rows: Vec<_> = node.actions.iter().map(row).collect();
        (!rows.is_empty()).then(|| Self {
            node: node.id.clone(),
            title: node.title.clone(),
            rows,
            selected: 0,
        })
    }

    /// Selects the next line, or the previous one, wrapping around like the
    /// answers of a dialog.
    pub fn step(&mut self, forward: bool) {
        let count = self.rows.len();
        let step = if forward { 1 } else { count - 1 };
        self.selected = (self.selected + step) % count;
    }

    /// The line `key` runs.
    #[must_use]
    pub fn row_of(&self, key: char) -> Option<usize> {
        self.rows.iter().position(|row| row.key == Some(key))
    }
}

#[cfg(test)]
#[path = "menu_tests.rs"]
mod tests;
