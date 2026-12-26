//! The menu of a card (`map.actions`) in a map of cards: everything the
//! card can do. While it is open, it has the keyboard.

use ruvi_core::editor::EditorState;
use ruvi_core::flow::CardMenu;
use ruvi_core::overlays::DialogInput;
use ruvi_modal::KeyPress;
use ruvi_tui::ui::flow::{CardMenuHit, hit_test_card_menu};

use super::flow::PluginFlows;
use super::host_ui::PluginUi;
use super::map_tab::{MapTabs, canvas_size, layout_here, map_area};
use crate::app::dialog::input_for_key;

/// Told when the selected card has no actions.
const NO_ACTIONS: &str = "This card has no actions";
/// The keys of the menu itself, and what they do.
const MENU_KEYS: [(&str, &str); 3] = [("jk", "move"), ("<CR>", "choose"), ("<Esc>", "close")];

/// The keys shown under the cards while a menu is open.
pub(super) fn menu_keys() -> Vec<(String, String)> {
    let owned = |(key, does): (&str, &str)| (key.to_owned(), does.to_owned());
    MENU_KEYS.map(owned).to_vec()
}

/// Whether the menu leaves `key` to an action.
fn is_free(key: char) -> bool {
    let input = input_for_key(KeyPress::char(key));
    key.is_ascii_alphanumeric()
        && matches!(input, Some(DialogInput::Shortcut(_) | DialogInput::Pick(_)))
}

impl MapTabs {
    /// The open menu of the map in the active tab.
    fn menu_here(&mut self, editor: &EditorState) -> Option<&mut Option<CardMenu>> {
        let here = editor.active_tab_id();
        let tab = self.tabs.iter_mut().find(|t| t.tab == here)?;
        tab.menu.is_some().then_some(&mut tab.menu)
    }

    /// Closes each menu whose card is gone.
    pub(super) fn drop_old_menus(&mut self, flows: &PluginFlows) {
        for tab in &mut self.tabs {
            let session = flows.sessions().iter().find(|s| s.id == tab.flow);
            tab.menu.take_if(|menu| {
                !session.is_some_and(|s| s.nodes.iter().any(|n| n.id == menu.node))
            });
        }
    }
}

impl PluginUi {
    /// Opens the menu of the selected card. Returns the message to show when
    /// it has nothing to offer.
    pub(super) fn open_card_menu(&mut self, editor: &EditorState) -> Option<String> {
        let session = self.cards_here(editor)?;
        let menu = session.active().and_then(|n| CardMenu::new(n, is_free));
        if menu.is_none() {
            return Some(NO_ACTIONS.to_owned());
        }
        let here = editor.active_tab_id();
        if let Some(tab) = self.maps.tabs.iter_mut().find(|t| t.tab == here) {
            tab.menu = menu;
        }
        None
    }

    /// Feeds `key` to the open menu of the active tab. It takes every key.
    /// Returns whether a menu was open.
    pub(crate) fn menu_key(&mut self, key: KeyPress, editor: &EditorState) -> bool {
        self.maps.drop_old_menus(&self.flows);
        let Some(open) = self.maps.menu_here(editor) else {
            return false;
        };
        let Some(menu) = open else {
            return false;
        };
        let row = match input_for_key(key.normalized()) {
            Some(DialogInput::Next) => {
                menu.step(true);
                None
            }
            Some(DialogInput::Prev) => {
                menu.step(false);
                None
            }
            Some(DialogInput::Confirm) => Some(menu.selected),
            Some(DialogInput::Cancel) => {
                *open = None;
                None
            }
            Some(DialogInput::Shortcut(ch)) => menu.row_of(ch),
            Some(DialogInput::Pick(index)) => u32::try_from(index + 1)
                .ok()
                .and_then(|n| char::from_digit(n, 10))
                .and_then(|digit| menu.row_of(digit)),
            None => None,
        };
        if let Some(row) = row {
            self.run_menu_row(row, editor);
        }
        true
    }

    /// A click at screen `at` while a menu is open: runs the line under it,
    /// and closes the menu when it is outside. Returns whether the menu took
    /// the click.
    pub(super) fn menu_click(&mut self, editor: &EditorState, at: (u16, u16)) -> bool {
        let area = map_area(editor);
        let over_map = at.1 >= area.row && at.1 < area.row + area.height;
        let Some(Some(menu)) = self.maps.menu_here(editor).map(|m| m.clone()) else {
            return false;
        };
        if !over_map {
            return false;
        }
        let enter = self.maps.card_keys.enter.clone();
        let Some((view, session, map)) = layout_here(&mut self.maps, &mut self.flows, editor)
        else {
            return false;
        };
        let placement = view.placement(&map, canvas_size(area, session));
        match hit_test_card_menu(&menu, (&map, placement), &enter, area, at) {
            CardMenuHit::Row(row) => self.run_menu_row(row, editor),
            CardMenuHit::Border => {}
            CardMenuHit::Outside => {
                if let Some(open) = self.maps.menu_here(editor) {
                    *open = None;
                }
            }
        }
        true
    }

    /// Closes the menu and runs the action of its line `row` on its card, if
    /// the card still offers it.
    fn run_menu_row(&mut self, row: usize, editor: &EditorState) {
        let Some(menu) = self.maps.menu_here(editor).and_then(Option::take) else {
            return;
        };
        let flow = self.maps.flow_in(editor.active_tab_id());
        let (Some(flow), Some(row)) = (flow, menu.rows.get(row)) else {
            return;
        };
        let session = self.flows.session_mut(flow);
        if session.is_some_and(|s| s.select_node(&menu.node)) {
            self.flows.trigger(flow, &row.action);
        }
    }
}

#[cfg(test)]
#[path = "map_menu_tests.rs"]
mod tests;
