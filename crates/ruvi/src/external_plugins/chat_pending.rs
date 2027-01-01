//! The pending list (decision 0032): the blocks a plugin said wait for the
//! user (`chat/pending`), from every chat, and what waits outside the open
//! chats (`ui/pending`, decision 0052).

use ruvi_core::chat::{ChatBlockKind, ChatError};
use ruvi_core::editor::{EditorState, TabId};
use ruvi_protocols::jsonrpc::ResponseError;
use ruvi_protocols::plugin::{
    ChatPendingParams, UiPendingItem, UiPendingOpenParams, UiPendingParams, methods,
};

use super::blocks::bad;
use super::{ChatTabs, Notice};
use crate::external_plugins::{invalid, to_value};
pub(crate) use crate::plugin::PendingTarget;

/// Most items a plugin may list outside its open chats.
const MAX_ITEMS: usize = 200;
/// Most characters of an item's id, text or place, and of a step to a chat.
const MAX_TEXT: usize = 256;
/// Most characters of an item's kind: its column in the list.
const MAX_KIND: usize = 12;

/// Something that waits for the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PendingItem {
    pub(crate) target: PendingTarget,
    /// What it is, in words.
    pub(crate) kind: String,
    /// Its first line with text.
    pub(crate) text: String,
    /// The chat's name, or where the item is.
    pub(crate) place: String,
    /// Whether the plugin can show it on its map.
    pub(crate) on_map: bool,
}

/// Refuses what doesn't fit in one line of the list.
pub(in crate::external_plugins) fn check_text(text: &str) -> Result<(), ResponseError> {
    if text.chars().count() > MAX_TEXT || text.chars().any(char::is_control) {
        return Err(invalid(format!(
            "a text here is one line of at most {MAX_TEXT} characters"
        )));
    }
    Ok(())
}

fn check_item(item: &UiPendingItem) -> Result<(), ResponseError> {
    for text in [&item.id, &item.text, &item.place] {
        check_text(text)?;
    }
    if item.id.is_empty() || item.kind.chars().count() > MAX_KIND {
        return Err(invalid(format!(
            "an item needs an `id`, and a `kind` of at most {MAX_KIND} characters"
        )));
    }
    check_text(&item.kind)
}

const fn kind_name(kind: ChatBlockKind) -> &'static str {
    match kind {
        ChatBlockKind::User => "message",
        ChatBlockKind::Agent => "answer",
        ChatBlockKind::Tool => "tool",
        ChatBlockKind::TurnMeta => "turn",
        ChatBlockKind::Review => "review",
        ChatBlockKind::ReviewEnded => "review ended",
        ChatBlockKind::Question => "question",
        ChatBlockKind::Permission => "permission",
        ChatBlockKind::Notice => "notice",
        ChatBlockKind::Warning => "warning",
        ChatBlockKind::Image => "image",
        ChatBlockKind::Task | ChatBlockKind::Subtask => "task",
    }
}

impl ChatTabs {
    /// `chat/pending`: replaces the chat's waiting blocks, all or none.
    pub(crate) fn set_pending(
        &mut self,
        plugin: &str,
        p: &ChatPendingParams,
    ) -> Result<(), ResponseError> {
        let chat = self.own(plugin, p.tab)?;
        if let Some(&id) = p.blocks.iter().find(|id| !chat.log.has(**id)) {
            return Err(bad(&ChatError::UnknownBlock(id)));
        }
        let blocks = chat.log.blocks().iter();
        chat.pending = blocks
            .map(|b| b.id)
            .filter(|id| p.blocks.contains(id))
            .collect();
        Ok(())
    }

    /// `ui/pending`: replaces what waits for the user outside the plugin's
    /// open chats, all or none.
    pub(crate) fn set_items(
        &mut self,
        plugin: &str,
        p: UiPendingParams,
    ) -> Result<(), ResponseError> {
        if p.items.len() > MAX_ITEMS {
            return Err(invalid(format!("at most {MAX_ITEMS} items")));
        }
        p.items.iter().try_for_each(check_item)?;
        self.items.insert(plugin.to_owned(), p.items);
        Ok(())
    }

    /// How much waits for the user, in every chat and outside them.
    pub(crate) fn pending_count(&self) -> usize {
        let blocks: usize = self.tabs.iter().map(|t| t.pending.len()).sum();
        blocks + self.items.values().map(Vec::len).sum::<usize>()
    }

