//! The blocks a plugin adds to its chat and changes there (decisions 0032 and
//! 0114).

use ruvi_core::chat::{
    ChatBlockKind, ChatDelta, ChatError, ChatSubject, ChatTask, ChatTaskState, NewChatBlock,
};
use ruvi_core::editor::EditorState;
use ruvi_protocols::jsonrpc::{ResponseError, error_codes};
use ruvi_protocols::plugin as wire;

use super::chat_images::{self, ChatImage};
use super::pending::check_text;
use super::{ChatTab, ChatTabs, chat_area};
use crate::external_plugins::docked_subject::check_label;
use crate::external_plugins::invalid;
use crate::external_plugins::roots::Root;

pub(super) fn bad(err: &ChatError) -> ResponseError {
    ResponseError::new(error_codes::INVALID_PARAMS, err.to_string())
}

const fn kind(kind: wire::ChatBlockKind) -> ChatBlockKind {
    match kind {
        wire::ChatBlockKind::User => ChatBlockKind::User,
        wire::ChatBlockKind::Agent => ChatBlockKind::Agent,
        wire::ChatBlockKind::Tool => ChatBlockKind::Tool,
        wire::ChatBlockKind::TurnMeta => ChatBlockKind::TurnMeta,
        wire::ChatBlockKind::Review => ChatBlockKind::Review,
        wire::ChatBlockKind::ReviewEnded => ChatBlockKind::ReviewEnded,
        wire::ChatBlockKind::Question => ChatBlockKind::Question,
        wire::ChatBlockKind::Permission => ChatBlockKind::Permission,
        wire::ChatBlockKind::Notice => ChatBlockKind::Notice,
        wire::ChatBlockKind::Warning => ChatBlockKind::Warning,
        wire::ChatBlockKind::Image => ChatBlockKind::Image,
        wire::ChatBlockKind::Task => ChatBlockKind::Task,
        wire::ChatBlockKind::Subtask => ChatBlockKind::Subtask,
    }
}

/// The line of a block of `kind`: a task has one, any other block has none.
fn task_of(
    kind: ChatBlockKind,
    task: Option<wire::ChatTask>,
) -> Result<Option<ChatTask>, ResponseError> {
    if kind.is_task() != task.is_some() {
        return Err(invalid(
            "a block of kind `task` or `subtask` has a `task`, and no other block has one",
        ));
    }
    task.map(checked).transpose()
}

fn checked(task: wire::ChatTask) -> Result<ChatTask, ResponseError> {
    for text in [&task.name, &task.note, &task.open] {
        check_text(text)?;
    }
    Ok(ChatTask {
        state: match task.state {
            wire::ChatTaskState::Working => ChatTaskState::Working,
            wire::ChatTaskState::Waiting => ChatTaskState::Waiting,
            wire::ChatTaskState::Done => ChatTaskState::Done,
            wire::ChatTaskState::Failed => ChatTaskState::Failed,
            wire::ChatTaskState::Stopped => ChatTaskState::Stopped,
        },
        name: task.name,
        note: task.note,
        open: task.open,
    })
}

/// What a message of `kind` was about. Only the user's messages have it.
fn subject_of(
    kind: ChatBlockKind,
    subject: Option<wire::ChatSubject>,
) -> Result<Option<ChatSubject>, ResponseError> {
    let Some(wire::ChatSubject { label, text }) = subject else {
        return Ok(None);
    };
    if kind != ChatBlockKind::User {
        return Err(invalid("only a `user` block has a `subject`"));
    }
    check_label(&label)?;
    check_text(&text)?;
    Ok(Some(ChatSubject { label, text }))
}

