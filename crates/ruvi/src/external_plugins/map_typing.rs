//! The text box of a card in a map of cards, for an action that asks for a
//! line of text first (`input: true`). While it is open, it has the
//! keyboard, and it edits like the text box of a chat.

use ruvi_core::editor::EditorState;
use ruvi_core::flow::{CardMenu, CardTyping};
use ruvi_modal::KeyPress;

use super::docked_keys::{InputKey, input_key};
use super::flow::PluginFlows;
use super::host_ui::PluginUi;
use super::map_tab::MapTabs;

/// The keys of the text box, and what they do.
const TYPING_KEYS: [(&str, &str); 2] = [("<CR>", "send"), ("<Esc>", "cancel")];

/// What is open over a map, for one of its cards.
#[derive(Clone, Debug)]
pub(super) enum OverCard {
    /// Everything the card can do.
    Menu(CardMenu),
    /// The text one of its actions asked for.
    Typing(CardTyping),
}

impl OverCard {
    /// Id of the card's node.
    fn node(&self) -> &str {
        match self {
            Self::Menu(menu) => &menu.node,
            Self::Typing(typing) => &typing.node,
        }
    }
}

/// The keys shown under the cards while a text box is open.
pub(super) fn typing_keys() -> Vec<(String, String)> {
    let owned = |(key, does): (&str, &str)| (key.to_owned(), does.to_owned());
    TYPING_KEYS.map(owned).to_vec()
}

impl MapTabs {
    /// Closes each menu and text box whose card is gone.
    pub(super) fn drop_old_boxes(&mut self, flows: &PluginFlows) {
        for tab in &mut self.tabs {
            let session = flows.sessions().iter().find(|s| s.id == tab.flow);
            tab.over.take_if(|over| {
                !session.is_some_and(|s| s.nodes.iter().any(|n| n.id == over.node()))
            });
        }
    }

    /// What is open over the map in the active tab, when it is a text box.
    fn typing_mut(&mut self, editor: &EditorState) -> Option<&mut Option<OverCard>> {
        let here = editor.active_tab_id();
        let tab = self.tabs.iter_mut().find(|t| t.tab == here)?;
        matches!(tab.over, Some(OverCard::Typing(_))).then_some(&mut tab.over)
    }
}

impl PluginUi {
    /// Runs action `action` of the active card of flow `flow`, whose map is
    /// the active tab. One that asks for text opens its text box.
    pub(super) fn run_card_action(&mut self, flow: u64, action: &str, editor: &EditorState) {
        let sessions = self.flows.sessions();
        let session = sessions.iter().find(|s| s.id == flow);
        let node = session.and_then(|s| s.active());
        let Some(typing) = node.and_then(|n| CardTyping::new(n, action)) else {
            self.flows.trigger(flow, action);
            return;
        };
        let here = editor.active_tab_id();
        if let Some(tab) = self.maps.tabs.iter_mut().find(|t| t.tab == here) {
            tab.over = Some(OverCard::Typing(typing));
        }
    }

    /// Whether a text box is open over the map in the active tab.
    pub(super) fn typing_here(&mut self, editor: &EditorState) -> bool {
        self.maps.typing_mut(editor).is_some()
    }

    /// Feeds `key` to the text box of the active tab's map. It takes every
    /// key. Returns whether one was open.
    pub(crate) fn typing_key(&mut self, key: KeyPress, editor: &EditorState) -> bool {
        self.maps.drop_old_boxes(&self.flows);
        let flow = self.maps.flow_in(editor.active_tab_id());
        let Some(open) = self.maps.typing_mut(editor) else {
            return false;
        };
        let Some(OverCard::Typing(typing)) = open else {
            return false;
        };
        match input_key(key) {
            InputKey::Submit => {
                if let (Some(flow), Some(text)) = (flow, typing.text()) {
                    let to = (typing.node.as_str(), typing.action.as_str());
                    self.flows.send_text(flow, to, text);
                    *open = None;
                }
            }
            InputKey::Leave => *open = None,
            InputKey::Move(edit) | InputKey::Edit(edit) => edit(&mut typing.input),
            // One line, so a key that starts another does nothing.
            InputKey::Insert('\n') | InputKey::Ignore => {}
            InputKey::Insert(ch) => typing.insert(ch.encode_utf8(&mut [0; 4])),
        }
        true
    }

    /// Pastes `text` into the text box of the active tab's map. Returns
    /// whether one was open.
    pub(crate) fn typing_paste(&mut self, text: &str, editor: &EditorState) -> bool {
        let Some(Some(OverCard::Typing(typing))) = self.maps.typing_mut(editor) else {
            return false;
        };
        typing.insert(text);
        true
    }
}

#[cfg(test)]
#[path = "map_typing_tests.rs"]
mod tests;