    /// The waiting blocks, chats in tab order and blocks in chat order, and
    /// then what waits outside the open chats.
    pub(crate) fn pending_items(&self, editor: &EditorState) -> Vec<PendingItem> {
        let mut items = Vec::new();
        for tab in editor.tab_order() {
            let Some(chat) = self.tabs.iter().find(|t| t.tab == *tab) else {
                continue;
            };
            let waiting = chat.log.blocks().iter();
            for block in waiting.filter(|b| chat.pending.contains(&b.id)) {
                let line = block.text.lines().map(str::trim).find(|l| !l.is_empty());
                let name = [&chat.name, &chat.title];
                items.push(PendingItem {
                    target: PendingTarget::Block {
                        tab: chat.tab,
                        block: block.id,
                    },
                    kind: kind_name(block.kind).to_owned(),
                    text: line.unwrap_or_default().to_owned(),
                    place: name
                        .into_iter()
                        .find(|n| !n.is_empty())
                        .cloned()
                        .unwrap_or_default(),
                    on_map: !chat.trail.is_empty(),
                });
            }
        }
        for (plugin, listed) in &self.items {
            items.extend(listed.iter().map(|item| PendingItem {
                target: PendingTarget::Item {
                    plugin: plugin.clone(),
                    id: item.id.clone(),
                },
                kind: item.kind.clone(),
                text: item.text.clone(),
                place: item.place.clone(),
                on_map: true,
            }));
        }
        items
    }

    /// What waits after the selected block of the active tab's chat, in the
    /// order of the list, which starts again at its end.
    pub(crate) fn next_pending(&mut self, editor: &mut EditorState) -> Option<PendingTarget> {
        let here = editor.active_tab_id();
        let selected = self.active_mut(editor)?.selected(editor);
        let items = self.pending_items(editor);
        let order = editor.tab_order();
        let place = |tab: TabId| order.iter().position(|t| *t == tab);
        let chat = self.tabs.iter().find(|t| t.tab == here)?;
        let is_after = |target: &PendingTarget| match target {
            PendingTarget::Item { .. } => true,
            PendingTarget::Block { tab, block } if *tab == here => {
                let at = chat.log.blocks().iter().position(|b| b.id == *block);
                at > selected
            }
            PendingTarget::Block { tab, .. } => place(*tab) > place(here),
        };
        let mut targets = items.into_iter().map(|item| item.target);
        let first = targets.next()?;
        if is_after(&first) {
            return Some(first);
        }
        Some(targets.find(is_after).unwrap_or(first))
    }

    /// Asks the plugin of `target` to show it: on its map when `map` is set,
    /// and otherwise where the user answers it.
    pub(crate) fn ask_for(&mut self, target: &PendingTarget, map: bool) {
        let notice = match target {
            PendingTarget::Block { tab, .. } => {
                let chat = self.tabs.iter().find(|t| t.tab == *tab);
                chat.map(|chat| chat.map_notice(None))
            }
            PendingTarget::Item { plugin, id } => {
                let id = id.clone();
                Some(Notice {
                    plugin: plugin.clone(),
                    method: methods::UI_PENDING_OPEN,
                    params: to_value(&UiPendingOpenParams { id, map }),
                })
            }
        };
        self.outgoing.extend(notice);
    }

    /// Goes to block `block` of the chat in `tab` and opens it, if both
    /// still exist. Returns whether it did.
    pub(crate) fn go_to(&mut self, editor: &mut EditorState, tab: TabId, block: u64) -> bool {
        if !self.select(editor, tab, block) {
            return false;
        }
        let chat = self.tabs.iter().find(|t| t.tab == tab);
        self.outgoing
            .extend(chat.map(|chat| chat.open_notice(block)));
        true
    }

    /// Goes to block `block` of the chat in `tab` and selects it, if both
    /// still exist. Returns whether it did.
    pub(crate) fn select(&mut self, editor: &mut EditorState, tab: TabId, block: u64) -> bool {
        let Some(chat) = self.tabs.iter_mut().find(|t| t.tab == tab) else {
            return false;
        };
        let Some(index) = chat.log.blocks().iter().position(|b| b.id == block) else {
            return false;
        };
        if !editor.switch_tab(tab) {
            return false;
        }
        let area = chat.area(editor);
        let mut view = chat.view;
        {
            let layout = chat.layout_for(area.width);
            let start = layout.starts[index];
            view.select_row(&layout, start, area.height);
            if layout.height(index) > usize::from(area.height) {
                // One that doesn't fit is read from its first row.
                view.top = start;
            }
            view.settle(&layout, area.height);
        }
        chat.view = view;
        chat.place_cursor(editor, area.width);
        true
    }
}

#[cfg(test)]
#[path = "chat_pending_tests.rs"]
mod tests;
