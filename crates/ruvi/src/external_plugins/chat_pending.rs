//! The pending list (decision 0032): the blocks a plugin said wait for the
//! user (`chat/pending`), from every chat.

use ruvi_core::chat::{ChatBlockKind, ChatError};
use ruvi_core::editor::{EditorState, TabId};
use ruvi_protocols::jsonrpc::ResponseError;
use ruvi_protocols::plugin::ChatPendingParams;

use super::{ChatTabs, bad, chat_area};

/// One block that waits for the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PendingItem {
    pub(crate) tab: TabId,
    pub(crate) block: u64,
    /// What the block is, in words.
    pub(crate) kind: &'static str,
    /// The block's first line with text.
    pub(crate) text: String,
    /// The chat's name.
    pub(crate) chat: String,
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

    /// How many blocks wait for the user, in every chat.
    pub(crate) fn pending_count(&self) -> usize {
        self.tabs.iter().map(|t| t.pending.len()).sum()
    }

    /// The waiting blocks, chats in tab order and blocks in chat order.
    pub(crate) fn pending_items(&self, editor: &EditorState) -> Vec<PendingItem> {
        let mut items = Vec::new();
        for tab in editor.tab_order() {
            let Some(chat) = self.tabs.iter().find(|t| t.tab == *tab) else {
                continue;
            };
            let waiting = chat.log.blocks().iter();
            for block in waiting.filter(|b| chat.pending.contains(&b.id)) {
                let line = block.text.lines().map(str::trim).find(|l| !l.is_empty());
                items.push(PendingItem {
                    tab: chat.tab,
                    block: block.id,
                    kind: kind_name(block.kind),
                    text: line.unwrap_or_default().to_owned(),
                    chat: chat.title.clone(),
                });
            }
        }
        items
    }

    /// Goes to block `block` of the chat in `tab` and opens it, if both
    /// still exist. Returns whether it did.
    pub(crate) fn go_to(&mut self, editor: &mut EditorState, tab: TabId, block: u64) -> bool {
        let Some(chat) = self.tabs.iter_mut().find(|t| t.tab == tab) else {
            return false;
        };
        let Some(index) = chat.log.blocks().iter().position(|b| b.id == block) else {
            return false;
        };
        if !editor.switch_tab(tab) {
            return false;
        }
        let area = chat_area(editor);
        let mut view = chat.view;
        {
            let layout = chat.layout_for(area.width);
            view.select_row(&layout, layout.starts[index]);
            view.settle(&layout, area.height);
        }
        chat.view = view;
        chat.place_cursor(editor, area.width);
        let notice = chat.open_notice(block);
        self.outgoing.push(notice);
        true
    }
}

#[cfg(test)]
#[path = "chat_pending_tests.rs"]
mod tests;
