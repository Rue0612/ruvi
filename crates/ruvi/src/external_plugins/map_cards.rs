//! The map tab of a flow of cards (`layout: "around"`, decision 0042, or
//! `"columns"`, decision 0107): its
//! keys, the actions of its cards, and what it shows around them. Placing,
//! moving and the tab itself are the map tab's ([`super::map_tab`]).

use ruvi_core::editor::{EditorState, TabId};
use ruvi_core::flow::map::{MapLayout, MapPlacement};
use ruvi_core::flow::{FlowLayout, FlowSession};
use ruvi_modal::keymap_spec::MAP_FILETYPE;
use ruvi_modal::{Action, KeyCode, KeyPress, KeyScope, KeymapRegistry, Mode};
use ruvi_tui::ui::flow::{
    CardsFrame, GlidingCard, ViewKeys, hit_test_cards, hit_test_views, keys_fit, render_card_menu,
    render_card_typing, render_cards,
};
use ruvi_tui::ui::{CellGrid, CursorShape, UiTheme};

use super::flow::PluginFlows;
use super::host_ui::PluginUi;
use super::key_hints::keys_of;
use super::map_actions::{
    ACTIONS, BACK, BOARD, ENTER, KEYS, SELECT_DOWN, SELECT_LEFT, SELECT_RIGHT, SELECT_UP,
    TOGGLE_MAP, UP, ZOOM_IN,
};
use super::map_menu::menu_keys;
use super::map_review;
use super::map_tab::{MapTabs, canvas_size, layout_here, map_area, sizes};
use super::map_typing::OverCard;
use super::map_whole;

/// Word for the keys that move between cards.
const MOVE: &str = "move";
/// Word for the key that shows a map seen from afar closer.
const CLOSER: &str = "closer";
/// Word for `<CR>` on a card that opens its own map.
const GO_IN: &str = "go in";
/// Word for the key that opens the menu of a card.
const SHOW_ACTIONS: &str = "actions";
/// Word for the key that leaves a hub's own map.
const GO_OUT: &str = "out";
/// Word for the key that closes the map.
const GO_BACK: &str = "back";

/// Whether `session` is a map of cards.
pub(super) fn is_cards(session: &FlowSession) -> bool {
    session.layout != FlowLayout::Tree
}

/// The user's keys of the map commands shown under the cards.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CardKeys {
    moves: String,
    pub(super) enter: String,
    actions: String,
    zoom_in: String,
    up: String,
    back: String,
    /// The keys that go between the map and the board.
    pub(super) views: ViewKeys,
    /// The keys that answer a review's node, and what they do.
    pub(super) answers: Vec<(String, &'static str)>,
    /// The characters no action of a whole map can have.
    pub(super) kept: Vec<char>,
}

