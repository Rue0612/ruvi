//! What the map tab's keys do (decision 0031, 2026-12-22 amendment). They
//! are commands bound in the `map` context of `[keymaps]`, active only in a
//! map tab, plus `<leader>htm`, which switches between a flow's map and its
//! code.
//!
//! While a code node's code shows in place of the map, the same keys keep
//! moving between nodes; the pan keys scroll the code, `zz` frames the
//! node's change again, and `zo` / `gg` bring the map back.

use ruvi_core::editor::EditorState;
use ruvi_core::flow::map::{MapDirection, PAN_ROWS};
use ruvi_core::flow::{FlowLayout, FlowTarget, FlowViewMode};
use ruvi_modal::keymap_spec::{DefaultBinding, MAP_CONTEXT, MAP_EDIT_CONTEXT};
use ruvi_protocols::plugin::{ReviewFocusParams, ReviewId};

use super::host_ui::PluginUi;
use super::map_cards::is_cards;
use super::map_tab::{canvas_size, layout_here, map_area, sizes};
use super::pull_read::ONLY_READ;
use super::review_actions::TOGGLE_VIEW;

/// Selects the nearest box to the left (toward the root).
pub(crate) const SELECT_LEFT: &str = "map.select_left";
/// Selects the nearest box below.
pub(crate) const SELECT_DOWN: &str = "map.select_down";
/// Selects the nearest box above.
pub(crate) const SELECT_UP: &str = "map.select_up";
/// Selects the nearest box to the right (away from the root).
pub(crate) const SELECT_RIGHT: &str = "map.select_right";
/// Moves the view left.
pub(crate) const PAN_LEFT: &str = "map.pan_left";
/// Moves the view down.
pub(crate) const PAN_DOWN: &str = "map.pan_down";
/// Moves the view up.
pub(crate) const PAN_UP: &str = "map.pan_up";
/// Moves the view right.
pub(crate) const PAN_RIGHT: &str = "map.pan_right";
/// Zooms one level closer.
pub(crate) const ZOOM_IN: &str = "map.zoom_in";
/// Zooms one level further out.
pub(crate) const ZOOM_OUT: &str = "map.zoom_out";
/// Shows the whole map.
pub(crate) const WHOLE: &str = "map.whole";
/// Frames the selected node.
pub(crate) const FRAME: &str = "map.frame";
/// Selects the next node in the lesson order.
pub(crate) const NEXT_NODE: &str = "map.next_node";
/// Selects the previous node in the lesson order.
pub(crate) const PREV_NODE: &str = "map.prev_node";
/// Enters the selected box.
pub(crate) const ENTER: &str = "map.enter";
/// Goes up from a group's own map to the whole map.
pub(crate) const UP: &str = "map.up";
/// Opens the menu of the selected card.
pub(crate) const ACTIONS: &str = "map.actions";
/// Goes to the next card that waits for the user.
pub(crate) const NEXT_WAITING: &str = "map.next_waiting";
/// Goes back from the map: to the review it belongs to, or out of a map of
/// cards, which closes.
pub(crate) const BACK: &str = "map.back";
/// Shows the next layer filter, or the next view of a map of cards.
pub(crate) const NEXT_FILTER: &str = "map.next_filter";
/// Shows the previous layer filter, or the view before.
pub(crate) const PREV_FILTER: &str = "map.prev_filter";
/// Switches between a flow's map tab and its code (the review's tab).
pub(crate) const TOGGLE_MAP: &str = "review.toggle_map";
/// Switches which minimap shows first over a code node's code.
pub(crate) const TOGGLE_OVERVIEW: &str = "review.toggle_overview";
/// What `o` in the map tab does, for which-key.
const OVERVIEW_DESC: &str = "Toggle the minimap: this level or the whole map";

const fn key(keys: &'static str, action: &'static str, desc: &'static str) -> DefaultBinding {
    DefaultBinding {
        context: MAP_CONTEXT,
        keys,
        action,
        desc,
    }
}

