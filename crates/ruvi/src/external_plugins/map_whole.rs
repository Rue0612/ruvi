//! What a plugin offers to do with a whole map (decision 0111): its keys, and
//! what the bar under the map and the right-click menu say. Only a `tree` map
//! has these; a map of cards has the actions of each card.

use ruvi_core::editor::EditorState;
use ruvi_core::flow::{FlowMapActionState, FlowSession};
use ruvi_modal::keymap_spec::MAP_FILETYPE;
use ruvi_modal::{KeyCode, KeyPress, KeyScope, KeymapRegistry, Mode};

use super::arrivals::review_of;
use super::host_ui::PluginUi;
use super::map_cards::is_cards;
use super::right_click::{MenuRun, Offered, OfferedGroup};

/// Heading of the actions of a review's map in the menu.
const REVIEW: &str = "Review";

/// The characters that start a key of the user's `[keymaps.map]`. The map
/// keeps them, so no plugin can take one.
pub(super) fn kept_keys(registry: &KeymapRegistry) -> Vec<char> {
    let scope = KeyScope::ModeFiletype {
        mode: Mode::Normal,
        filetype: MAP_FILETYPE.into(),
    };
    let entries = registry.entries_for_scope(&scope);
    let first = entries.iter().filter_map(|e| e.sequence.0.first());
    first
        .filter_map(|key| plain_char(key.normalized()))
        .collect()
}

/// The character `key` types, with neither Ctrl nor Alt.
const fn plain_char(key: KeyPress) -> Option<char> {
    match key.code {
        KeyCode::Char(ch) if !key.modifiers.ctrl && !key.modifiers.alt => Some(ch),
        _ => None,
    }
}

/// The key that runs `action`: none when the map keeps it, or when an action
/// before it asked for the same one.
fn key_of(action: &FlowMapActionState, session: &FlowSession, kept: &[char]) -> Option<char> {
    let key = action.key.filter(|key| !kept.contains(key))?;
    let first = session.map_action_of(key)?;
    (first.id == action.id).then_some(key)
}

/// The keys of the actions of the map of `session`, and what the bar says
/// that each does.
pub(super) fn bar_keys<'a>(session: &'a FlowSession, kept: &[char]) -> Vec<(String, &'a str)> {
    let actions = session.map_actions.iter();
    actions
        .filter_map(|a| Some((key_of(a, session, kept)?.to_string(), a.in_bar())))
        .collect()
}

/// The group of the right-click menu with the actions of the map of
/// `session`, when it has any.
pub(super) fn menu_group(session: &FlowSession, kept: &[char]) -> Option<OfferedGroup> {
    let offered = session.map_actions.iter().map(|action| Offered {
        label: action.label.clone(),
        key: key_of(action, session, kept).map_or_else(String::new, String::from),
        run: MenuRun::OnMap {
            flow: session.id,
            action: action.id.clone(),
        },
    });
    let offered: Vec<_> = offered.collect();
    let heading = review_of(session).map_or_else(|| session.title.clone(), |_| REVIEW.to_owned());
    (!offered.is_empty()).then(|| (Some(heading).filter(|h| !h.is_empty()), offered))
}

impl PluginUi {
    /// Runs the action of the whole map in the active tab that has `key`, in
    /// Normal mode with no keys pending. While a node's code shows in place
    /// of the map, the keys are the code's. Returns whether one has it.
    pub(crate) fn whole_map_key(
        &mut self,
        key: KeyPress,
        editor: &EditorState,
        registry: &KeymapRegistry,
    ) -> bool {
        let tab = editor.active_tab_id();
        let Some(flow) = self.maps.flow_in(tab) else {
            return false;
        };
        if self.maps.code_in(tab).is_some() {
            return false;
        }
        let mut sessions = self.flows.sessions().iter();
        let session = sessions.find(|s| s.id == flow && !is_cards(s));
        let pressed = plain_char(key.normalized());
        let action = session.zip(pressed).and_then(|(s, ch)| s.map_action_of(ch));
        let Some(action) =
            action.filter(|a| a.key.is_some_and(|k| !kept_keys(registry).contains(&k)))
        else {
            return false;
        };
        let action = action.id.clone();
        self.flows.trigger_on_map(flow, &action);
        true
    }
}

#[cfg(test)]
#[path = "map_whole_tests.rs"]
mod tests;
