//! The keys written at the foot of the file tree, read from the keymaps so
//! that a remapped key is shown.

use ruvi_modal::{Action, KeyScope, KeymapRegistry};

use super::{FileTree, PromptState};

/// The actions shown while browsing: command, default key, what it does.
const BROWSING: [(&str, &str, &str); 6] = [
    ("file_tree.activate", "<CR>", "open"),
    ("file_tree.create", "a", "new"),
    ("file_tree.rename", "r", "rename"),
    ("file_tree.delete", "d", "delete"),
    ("file_tree.filter", "/", "filter"),
    ("file_tree.close", "<Bslash>", "close"),
];

/// What the narrow key line of a sidebar keeps.
const SIDEBAR: [&str; 3] = ["open", "filter", "close"];

/// Keys of the browsing line, as they are written.
pub(super) type Hints = Vec<(String, &'static str)>;

pub(super) fn default_hints() -> Hints {
    BROWSING
        .iter()
        .map(|&(_, key, does)| (written(key), does))
        .collect()
}

/// A key's notation as a person reads it.
fn written(notation: &str) -> String {
    match notation {
        "<CR>" => "Enter".to_owned(),
        "<Bslash>" => "\\".to_owned(),
        other => other.to_owned(),
    }
}

impl FileTree {
    /// Takes the browsing keys from `registry`: the default key while it
    /// still does its action, else the first one that does.
    pub(super) fn read_hints(&mut self, registry: &KeymapRegistry) {
        let entries = registry.entries_for_scope(&KeyScope::Popup(self.float_id));
        self.hints = BROWSING
            .iter()
            .filter_map(|&(command, default, does)| {
                let mut keys = entries
                    .iter()
                    .filter(|e| matches!(&e.action, Action::Custom(c) if c.as_str() == command))
                    .map(|e| e.sequence.to_notation());
                let first = keys.next()?;
                let key = if first == default || keys.any(|key| key == default) {
                    default.to_owned()
                } else {
                    first
                };
                Some((written(&key), does))
            })
            .collect();
    }

    /// The keys of what is being done now.
    pub(super) fn key_line(&self) -> Vec<(&str, &str)> {
        match &self.prompt {
            Some(PromptState::Filter { .. }) if self.side.is_docked() => {
                vec![("Enter", "done"), ("Esc", "clear")]
            }
            Some(PromptState::Filter { .. }) => {
                vec![("Enter", "done"), ("Ctrl-n/p", "move"), ("Esc", "clear")]
            }
            Some(PromptState::Create { .. } | PromptState::Rename { .. }) => {
                vec![("Enter", "confirm"), ("Esc", "cancel")]
            }
            Some(PromptState::DeleteConfirm { .. }) => vec![("y", "trash"), ("n", "keep")],
            None => self
                .hints
                .iter()
                // A sidebar is narrow: the rest is in the right-click menu.
                .filter(|(_, does)| !self.side.is_docked() || SIDEBAR.contains(does))
                .map(|(key, does)| (key.as_str(), *does))
                .collect(),
        }
    }
}