/// Default keys of the map tab. The map is not editable text, so short
/// keys are fine there (decision 0031).
pub(crate) const KEYS: &[DefaultBinding] = &[
    key("h", SELECT_LEFT, "Select the node to the left"),
    key("<Left>", SELECT_LEFT, "Select the node to the left"),
    key("j", SELECT_DOWN, "Select the node below"),
    key("<Down>", SELECT_DOWN, "Select the node below"),
    key("k", SELECT_UP, "Select the node above"),
    key("<Up>", SELECT_UP, "Select the node above"),
    key("l", SELECT_RIGHT, "Select the node to the right"),
    key("<Right>", SELECT_RIGHT, "Select the node to the right"),
    key("zh", PAN_LEFT, "Move the view left"),
    key("<S-Left>", PAN_LEFT, "Move the view left"),
    key("zj", PAN_DOWN, "Move the view down"),
    key("<S-Down>", PAN_DOWN, "Move the view down"),
    key("zk", PAN_UP, "Move the view up"),
    key("<S-Up>", PAN_UP, "Move the view up"),
    key("zl", PAN_RIGHT, "Move the view right"),
    key("<S-Right>", PAN_RIGHT, "Move the view right"),
    key("zi", ZOOM_IN, "Zoom in"),
    key("zo", ZOOM_OUT, "Zoom out"),
    key("gg", WHOLE, "Show the whole map"),
    key("zz", FRAME, "Frame the selected node"),
    key("]n", NEXT_NODE, "Next node in the lesson order"),
    key("[n", PREV_NODE, "Previous node in the lesson order"),
    key("<CR>", ENTER, "Enter the selected node"),
    key("a", ACTIONS, "Show what the selected card can do"),
    key("<C-n>", NEXT_WAITING, "Next card that waits for you"),
    key("-", UP, "Go up one level"),
    key("q", BACK, "Go back"),
    key(
        "<Tab>",
        NEXT_FILTER,
        "Next view of the cards, or layer filter",
    ),
    key(
        "<S-Tab>",
        PREV_FILTER,
        "Previous view of the cards, or layer filter",
    ),
];

/// Told when the code on the screen is of a file the review deletes.
pub(super) const NOTHING_TO_EDIT: &str = "This file goes to the trash: there is nothing to edit";

/// What `m` does in the map tab.
const TOGGLE_DESC: &str = "Switch to the code, or from cards to the chat";

/// The keys that switch between the map and the code: `<leader>htm` in
/// every tab, and `m` in the map tab, also while its code is edited (there
/// it takes the place of "set mark"; unmap it to get the mark back). Then
/// the keys that switch the minimap: `<leader>hto`, and `o` in the map tab
/// while its code is browsed. Last, the key that switches the look of a pull
/// request.
pub(crate) const TOGGLE_KEYS: &[DefaultBinding] = &[
    DefaultBinding {
        context: "normal",
        keys: "<leader>htm",
        action: TOGGLE_MAP,
        desc: "[H]arness [T]oggle [M]ap",
    },
    key("m", TOGGLE_MAP, TOGGLE_DESC),
    DefaultBinding {
        context: MAP_EDIT_CONTEXT,
        keys: "m",
        action: TOGGLE_MAP,
        desc: TOGGLE_DESC,
    },
    DefaultBinding {
        context: "normal",
        keys: "<leader>hto",
        action: TOGGLE_OVERVIEW,
        desc: "[H]arness [T]oggle [O]verview",
    },
    key("o", TOGGLE_OVERVIEW, OVERVIEW_DESC),
    key("s", TOGGLE_VIEW, "Switch between steps and folders"),
];

/// Whether `id` is one of the map commands.
#[must_use]
pub(crate) fn is_map_command(id: &str) -> bool {
    id == TOGGLE_MAP || id == TOGGLE_OVERVIEW || KEYS.iter().any(|k| k.action == id)
}

/// Told when a map key runs outside a map tab.
const NO_MAP: &str = "No map in this tab";
/// Told when no card of the map waits for the user.
const NOTHING_WAITS: &str = "Nothing here waits for you";
/// Told when a map of cards has no chat to go back to.
const NO_OPEN_CHAT: &str = "No chat open yet";

