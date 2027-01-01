//! What the menu of a right click, or of its key, offers in a plugin's chat
//! and map (`:help right-click`).
//! The menu itself is [`crate::app::context_menu`]'s.

use ruvi_core::editor::{EditorState, TabId};
use ruvi_core::flow::map::MapLayout;
use ruvi_core::flow::{FlowActionState, FlowSession};
use ruvi_modal::KeymapRegistry;
use ruvi_modal::keymap_spec::{CHAT_FILETYPE, DefaultBinding, MAP_FILETYPE};
use ruvi_tui::ui::flow::{FlowMapHit, cards_canvas, hit_test_map_tab, map_canvas};

use super::chat_actions as chat;
use super::chat_tab::chat_area;
use super::docked::dock_area;
use super::host_ui::PluginUi;
use super::key_hints::keys_of;
use super::map_actions as map;
use super::map_cards::{self, is_bound, is_cards};
use super::map_tab::{canvas_size, layout_here, map_area};
use super::map_whole::{self, kept_keys};

/// What taking an action of the menu does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MenuRun {
    /// A command of the chat.
    Chat(&'static str),
    /// A command of the map.
    Map(&'static str),
    /// An action of the card of node `node` on the map of flow `flow`.
    Card {
        flow: u64,
        node: String,
        action: String,
    },
    /// An action of the whole map of flow `flow`.
    OnMap { flow: u64, action: String },
}

/// One action of the menu: its label, its key (none for some card actions)
/// and what it does.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Offered {
    pub(crate) label: String,
    pub(crate) key: String,
    pub(crate) run: MenuRun,
}

/// A group's name and actions.
pub(crate) type OfferedGroup = (Option<String>, Vec<Offered>);

/// A right click's menu: its actions and the tab they act on.
#[derive(Debug)]
pub(crate) struct Offer {
    pub(crate) tab: TabId,
    pub(crate) groups: Vec<OfferedGroup>,
}

/// Commands of a view, with the labels the menu gives them. One with no key
/// in `[keymaps]` is left out.
struct Commands<'a> {
    registry: &'a KeymapRegistry,
    filetype: &'static str,
    defaults: &'static [DefaultBinding],
    run: fn(&'static str) -> MenuRun,
}