impl ChatTabs {
    /// `chat/append`: all blocks or none.
    pub(crate) fn append(
        &mut self,
        editor: &mut EditorState,
        plugin: &str,
        p: wire::ChatAppendParams,
        allowed_roots: &[Root],
    ) -> Result<(), ResponseError> {
        let options = self.images.clone();
        let chat = self.own(plugin, p.tab)?;
        chat.take_search(editor);
        let prev_version = chat.log.version();
        let mut images = Vec::new();
        let mut tasks = Vec::new();
        let mut blocks = Vec::with_capacity(p.blocks.len());
        for mut b in p.blocks {
            let kind = kind(b.kind);
            tasks.extend(task_of(kind, b.task)?.map(|task| (b.id, task)));
            if b.kind == wire::ChatBlockKind::Image {
                let (text, found) = chat_images::card(&b.text, allowed_roots, &options);
                images.extend(found.map(|(path, root)| ChatImage {
                    block: b.id,
                    path,
                    root,
                }));
                b.text = text;
            }
            blocks.push(NewChatBlock {
                id: b.id,
                kind,
                text: b.text,
                subject: subject_of(kind, b.subject)?,
            });
        }
        let delta = chat.log.append_batch(blocks).map_err(|err| bad(&err))?;
        chat.images.extend(images);
        chat.tasks.extend(tasks);
        Self::changed(chat, editor, prev_version, delta)
    }

    /// Writes the chat's new text to its buffer, keeping the cursor on the
    /// last block while the chat follows new ones.
    pub(super) fn changed(
        chat: &mut ChatTab,
        editor: &mut EditorState,
        prev_version: u64,
        delta: ChatDelta,
    ) -> Result<(), ResponseError> {
        chat.mirror.apply_delta(editor, chat.log.blocks(), delta)?;
        // The oldest blocks go when the chat is full, and their marks with them.
        if matches!(delta, ChatDelta::Appended { evicted, .. } if evicted > 0) {
            let log = &chat.log;
            chat.marked.retain(|id| log.has(*id));
            chat.pending.retain(|id| log.has(*id));
            chat.cards.retain(|card| log.has(card.block));
            chat.images.retain(|img| log.has(img.block));
            chat.tasks.retain(|id, _| log.has(*id));
        }
        let width = chat_area(editor).width;
        chat.update_layout_for_delta(width, prev_version, delta);
        if chat.view.follow {
            let cursor = chat.layout_for(width).starts.last().copied().unwrap_or(0);
            chat.view.cursor = cursor;
            chat.place_cursor(editor, width);
        }
        Ok(())
    }

    /// `chat/write`.
    pub(crate) fn write(
        &mut self,
        editor: &mut EditorState,
        plugin: &str,
        p: &wire::ChatWriteParams,
    ) -> Result<(), ResponseError> {
        let chat = self.own(plugin, p.tab)?;
        chat.take_search(editor);
        chat.end_question(p.block, editor);
        // Other text: no longer the card of that file.
        chat.images.retain(|img| img.block != p.block);
        let prev_version = chat.log.version();
        let delta = chat.log.write(p.block, &p.text).map_err(|err| bad(&err))?;
        Self::changed(chat, editor, prev_version, delta)
    }

    /// `chat/update`.
    pub(crate) fn update(
        &mut self,
        editor: &mut EditorState,
        plugin: &str,
        p: wire::ChatUpdateParams,
    ) -> Result<(), ResponseError> {
        let chat = self.own(plugin, p.tab)?;
        let task = p.task.map(checked).transpose()?;
        if task.is_some() && !chat.tasks.contains_key(&p.block) {
            return Err(invalid("only a block that is a task has a `task`"));
        }
        chat.take_search(editor);
        chat.end_question(p.block, editor);
        // Other text: no longer the card of that file.
        chat.images.retain(|img| img.block != p.block);
        let prev_version = chat.log.version();
        let delta = chat.log.update(p.block, &p.text).map_err(|err| bad(&err))?;
        chat.tasks.extend(task.map(|task| (p.block, task)));
        Self::changed(chat, editor, prev_version, delta)
    }
}

#[cfg(test)]
#[path = "chat_blocks_tests.rs"]
mod tests;
