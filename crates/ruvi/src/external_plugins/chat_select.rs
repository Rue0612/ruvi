//! Choosing messages in a chat (decision 0032): marking the ones to reply to,
//! opening one and clicking. Ruvi only says which block: the plugin decides
//! what opening it shows.

use std::collections::{BTreeMap, BTreeSet};

use ruvi_core::chat::{ChatBlockKind, ChatTask};
use ruvi_core::editor::{EditorState, TabId};
use ruvi_protocols::plugin::{ChatOpenParams, TabRef, methods};

use super::chat_images;
use super::{ChatTab, ChatTabs, Notice};

impl ChatTab {
    /// The indices of the marked blocks.
    pub(super) fn marked_blocks(&self) -> BTreeSet<usize> {
        let blocks = self.log.blocks().iter().enumerate();
        blocks
            .filter_map(|(index, b)| self.marked.contains(&b.id).then_some(index))
            .collect()
    }

    /// The line of each task, by the index of its block.
    pub(super) fn shown_tasks(&self) -> BTreeMap<usize, &ChatTask> {
        if self.tasks.is_empty() {
            return BTreeMap::new();
        }
        let blocks = self.log.blocks().iter().enumerate();
        blocks
            .filter_map(|(index, b)| Some((index, self.tasks.get(&b.id)?)))
            .collect()
    }

    /// The index of the selected block, after taking in a search's move.
    pub(super) fn selected(&mut self, editor: &mut EditorState) -> Option<usize> {
        let area = self.area(editor);
        self.settle(editor, area);
        let layout = self.layout_for(area.width);
        self.view.selected(&layout)
    }

    pub(super) fn open_notice(&self, block: u64) -> Notice {
        let params = ChatOpenParams {
            tab: TabRef(self.tab.0),
            block,
        };
        Notice {
            plugin: self.plugin.clone(),
            method: methods::CHAT_OPEN,
            params: serde_json::to_value(params).unwrap_or_default(),
        }
    }
}

impl ChatTabs {
    pub(super) fn active_mut(&mut self, editor: &EditorState) -> Option<&mut ChatTab> {
        let tab = editor.active_tab_id();
        self.tabs.iter_mut().find(|t| t.tab == tab)
    }

    /// The marks of the chat in `tab`, which a sent message takes.
    pub(crate) fn marks_mut(&mut self, tab: TabId) -> Option<&mut Vec<u64>> {
        let chat = self.tabs.iter_mut().find(|t| t.tab == tab)?;
        Some(&mut chat.marked)
    }

    /// Whether the chat of the active tab has marked messages.
    pub(crate) fn has_marks(&self, editor: &EditorState) -> bool {
        let tab = editor.active_tab_id();
        self.tabs
            .iter()
            .any(|t| t.tab == tab && !t.marked.is_empty())
    }

    /// Marks the selected message, or unmarks it.
    pub(crate) fn toggle_mark(&mut self, editor: &mut EditorState) {
        let Some(chat) = self.active_mut(editor) else {
            return;
        };
        let Some(index) = chat.selected(editor) else {
            return;
        };
        let mut marked = chat.marked_blocks();
        if !marked.remove(&index) {
            marked.insert(index);
        }
        let blocks = chat.log.blocks();
        chat.marked = marked.into_iter().map(|i| blocks[i].id).collect();
    }

    /// Unmarks every message of the chat of the active tab.
    pub(crate) fn clear_marks(&mut self, editor: &EditorState) {
        if let Some(chat) = self.active_mut(editor) {
            chat.marked.clear();
        }
    }

    /// Opens the selected message: an image card in the viewer, any other by
    /// telling the plugin. Returns why an image did not open.
    pub(crate) fn open_selected(&mut self, editor: &mut EditorState) -> Option<String> {
        let chat = self.active_mut(editor)?;
        let id = chat
            .selected(editor)
            .and_then(|i| chat.log.blocks().get(i))
            .map(|b| b.id);
        let id = id?;
        if let Some(image) = chat.images.iter().find(|img| img.block == id) {
            let path = image.path.clone();
            let root = image.root.clone();
            return chat_images::open(&path, std::slice::from_ref(&root), &self.images);
        }
        let notice = chat.open_notice(id);
        self.outgoing.push(notice);
        None
    }

    /// The id of the selected message in the chat of the active tab, when it
    /// is a task.
    pub(super) fn selected_task(&mut self, editor: &mut EditorState) -> Option<u64> {
        let chat = self.active_mut(editor)?;
        let index = chat.selected(editor)?;
        let id = chat.log.blocks().get(index)?.id;
        chat.tasks.contains_key(&id).then_some(id)
    }

    /// A click on screen row `row` of the chat: selects the message there,
    /// and opens it when it is a review, an image or a task.
    pub(crate) fn click(&mut self, editor: &mut EditorState, row: u16) -> Option<String> {
        let index = self.select_row(editor, row)?;
        let chat = self.active_mut(editor)?;
        let block = &chat.log.blocks()[index];
        match block.kind {
            ChatBlockKind::Review
            | ChatBlockKind::Image
            | ChatBlockKind::Task
            | ChatBlockKind::Subtask => self.open_selected(editor),
            _ => None,
        }
    }

    /// Selects the message on screen row `row` of the chat. Returns whether
    /// it is marked, or `None` when there is no message there.
    pub(crate) fn select_at_row(&mut self, editor: &mut EditorState, row: u16) -> Option<bool> {
        let index = self.select_row(editor, row)?;
        let chat = self.active_mut(editor)?;
        Some(chat.marked_blocks().contains(&index))
    }

    /// The screen row of the selection in the chat of the active tab.
    pub(crate) fn selected_row(&mut self, editor: &mut EditorState) -> Option<u16> {
        let chat = self.active_mut(editor)?;
        let _ = chat.selected(editor)?;
        let area = chat.area(editor);
        let row = u16::try_from(chat.view.cursor.checked_sub(chat.view.top)?).ok()?;
        (row < area.height).then_some(area.row + row)
    }

    /// Selects the message on screen row `row` and returns its index.
    fn select_row(&mut self, editor: &mut EditorState, row: u16) -> Option<usize> {
        let chat = self.active_mut(editor)?;
        let area = chat.area(editor);
        if row < area.row {
            return None;
        }
        chat.settle(editor, area);
        let at = chat.view.top + usize::from(row.saturating_sub(area.row));
        let mut view = chat.view;
        let index = {
            let layout = chat.layout_for(area.width);
            let index = layout.block_at(at)?;
            view.select_row(&layout, at, area.height);
            index
        };
        chat.view = view;
        chat.place_cursor(editor, area.width);
        Some(index)
    }

    /// The notifications queued since the last call.
    pub(crate) fn take_outgoing(&mut self) -> Vec<Notice> {
        std::mem::take(&mut self.outgoing)
    }
}

#[cfg(test)]
#[path = "chat_select_tests.rs"]
mod tests;