impl Commands<'_> {
    fn offer(&self, of: &[(&str, &'static str)]) -> Vec<Offered> {
        let offered = of.iter().filter_map(|&(label, id)| {
            let key = keys_of(self.registry, self.filetype, self.defaults, &[id]).pop()?;
            Some(Offered {
                label: label.to_owned(),
                key,
                run: (self.run)(id),
            })
        });
        offered.collect()
    }
}

fn contains(area: ruvi_core::layout::Rect, (col, row): (u16, u16)) -> bool {
    crate::rect_contains(area, col, row)
}

impl PluginUi {
    /// The menu of a right click at `(row, col)`, when the active tab is a
    /// chat or a map and the click is on it. What was clicked is selected
    /// first, as with a left click.
    pub(crate) fn right_click_offer(
        &mut self,
        editor: &mut EditorState,
        registry: &KeymapRegistry,
        (row, col): (u16, u16),
    ) -> Option<Offer> {
        let tab = editor.active_tab_id();
        let groups = if self.chats.here(editor) {
            self.chat_offer(editor, registry, (col, row))?
        } else if self.maps.flow_in(tab).is_some() {
            self.map_offer(editor, registry, (col, row))?
        } else {
            return None;
        };
        Some(Offer { tab, groups })
    }

    /// The menu of the message or node selected in the active tab, and its
    /// place on the screen, when the tab is a chat or a map.
    pub(crate) fn selection_offer(
        &mut self,
        editor: &mut EditorState,
        registry: &KeymapRegistry,
    ) -> Option<(Offer, (u16, u16))> {
        let tab = editor.active_tab_id();
        if self.chats.here(editor) {
            let area = chat_area(editor);
            let row = self.chats.selected_row(editor).unwrap_or(area.row);
            let at = (row, area.col);
            return Some((self.right_click_offer(editor, registry, at)?, at));
        }
        if !self.map_takes_menu(editor) {
            return None;
        }
        self.close_card_menu(editor);
        let (node, at) = self.selected_node(editor)?;
        let groups = self.map_groups(editor, registry, node.as_deref())?;
        Some((Offer { tab, groups }, at))
    }

    fn chat_offer(
        &mut self,
        editor: &mut EditorState,
        registry: &KeymapRegistry,
        at: (u16, u16),
    ) -> Option<Vec<OfferedGroup>> {
        let in_box = contains(dock_area(editor), at);
        if !in_box && !contains(chat_area(editor), at) {
            return None;
        }
        self.docked.set_focus(editor.active_tab_id(), false);
        let commands = Commands {
            registry,
            filetype: CHAT_FILETYPE,
            defaults: chat::KEYS,
            run: MenuRun::Chat,
        };
        let mut groups = Vec::new();
        if !in_box && let Some(marked) = self.chats.select_at_row(editor, at.1) {
            let mark = if marked { "Unmark" } else { "Mark to reply" };
            let message = commands.offer(&[
                ("Open message", chat::OPEN_MESSAGE),
                ("Copy message", chat::COPY_MESSAGE),
                (mark, chat::MARK_MESSAGE),
            ]);
            groups.push((None, message));
        }
        let mut whole = vec![("Write a message", chat::INSERT)];
        if self.chats.has_card(editor) {
            whole.push(("Show on map", chat::MAP));
        }
        whole.extend([
            ("Next pending", chat::NEXT_PENDING),
            ("What waits for you", chat::PENDING),
        ]);
        groups.push((Some("Chat".to_owned()), commands.offer(&whole)));
        Some(groups)
    }

    fn map_offer(
        &mut self,
        editor: &EditorState,
        registry: &KeymapRegistry,
        at: (u16, u16),
    ) -> Option<Vec<OfferedGroup>> {
        if !self.map_takes_menu(editor) || !contains(map_area(editor), at) {
            return None;
        }
        // The menu of a card opened by its key gives way to this one.
        self.close_card_menu(editor);
        let node = self.select_node_at(editor, at);
        self.map_groups(editor, registry, node.as_deref())
    }

    /// Whether the active tab shows a map, and not code in its place or a box
    /// for text, which keep the mouse and the keys.
    fn map_takes_menu(&mut self, editor: &EditorState) -> bool {
        let tab = editor.active_tab_id();
        self.maps.flow_in(tab).is_some()
            && self.maps.code_in(tab).is_none()
            && !self.typing_here(editor)
    }

    /// The actions of `node`, when there is one, and of the map around it.
    fn map_groups(
        &mut self,
        editor: &EditorState,
        registry: &KeymapRegistry,
        node: Option<&str>,
    ) -> Option<Vec<OfferedGroup>> {
        let (_, session, layout) = layout_here(&mut self.maps, &mut self.flows, editor)?;
        let commands = Commands {
            registry,
            filetype: MAP_FILETYPE,
            defaults: map::KEYS,
            run: MenuRun::Map,
        };
        let mut groups = Vec::new();
        if let Some(id) = node {
            groups.extend(node_groups(session, &layout, id, &commands));
        }
        groups.extend(map_whole::menu_group(session, &kept_keys(registry)));
        let cards = is_cards(session);
        let mut whole = Vec::new();
        if layout.level.is_some() || (session.back && cards) {
            whole.push(("Go up", map::UP));
        }
        if !session.views().is_empty() {
            whole.push(("Show the next view", map::NEXT_FILTER));
        }
        if session.waiting() > 0 {
            whole.push(("Next that needs you", map::NEXT_WAITING));
        }
        whole.push(("Show the whole map", map::WHOLE));
        if node.is_some() && !cards {
            whole.push(("Frame the node", map::FRAME));
        }
        whole.push(("Go back", map::BACK));
        groups.push((Some("Map".to_owned()), commands.offer(&whole)));
        Some(groups)
    }

    /// The node selected on the map, if any, and the `(row, col)` of its first
    /// cell, or of the map's when that one is not on screen.
    fn selected_node(&mut self, editor: &EditorState) -> Option<(Option<String>, (u16, u16))> {
        let area = map_area(editor);
        let (view, session, layout) = layout_here(&mut self.maps, &mut self.flows, editor)?;
        let size = canvas_size(area, session);
        let canvas = if is_cards(session) {
            cards_canvas(area)
        } else {
            map_canvas(area)
        };
        let node = layout.selected();
        let (col, row) = node
            .and_then(|b| view.placement(&layout, size).to_view((b.x, b.y), size))
            .unwrap_or_default();
        let cell = |start: u16, offset| start.saturating_add(u16::try_from(offset).unwrap_or(0));
        let at = (cell(canvas.row, row), cell(canvas.col, col));
        Some((node.map(|b| b.id.clone()), at))
    }

    /// Selects the node drawn at screen `at`, if there is one.
    fn select_node_at(&mut self, editor: &EditorState, at: (u16, u16)) -> Option<String> {
        let area = map_area(editor);
        let (view, session, layout) = layout_here(&mut self.maps, &mut self.flows, editor)?;
        let placement = view.placement(&layout, canvas_size(area, session));
        let node = if is_cards(session) {
            map_cards::card_at(&layout, placement, editor, at)
        } else {
            match hit_test_map_tab(&session.snapshot(), &layout, placement, area, at) {
                Some(FlowMapHit::Node(id)) => Some(id.to_owned()),
                _ => None,
            }
        };
        if let Some(id) = &node {
            let _ = view.select(session, id);
            let _ = session.select_node(id);
        }
        node
    }

    /// Runs what was taken from the menu of tab `tab`, unless another tab is
    /// on screen by now. Returns the message to show.
    pub(crate) fn run_right_click(
        &mut self,
        run: &MenuRun,
        tab: TabId,
        editor: &mut EditorState,
    ) -> Option<String> {
        if editor.active_tab_id() != tab {
            return None;
        }
        match run {
            MenuRun::Chat(id) => self.chat_command(id, editor),
            MenuRun::Map(id) => self.map_command(id, editor),
            MenuRun::OnMap { flow, action } => {
                self.flows.trigger_on_map(*flow, action);
                None
            }
            MenuRun::Card { flow, node, action } => {
                let session = self.flows.session_mut(*flow);
                let offered = session.is_some_and(|session| {
                    let has = |n: &ruvi_core::flow::FlowNodeState| {
                        n.id == *node && n.actions.iter().any(|a| a.id == *action)
                    };
                    session.nodes.iter().any(has) && session.select_node(node)
                });
                if offered {
                    self.run_card_action(*flow, action, editor);
                }
                None
            }
        }
    }
}

/// The actions of node `id`: on a map of cards, what its plugin offers, with
/// the plugin's sections; elsewhere, entering it.
fn node_groups(
    session: &FlowSession,
    layout: &MapLayout,
    id: &str,
    commands: &Commands<'_>,
) -> Vec<OfferedGroup> {
    if !is_cards(session) {
        return vec![(None, commands.offer(&[("Open", map::ENTER)]))];
    }
    let goes_in = layout.goes_in(session);
    let mut groups: Vec<OfferedGroup> = Vec::new();
    if goes_in {
        groups.push((None, commands.offer(&[("Go in", map::ENTER)])));
    }
    let Some(node) = session.nodes.iter().find(|n| n.id == id) else {
        return groups;
    };
    let enter = keys_of(commands.registry, MAP_FILETYPE, map::KEYS, &[map::ENTER]).pop();
    for (index, action) in node.actions.iter().enumerate() {
        let key = card_key(action, commands.registry)
            // `<CR>` runs the first action of a card that opens no map.
            .or_else(|| enter.clone().filter(|_| index == 0 && !goes_in));
        let offered = Offered {
            label: action.label.clone(),
            key: key.unwrap_or_default(),
            run: MenuRun::Card {
                flow: session.id,
                node: node.id.clone(),
                action: action.id.clone(),
            },
        };
        match groups.last_mut() {
            Some((name, items)) if *name == action.section => items.push(offered),
            _ => groups.push((action.section.clone(), vec![offered])),
        }
    }
    groups
}

/// The key of a card's action, unless `[keymaps]` uses it on the map.
fn card_key(action: &FlowActionState, registry: &KeymapRegistry) -> Option<String> {
    let key = action.key?;
    let pressed = ruvi_modal::KeyPress::char(key);
    (!is_bound(registry, MAP_FILETYPE, pressed)).then(|| key.to_string())
}

#[cfg(test)]
#[path = "right_click_tests.rs"]
mod tests;
