//! What a plugin offers to do with a whole [`FlowLayout::Tree`] map, whatever
//! node is selected (decision 0111).

use std::collections::BTreeSet;

use super::card::FlowLayout;
use super::error::FlowError;
use super::session::FlowSession;
use super::types::{MAX_ACTION_LABEL_CHARS, MAX_FLOW_ACTIONS};
use super::validate::{sanitize_checked_single, sanitize_single_line};

/// One action of a whole map.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlowMapActionState {
    /// Action identifier returned to the plugin.
    pub id: String,
    /// What it does, as the menu says it.
    pub label: String,
    /// Fewer words for the bar under the map.
    pub hint: Option<String>,
    /// The key that runs it.
    pub key: Option<char>,
}

impl FlowMapActionState {
    /// What the bar under the map says it does.
    #[must_use]
    pub fn in_bar(&self) -> &str {
        self.hint.as_deref().unwrap_or(&self.label)
    }
}

impl FlowSession {
    /// The action of the whole map that `key` runs: the first one that asked
    /// for it.
    #[must_use]
    pub fn map_action_of(&self, key: char) -> Option<&FlowMapActionState> {
        self.map_actions.iter().find(|a| a.key == Some(key))
    }
}

/// Checks the actions of a whole map with `layout`: only a tree has them.
pub(super) fn validate_map_actions(
    raw: Vec<FlowMapActionState>,
    layout: FlowLayout,
) -> Result<Vec<FlowMapActionState>, FlowError> {
    if raw.is_empty() {
        return Ok(raw);
    }
    if layout != FlowLayout::Tree {
        return Err(FlowError::MapActionsOnCards);
    }
    if raw.len() > MAX_FLOW_ACTIONS {
        return Err(FlowError::TooManyMapActions);
    }
    let mut seen = BTreeSet::new();
    let checked = raw.into_iter().map(|action| {
        let id = sanitize_single_line(&action.id);
        if id.is_empty() || !seen.insert(id.clone()) {
            return Err(FlowError::InvalidId(id));
        }
        let short =
            |text: &str, field| sanitize_checked_single(text, field, MAX_ACTION_LABEL_CHARS);
        let hint = action.hint.map(|h| short(&h, "actions.hint")).transpose()?;
        Ok(FlowMapActionState {
            label: short(&action.label, "actions.label")?,
            hint: hint.filter(|h| !h.is_empty()),
            key: action.key.filter(char::is_ascii_alphanumeric),
            id,
        })
    });
    checked.collect()
}

#[cfg(test)]
#[path = "map_actions_tests.rs"]
mod tests;