#[cfg(test)]
thread_local! {
    static CARD_KEYS_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn card_keys_reads() -> usize {
    CARD_KEYS_READS.with(std::cell::Cell::get)
}

impl CardKeys {
    fn read(registry: &KeymapRegistry) -> Self {
        #[cfg(test)]
        CARD_KEYS_READS.with(|c| c.set(c.get() + 1));
        let keys = |ids: &[&str]| keys_of(registry, MAP_FILETYPE, KEYS, ids).concat();
        Self {
            moves: keys(&[SELECT_LEFT, SELECT_DOWN, SELECT_UP, SELECT_RIGHT]),
            enter: keys(&[ENTER]),
            actions: keys(&[ACTIONS]),
            zoom_in: keys(&[ZOOM_IN]),
            up: keys(&[UP]),
            back: keys(&[BACK]),
            views: ViewKeys {
                map: keys(&[TOGGLE_MAP]),
                board: keys(&[BOARD]),
            },
            answers: map_review::answer_keys(registry),
            kept: map_whole::kept_keys(registry),
        }
    }

    /// The keys that do something on the selected card, in reading order.
    /// When they don't `fit`, the key of the card's menu stands for those of
    /// its actions.
    fn shown(
        &self,
        session: &FlowSession,
        map: &MapLayout,
        goes_in: bool,
        fit: impl Fn(&[(String, String)]) -> bool,
    ) -> Vec<(String, String)> {
        let mut keys = vec![(self.moves.clone(), MOVE.to_owned())];
        if map.from_afar {
            keys.push((self.zoom_in.clone(), CLOSER.to_owned()));
        }
        let selected = map.selected();
        let node = selected.and_then(|b| session.nodes.iter().find(|n| n.id == b.id));
        let actions = node.map_or(&[][..], |n| &n.actions);
        if goes_in {
            keys.push((self.enter.clone(), GO_IN.to_owned()));
        } else if let Some(first) = actions.first().filter(|a| a.key.is_none()) {
            keys.push((self.enter.clone(), first.label.clone()));
        }
        // A flow with a board keeps that key for it.
        let taken = |key: char| session.has_map_and_board() && self.views.board == key.to_string();
        let with_key = actions.iter().filter_map(|a| Some((a.key?, &a.label)));
        let with_key = with_key.filter(|(key, _)| !taken(*key));
        let with_key: Vec<_> = with_key
            .map(|(key, label)| (key.to_string(), label.clone()))
            .collect();
        let at = keys.len();
        if map.level.is_some() || session.back {
            keys.push((self.up.clone(), GO_OUT.to_owned()));
        }
        keys.push((self.back.clone(), GO_BACK.to_owned()));
        keys.retain(|(key, _)| !key.is_empty());
        let at = at.min(keys.len());
        let mut all = keys.clone();
        all.splice(at..at, with_key);
        if fit(&all) || self.actions.is_empty() {
            return all;
        }
        keys.insert(at, (self.actions.clone(), SHOW_ACTIONS.to_owned()));
        keys
    }
}

/// Draws the cards of `session` over the map tab.
pub(super) fn render(
    (session, map, over): (&FlowSession, &MapLayout, Option<&OverCard>),
    (placement, gliding): (MapPlacement, &[GlidingCard]),
    keys: &CardKeys,
    editor: &EditorState,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let goes_in = map.goes_in(session);
    let area = map_area(editor);
    let frame = CardsFrame {
        title: &session.title,
        summary: &session.summary,
        gliding,
        views: session.has_map_and_board().then_some(&keys.views),
        keys: &match over {
            Some(OverCard::Menu(_)) => menu_keys(),
            // The text box says its own keys.
            Some(OverCard::Typing(_)) => Vec::new(),
            None => keys.shown(session, map, goes_in, |keys| keys_fit(keys, area)),
        },
    };
    render_cards(map, placement, frame, area, grid, theme);
    let placed = (map, placement);
    match over {
        Some(OverCard::Menu(menu)) => {
            render_card_menu(menu, placed, &keys.enter, area, grid, theme);
        }
        Some(OverCard::Typing(typing)) => {
            let cursor = render_card_typing(typing, placed, area, grid, theme);
            grid.set_cursor(cursor, CursorShape::Bar);
        }
        None => {}
    }
}

/// The card at screen `at`.
pub(super) fn card_at(
    map: &MapLayout,
    placement: MapPlacement,
    editor: &EditorState,
    at: (u16, u16),
) -> Option<String> {
    hit_test_cards(map, placement, map_area(editor), at).map(str::to_owned)
}

/// Whether `[keymaps]` binds a sequence that starts with `key` in a tab of
/// `filetype`.
pub(super) fn is_bound(registry: &KeymapRegistry, filetype: &str, key: KeyPress) -> bool {
    let scope = KeyScope::ModeFiletype {
        mode: Mode::Normal,
        filetype: filetype.into(),
    };
    let entries = registry.entries_for_scope(&scope);
    // On a map of cards, the keys that answer a review are free, and so is
    // the board's: see `is_taken`.
    let free = |action| map_review::is_answer(action) || is_board(action);
    let used = entries.iter().filter(|e| !free(&e.action));
    let mut keys = used.filter_map(|e| e.sequence.0.first());
    keys.any(|first| first.normalized() == key)
}

fn is_board(action: &Action) -> bool {
    matches!(action, Action::Custom(id) if id.as_str() == BOARD)
}

/// Whether the map takes `key` before the cards of `session` do. Only a flow
/// with a board has a key for it, so that no other plugin loses one.
pub(super) fn is_taken(registry: &KeymapRegistry, session: &FlowSession, key: KeyPress) -> bool {
    let board = || keys_of(registry, MAP_FILETYPE, KEYS, &[BOARD]).pop();
    let is_board = |notation: String| {
        let mut chars = notation.chars();
        chars.next().map(KeyPress::char) == Some(key) && chars.next().is_none()
    };
    is_bound(registry, MAP_FILETYPE, key)
        || (session.has_map_and_board() && board().is_some_and(is_board))
}

impl MapTabs {
    /// Shows the flow of the active tab as its map or its board. Returns
    /// whether that changed anything.
    pub(super) fn show_as(
        &mut self,
        layout: FlowLayout,
        flows: &mut PluginFlows,
        editor: &EditorState,
    ) -> bool {
        let Some((flow, view)) = self.view_mut(editor.active_tab_id()) else {
            return false;
        };
        let Some(session) = flows.session_mut(flow) else {
            return false;
        };
        let area = canvas_size(map_area(editor), session);
        view.show_as(session, layout, sizes(editor), area)
    }

    /// The view named at screen `at`, on a flow that has both.
    pub(super) fn view_at(
        &self,
        flows: &PluginFlows,
        editor: &EditorState,
        at: (u16, u16),
    ) -> Option<FlowLayout> {
        let flow = self.flow_in(editor.active_tab_id())?;
        let session = flows.sessions().iter().find(|s| s.id == flow)?;
        let hit = || hit_test_views(&self.card_keys.views, map_area(editor), at);
        session.has_map_and_board().then(hit).flatten()
    }

    /// Whether tab `tab` shows a map of cards.
    pub(super) fn shows_cards(&self, tab: TabId, flows: &PluginFlows) -> bool {
        let flow = self.flow_in(tab);
        let mut sessions = flows.sessions().iter();
        sessions.any(|s| Some(s.id) == flow && is_cards(s))
    }

    /// Goes to the map tab of flow `flow` when it is a map of cards, which
    /// shows nowhere else.
    pub(super) fn show_cards(&mut self, flow: u64, flows: &PluginFlows, editor: &mut EditorState) {
        let cards = flows.sessions().iter().any(|s| s.id == flow && is_cards(s));
        let here = editor.active_tab_id();
        let mut tabs = self.tabs.iter_mut();
        let Some(map) = tabs.find(|t| cards && t.flow == flow && t.tab != here) else {
            return;
        };
        map.came_from = here;
        let _ = editor.switch_tab(map.tab);
    }

    /// Goes to the card each plugin asked for on its open map of cards. While
    /// a menu or a text box is open over the map, the card waits for it to
    /// close. Returns whether a map changed.
    pub(super) fn follow_plugins(&mut self, flows: &mut PluginFlows, editor: &EditorState) -> bool {
        self.drop_old_boxes(flows);
        let free = self.tabs.iter().filter(|t| t.over.is_none());
        let free: Vec<_> = free.map(|t| (t.flow, t.tab)).collect();
        let mut changed = false;
        for (flow, tab) in free {
            let session = flows.session_mut(flow).filter(|s| is_cards(s));
            if let (Some(session), Some((_, view))) = (session, self.view_mut(tab)) {
                let area = canvas_size(map_area(editor), session);
                changed |= view.follow(session, sizes(editor), area);
            }
        }
        changed
    }
}

impl PluginUi {
    /// Feeds `key` to the selected card of the map in the active tab, in
    /// Normal mode with no keys pending. The map's own keys come first, so a
    /// plugin can't take them. Returns whether an action has it.
    pub(crate) fn card_key(
        &mut self,
        key: KeyPress,
        editor: &EditorState,
        registry: &KeymapRegistry,
    ) -> bool {
        let key = key.normalized();
        let KeyCode::Char(ch) = key.code else {
            return false;
        };
        let plain = !key.modifiers.ctrl && !key.modifiers.alt;
        if !plain || !ch.is_ascii_alphanumeric() {
            return false;
        }
        let Some(session) = self.cards_here(editor) else {
            return false;
        };
        if is_taken(registry, session, key) {
            return false;
        }
        let actions = session.active().map_or(&[][..], |n| &n.actions);
        let Some(action) = actions.iter().find(|a| a.key == Some(ch)) else {
            return false;
        };
        let (flow, action) = (session.id, action.id.clone());
        self.run_card_action(flow, &action, editor);
        true
    }

    /// Runs the first action of the selected card.
    pub(super) fn open_card(&mut self, editor: &EditorState) {
        let Some(session) = self.cards_here(editor) else {
            return;
        };
        let first = session.active().and_then(|n| n.actions.first());
        if let Some(action) = first.map(|a| a.id.clone()) {
            let flow = session.id;
            self.run_card_action(flow, &action, editor);
        }
    }

    /// The flow of cards whose map is the active tab, with the card the map
    /// shows as selected active.
    pub(super) fn cards_here(&mut self, editor: &EditorState) -> Option<&FlowSession> {
        let (_, session, map) = layout_here(&mut self.maps, &mut self.flows, editor)?;
        if !is_cards(session) {
            return None;
        }
        let selected = map.selected()?;
        let _ = session.select_node(&selected.id);
        Some(session)
    }

    /// Reads the keys shown under the cards from the user's `[keymaps]`.
    pub(crate) fn sync_card_keys(&mut self, editor: &EditorState, registry: &KeymapRegistry) {
        self.maps.drop_old_boxes(&self.flows);
        let tab = editor.active_tab_id();
        if self.maps.flow_in(tab).is_none() {
            self.maps.card_keys_sync = None;
            return;
        }
        let key = (tab, registry.revision());
        if self.maps.card_keys_sync != Some(key) {
            self.maps.card_keys = CardKeys::read(registry);
            self.maps.card_keys_sync = Some(key);
        }
    }
}

#[cfg(test)]
#[path = "map_cards_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "map_board_tests.rs"]
mod board_tests;