impl PluginUi {
    /// Runs map command `id` on the map in the active tab. Returns the
    /// message to show, if any.
    pub(crate) fn map_command(&mut self, id: &str, editor: &mut EditorState) -> Option<String> {
        if id == TOGGLE_MAP {
            return self.toggle_map(editor);
        }
        if id == TOGGLE_OVERVIEW {
            self.maps.toggle_minimap();
            return None;
        }
        if id == BACK {
            return self.leave_map(editor);
        }
        if id == ENTER {
            return self.enter_map_node(editor);
        }
        if id == ACTIONS {
            return self.open_card_menu(editor);
        }
        if id == NEXT_WAITING {
            let went = self.maps.next_waiting(&mut self.flows, editor);
            return (!went).then(|| NOTHING_WAITS.to_owned());
        }
        if (id == NEXT_FILTER || id == PREV_FILTER)
            && self
                .maps
                .cycle_view(id == NEXT_FILTER, &mut self.flows, editor)
        {
            return None;
        }
        let coding = self.maps.code_in(editor.active_tab_id()).is_some();
        if coding && self.code_command(id, editor) {
            return None;
        }
        let map_sizes = sizes(editor);
        let (flow, view) = self.maps.view_mut(editor.active_tab_id())?;
        let session = self.flows.session_mut(flow)?;
        let view_size = canvas_size(map_area(editor), session);
        let direction = |id: &str| match id {
            SELECT_LEFT | PAN_LEFT => MapDirection::Left,
            SELECT_DOWN | PAN_DOWN => MapDirection::Down,
            SELECT_UP | PAN_UP => MapDirection::Up,
            _ => MapDirection::Right,
        };
        match id {
            SELECT_LEFT | SELECT_DOWN | SELECT_UP | SELECT_RIGHT => {
                let map = view.layout_cached(session, map_sizes);
                let moved = view.select_toward(session, map_sizes, direction(id));
                // The end of a row in a folder is not the end of the folder.
                let has_edge = session.layout == FlowLayout::Around && map.open_folder().is_none();
                if !moved && has_edge {
                    let _ = view.leave_group(session);
                }
            }
            PAN_LEFT | PAN_DOWN | PAN_UP | PAN_RIGHT => {
                let map = view.layout_cached(session, map_sizes);
                view.pan(&map, direction(id), view_size);
                return None;
            }
            ZOOM_IN => {
                let _ = view.zoom_in();
            }
            ZOOM_OUT => {
                let _ = view.zoom_out(session);
            }
            WHOLE => {
                view.whole(session, map_sizes, view_size);
                return None;
            }
            FRAME => {
                view.frame(session, map_sizes, view_size);
                return None;
            }
            NEXT_NODE | PREV_NODE => {
                let _ = view.select_in_lesson(session, map_sizes, id == NEXT_NODE);
            }
            UP => {
                if !view.leave_group(session) && session.back && is_cards(session) {
                    return self.leave_map(editor);
                }
            }
            NEXT_FILTER => {
                let _ = session.cycle_filter_next();
            }
            PREV_FILTER => {
                let _ = session.cycle_filter_prev();
            }
            _ => return None,
        }
        let map = view.layout_cached(session, map_sizes);
        view.center_selected(&map, view_size);
        let moved = matches!(
            id,
            SELECT_LEFT | SELECT_DOWN | SELECT_UP | SELECT_RIGHT | NEXT_NODE | PREV_NODE
        );
        if coding && moved {
            self.maps
                .follow_selection(&self.flows, &self.reviews, editor);
        }
        None
    }

    /// Goes from a map of cards to the chat of its plugin used last.
    fn back_to_chat(&mut self, editor: &mut EditorState) -> Option<String> {
        let flow = self.maps.flow_in(editor.active_tab_id())?;
        let session = self.flows.sessions().iter().find(|s| s.id == flow)?;
        let Some(tab) = self.chats.last_of(&session.plugin, editor) else {
            return Some(NO_OPEN_CHAT.to_owned());
        };
        let _ = editor.switch_tab(tab);
        // The chat takes the keys, not its text box.
        self.docked.set_focus(tab, false);
        None
    }

    /// Map command `id` while code shows in place of the map, for the keys
    /// that act on the code there. Returns whether it was handled.
    fn code_command(&mut self, id: &str, editor: &mut EditorState) -> bool {
        let rows = isize::try_from(PAN_ROWS).unwrap_or(isize::MAX);
        match id {
            PAN_UP => {
                let _ = editor.scroll_active_vertical(-rows);
            }
            PAN_DOWN => {
                let _ = editor.scroll_active_vertical(rows);
            }
            FRAME => self.maps.frame_code(&self.flows, &self.reviews, editor),
            ZOOM_OUT => {
                let _ = self.maps.hide_code(editor);
            }
            WHOLE => {
                let _ = self.maps.hide_code(editor);
                return false;
            }
            PAN_LEFT | PAN_RIGHT | ZOOM_IN | UP => {}
            _ => return false,
        }
        true
    }

