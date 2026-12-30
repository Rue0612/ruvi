//! Where a chat is on its plugin's map (decision 0052): one line over the
//! chat with the way to it, and the key that shows its card.

use ruvi_core::editor::{EditorState, TabId};
use ruvi_core::flow::FlowSession;
use ruvi_core::flow::map::MapView;
use ruvi_core::layout::Rect;
use ruvi_modal::KeymapRegistry;
use ruvi_modal::keymap_spec::CHAT_FILETYPE;
use ruvi_protocols::jsonrpc::ResponseError;
use ruvi_protocols::plugin::{ChatMapParams, ChatPlaceParams, TabRef, methods};
use ruvi_tui::ui::chat_task::ChatTaskKeys;
use ruvi_tui::ui::flow::{PLACE_ROWS, render_place};
use ruvi_tui::ui::{CellGrid, UiTheme};

use super::pending::check_text;
use super::{ChatTab, ChatTabs, Notice, chat_area};
use crate::external_plugins::chat_actions::{KEYS, MAP, NEXT_PENDING, OPEN_MAP, OPEN_MESSAGE};
use crate::external_plugins::flow::session_of;
use crate::external_plugins::invalid;
use crate::external_plugins::key_hints::keys_of;

/// Most steps of the way to a chat.
const MAX_STEPS: usize = 8;
/// A chat with fewer rows keeps them all.
const MIN_ROWS: u16 = 6;
/// The notation of the Enter key, and how hints call it.
const ENTER_KEY: &str = "<CR>";
const ENTER_SHOWN: &str = "Enter";
/// The commands named on the line.
const HINTS: [(&str, &str); 2] = [(MAP, "map"), (NEXT_PENDING, "next pending")];

impl ChatTab {
    /// The part of the tab's window its blocks take, under its place.
    pub(super) fn area(&self, editor: &EditorState) -> Rect {
        let area = chat_area(editor);
        if self.trail.is_empty() || area.height < MIN_ROWS {
            return area;
        }
        Rect {
            row: area.row + PLACE_ROWS,
            height: area.height - PLACE_ROWS,
            ..area
        }
    }

    /// Asks the plugin to show its map, on the chat's card when it has one, or
    /// on that of the task `block`.
    pub(super) fn map_notice(&self, block: Option<u64>) -> Notice {
        let params = ChatMapParams {
            tab: TabRef(self.tab.0),
            block,
        };
        Notice {
            plugin: self.plugin.clone(),
            method: methods::CHAT_MAP,
            params: serde_json::to_value(params).unwrap_or_default(),
        }
    }
}

impl ChatTabs {
    /// `chat/place`.
    pub(crate) fn set_place(
        &mut self,
        plugin: &str,
        p: ChatPlaceParams,
    ) -> Result<(), ResponseError> {
        let chat = self.own(plugin, p.tab)?;
        if p.trail.len() > MAX_STEPS {
            return Err(invalid(format!("at most {MAX_STEPS} steps in `trail`")));
        }
        for text in p.trail.iter().chain([&p.name]) {
            check_text(text)?;
        }
        let map = p.map.map(|map| session_of(plugin, map)).transpose()?;
        // The map opens on the level the chat is in.
        chat.map = map.map(|session| {
            let mut nodes = session.nodes.iter();
            let node = nodes.find(|node| node.id == session.active_node);
            let level = node.and_then(|node| node.group.clone());
            let view = MapView {
                level,
                ..MapView::default()
            };
            (view, session)
        });
        chat.trail = p.trail;
        chat.name = p.name;
        Ok(())
    }

    /// Whether the chat of the active tab has a card to show on a map.
    pub(crate) fn has_card(&self, editor: &EditorState) -> bool {
        let tab = editor.active_tab_id();
        self.tabs
            .iter()
            .any(|c| c.tab == tab && !c.trail.is_empty())
    }

    /// Asks for the card of the chat of the active tab. Returns whether the
    /// chat has one.
    pub(crate) fn show_on_map(&mut self, editor: &EditorState) -> bool {
        let chat = self.active_mut(editor).filter(|c| !c.trail.is_empty());
        let notice = chat.map(|chat| chat.map_notice(None));
        let has_card = notice.is_some();
        self.outgoing.extend(notice);
        has_card
    }

    /// Asks the plugin for its map, from a chat with a card there or not.
    pub(crate) fn ask_for_map(&mut self, editor: &mut EditorState) {
        let task = self.selected_task(editor);
        let notice = self.active_mut(editor).map(|chat| chat.map_notice(task));
        self.outgoing.extend(notice);
    }

    /// The chat of `plugin` the user was in last.
    pub(crate) fn last_of(&self, plugin: &str, editor: &EditorState) -> Option<TabId> {
        let mut recent = editor.recent_windows().iter();
        recent.find_map(|window| {
            let mut chats = self.tabs.iter().filter(|chat| chat.plugin == plugin);
            let in_tab = |chat: &&ChatTab| {
                let windows = editor.tabs().get(&chat.tab);
                windows.is_some_and(|windows| windows.contains(window))
            };
            chats.find(in_tab).map(|chat| chat.tab)
        })
    }

    /// The map of the minimap over the chat of the active tab.
    pub(crate) fn map_here(&self, editor: &EditorState) -> Option<(&MapView, &FlowSession)> {
        let tab = editor.active_tab_id();
        let chat = self.tabs.iter().find(|chat| chat.tab == tab)?;
        chat.map.as_ref().map(|(view, session)| (view, session))
    }

    /// Reads the keys the line shows from the user's `[keymaps]`.
    pub(crate) fn sync_place_keys(&mut self, editor: &EditorState, registry: &KeymapRegistry) {
        if !self.here(editor) {
            return;
        }
        let key = |(id, name): (&str, &str)| {
            let key = keys_of(registry, CHAT_FILETYPE, KEYS, &[id]).pop()?;
            Some((key, name.to_owned()))
        };
        self.place_keys = HINTS.into_iter().filter_map(key).collect();
        let key = |id| keys_of(registry, CHAT_FILETYPE, KEYS, &[id]).pop();
        self.task_keys = ChatTaskKeys {
            open: key(OPEN_MESSAGE).map(|key| key.replace(ENTER_KEY, ENTER_SHOWN)),
            map: key(OPEN_MAP),
        };
    }

    /// Draws the place of `chat` over its blocks.
    pub(super) fn render_place(
        &self,
        chat: &ChatTab,
        editor: &EditorState,
        grid: &mut CellGrid,
        theme: &UiTheme,
    ) {
        let whole = chat_area(editor);
        if chat.area(editor) != whole {
            render_place(&chat.trail, &self.place_keys, whole, grid, theme);
        }
    }
}

#[cfg(test)]
#[path = "chat_place_tests.rs"]
mod tests;