    /// `<CR>` on the map: a group opens its own map; a code node shows its
    /// code in place of the map; another node that points into a review
    /// shows it in the review's tab.
    fn enter_map_node(&mut self, editor: &mut EditorState) -> Option<String> {
        let (view, session, map) = layout_here(&mut self.maps, &mut self.flows, editor)?;
        if view.enter_group(session, &map) {
            return None;
        }
        if is_cards(session) {
            self.open_card(editor);
            return None;
        }
        let selected = map.selected()?.id.clone();
        if self.maps.show_code(&self.flows, &self.reviews, editor) {
            return None;
        }
        if self.start_review(&selected, editor) {
            return None;
        }
        if let Some(read) = self
            .review_of_map(editor)
            .and_then(|id| self.nothing_waits(id))
        {
            return Some(read);
        }
        let (_, session, _) = layout_here(&mut self.maps, &mut self.flows, editor)?;
        let node = session.nodes.iter().find(|n| n.id == selected)?;
        let FlowTarget::Review {
            review, file, hunk, ..
        } = &node.target
        else {
            return None;
        };
        let params = ReviewFocusParams {
            review: ReviewId(*review),
            file: file.as_ref().map(|f| f.to_string_lossy().into_owned()),
            hunk: *hunk,
            layout: None,
            note: None,
        };
        let plugin = session.plugin.clone();
        session.mode = FlowViewMode::Step;
        self.reviews
            .focus(&plugin, &params, editor)
            .err()
            .map(|err| err.message)
    }

    /// `q` in a map tab: closes a map of cards, and goes from a review's map
    /// to its code.
    fn leave_map(&mut self, editor: &mut EditorState) -> Option<String> {
        let here = editor.active_tab_id();
        if self.maps.flow_in(here).is_none() {
            return Some(NO_MAP.to_owned());
        }
        if self.maps.shows_cards(here, &self.flows) {
            self.maps.close_here(editor);
            return None;
        }
        if self.maps.hide_code(editor) {
            return None;
        }
        let read = self.review_of_map(editor);
        if let Some(read) = read.filter(|id| self.reviews.is_read_only(*id)) {
            return self.quit_reading(read, editor);
        }
        self.toggle_map(editor)
    }

    /// `<leader>htm`: while code shows in a map tab, between browsing it
    /// from the map and editing it; from a map tab, to the tab of its
    /// flow's review (or back where the map came from); from a review tab,
    /// to the map of the flow that points into that review.
    fn toggle_map(&mut self, editor: &mut EditorState) -> Option<String> {
        let code = self.maps.code_in(editor.active_tab_id());
        let here = self.review_of_map(editor);
        if here.is_some_and(|id| self.reviews.is_read_only(id)) {
            return Some(ONLY_READ.to_owned());
        }
        if code.is_some_and(|code| self.reviews.deletes(code.review, code.file)) {
            return Some(NOTHING_TO_EDIT.to_owned());
        }
        if self.maps.toggle_editing(&self.flows, &self.reviews, editor) {
            return None;
        }
        let here = editor.active_tab_id();
        if self.maps.shows_cards(here, &self.flows) {
            return self.back_to_chat(editor);
        }
        if let Some(flow) = self.maps.flow_in(here) {
            let review = self
                .flows
                .sessions()
                .iter()
                .find(|s| s.id == flow)
                .and_then(|s| {
                    s.nodes.iter().find_map(|n| match n.target {
                        FlowTarget::Review { review, .. } => Some(review),
                        _ => None,
                    })
                });
            let target = review.and_then(|r| self.reviews.tab_of(r));
            if let Some(tab) = target {
                let _ = editor.switch_tab(tab);
            } else {
                let _ = editor.prev_tab();
            }
            return None;
        }
        let review = self.reviews.in_tab(here);
        let flow = self
            .flows
            .sessions()
            .iter()
            .rev()
            .filter(|s| !is_cards(s))
            .find(|s| {
                review.is_none_or(|r| {
                    s.nodes.iter().any(
                        |n| matches!(n.target, FlowTarget::Review { review, .. } if review == r),
                    )
                })
            })
            .map(|s| s.id);
        match flow.and_then(|f| self.maps.tab_of(f)) {
            Some(tab) => {
                let _ = editor.switch_tab(tab);
                None
            }
            None => Some(NO_MAP.to_owned()),
        }
    }
}
