//! Questions asked in a chat (decision 0045): `ui/confirm` with `chat` puts
//! the question and its answers in a block of the plugin's chat. It never
//! takes the keyboard: its keys work only while its block is selected, and
//! only once its whole text was on the screen for `question_delay`.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fmt;
use std::time::{Duration, Instant};

use ruvi_core::chat::layout_cols::answers_fit;
use ruvi_core::chat::{ChatLayout, ChatRowKind};
use ruvi_core::editor::EditorState;
use ruvi_core::overlays::{DialogChoice, DialogInput};
use ruvi_modal::keymap_spec::CHAT_FILETYPE;
use ruvi_modal::{KeyPress, KeymapRegistry};
use ruvi_protocols::jsonrpc::{ResponseError, error_codes};
use ruvi_protocols::plugin::{ChatBlockRef, UiConfirmParams};
use ruvi_protocols::plugin_host::HostCall;
use ruvi_tui::ui::chat_card::{ChatCard, ChatCardState};
use serde_json::Value;

use super::blocks::bad;
use super::{ChatTab, ChatTabs, chat_area};
use crate::app::dialog::input_for_key;
use crate::external_plugins::confirm::{
    MAX_PENDING_PER_PLUGIN, ValidatedConfirm, validate_confirm,
};
use crate::external_plugins::map_cards::is_bound;
use crate::external_plugins::{invalid, to_value};

/// Whether the `ui/confirm` with `params` asks in a chat.
pub(crate) fn is_in_chat(params: &Value) -> bool {
    params.get("chat").is_some_and(|chat| !chat.is_null())
}

type Answer = Box<dyn FnOnce(Result<Value, ResponseError>) + Send>;

/// Answers the plugin once. A question that goes away without an answer
/// (its block changed, its tab closed) is cancelled.
pub(super) struct Reply(Option<Answer>);

impl Reply {
    pub(super) fn new(answer: impl FnOnce(Result<Value, ResponseError>) + Send + 'static) -> Self {
        Self(Some(Box::new(answer)))
    }

    fn send(mut self, result: Result<Value, ResponseError>) {
        if let Some(answer) = self.0.take() {
            answer(result);
        }
    }
}

impl Drop for Reply {
    fn drop(&mut self) {
        if let Some(answer) = self.0.take() {
            answer(Err(ResponseError::new(
                error_codes::REQUEST_CANCELLED,
                "the question left the chat before it was answered",
            )));
        }
    }
}

impl fmt::Debug for Reply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Reply").field(&self.0.is_some()).finish()
    }
}

/// How much of a question was on the screen.
#[derive(Clone, Copy, Debug, Default)]
struct Read {
    /// The chat's width then; another one wraps the text again.
    width: u16,
    /// Rows shown without a gap, from the first one.
    rows: usize,
    /// When the last row was shown.
    whole: Option<Instant>,
}

/// A question that waits for an answer in a block of the chat.
#[derive(Debug)]
pub(super) struct Card {
    pub(super) block: u64,
    question: ValidatedConfirm,
    reply: Reply,
    /// The highlighted answer, while the user is choosing.
    choosing: Option<usize>,
    read: Cell<Read>,
}

impl Card {
    /// Whether a key or click at `now` may answer it.
    fn takes_answer(&self, now: Instant, delay: Duration) -> bool {
        let whole = self.read.get().whole;
        whole.is_some_and(|at| now.duration_since(at) >= delay)
    }

    /// The answer `input` picks by its letter or a click.
    fn picked(&self, input: DialogInput) -> Option<usize> {
        let choices = self.question.choices();
        match input {
            DialogInput::Pick(index) => (index < choices.len()).then_some(index),
            DialogInput::Shortcut(letter) => choices.iter().position(|c| c.takes(letter)),
            _ => None,
        }
    }
}

impl ChatTab {
    /// Takes the question in `block` away, if there is one.
    pub(super) fn end_question(&mut self, block: u64, editor: &EditorState) -> Option<Card> {
        let index = self.cards.iter().position(|c| c.block == block)?;
        self.set_answers(block, Vec::new(), editor);
        Some(self.cards.remove(index))
    }

    fn set_answers(&mut self, block: u64, answers: Vec<DialogChoice>, editor: &EditorState) {
        let before = self.log.version();
        if let Ok(delta) = self.log.set_answers(block, answers) {
            self.update_layout_for_delta(chat_area(editor).width, before, delta);
        }
    }

    fn answer(&mut self, block: u64, choice: usize, editor: &EditorState) {
        if let Some(card) = self.end_question(block, editor)
            && let Some(result) = card.question.resolve_choice(choice)
        {
            card.reply.send(Ok(to_value(&result)));
        }
        self.follow_again(editor);
    }

    /// Scrolls until the highlighted answer of the question in `block` is on
    /// the screen: `<CR>` must never pick one the user doesn't see.
    fn show_choice(&mut self, block: u64, editor: &mut EditorState) {
        let card = self.cards.iter().find(|c| c.block == block);
        let Some(choice) = card.and_then(|c| c.choosing) else {
            return;
        };
        let area = self.area(editor);
        let mut view = self.view;
        {
            let layout = self.layout_for(area.width);
            let Some(rows) = self.rows_of(block, &layout) else {
                return;
            };
            let chosen = |&row: &usize| matches!(layout.rows[row].kind, ChatRowKind::Answer { index, .. } if index == choice);
            let (first, last) = (rows.clone().find(chosen), rows.rev().find(chosen));
            for row in [last, first].into_iter().flatten() {
                view.cursor = row;
                view.settle(&layout, area.height);
            }
        }
        self.view = view;
        self.place_cursor(editor, area.width);
    }

    /// Follows new blocks again if the selection is on the last one.
    fn follow_again(&mut self, editor: &EditorState) {
        let mut view = self.view;
        {
            let area = self.area(editor);
            let layout = self.layout_for(area.width);
            view.select_row(&layout, view.cursor, area.height);
        }
        self.view = view;
    }

    /// The questions as `render` draws them, by the index of their block.
    pub(super) fn shown_cards(
        &self,
        selected: Option<usize>,
        input_focused: bool,
    ) -> BTreeMap<usize, ChatCard<'_>> {
        let blocks = self.log.blocks();
        let card = |card: &'_ Card| blocks.iter().position(|b| b.id == card.block);
        let state = |card: &Card, index| match card.choosing {
            _ if card.read.get().whole.is_none() => ChatCardState::Unread,
            _ if input_focused || selected != Some(index) => ChatCardState::Idle,
            Some(choice) => ChatCardState::Choosing(choice),
            None => ChatCardState::Selected,
        };
        self.cards
            .iter()
            .filter_map(|c| Some((card(c)?, c)))
            .map(|(index, c)| {
                let choices = c.question.choices();
                let state = state(c, index);
                (index, ChatCard { choices, state })
            })
            .collect()
    }

    /// Notes at `now` which rows of its questions the last frame drew.
    fn note_shown(&self, editor: &EditorState, now: Instant) {
        let area = self.area(editor);
        let layout = self.layout_for(area.width);
        let mut view = self.view;
        self.reconcile(&mut view, editor, &layout);
        view.settle(&layout, area.height);
        let bottom = view.top + usize::from(area.height);
        for card in &self.cards {
            let Some(rows) = self.rows_of(card.block, &layout) else {
                continue;
            };
            let mut read = card.read.get();
            if read.width != area.width {
                read = Read {
                    width: area.width,
                    ..Read::default()
                };
            }
            let first = view.top.saturating_sub(rows.start);
            let end = bottom.min(rows.end).saturating_sub(rows.start);
            if first <= read.rows {
                read.rows = read.rows.max(end);
            }
            let fits = answers_fit(card.question.choices(), area.width);
            if fits && read.rows >= rows.len() {
                read.whole = read.whole.or(Some(now));
            }
            card.read.set(read);
        }
    }

    fn rows_of(&self, block: u64, layout: &ChatLayout) -> Option<std::ops::Range<usize>> {
        let index = self.log.blocks().iter().position(|b| b.id == block)?;
        Some(*layout.starts.get(index)?..*layout.ends.get(index)?)
    }
}

impl ChatTabs {
    /// Asks `call`, a `ui/confirm` with `chat`, in that block. A refused one
    /// is answered at once.
    pub(crate) fn ask(&mut self, editor: &mut EditorState, mut call: HostCall) {
        let params = std::mem::take(&mut call.params);
        let plugin = call.plugin.clone();
        let reply = Reply::new(|result| call.respond(result));
        match serde_json::from_value(params) {
            Ok(params) => self.ask_in(editor, &plugin, &params, reply),
            Err(err) => reply.send(Err(invalid(format!("bad ui/confirm params: {err}")))),
        }
    }

    pub(super) fn ask_in(
        &mut self,
        editor: &mut EditorState,
        plugin: &str,
        params: &UiConfirmParams,
        reply: Reply,
    ) {
        match self.put(editor, plugin, params) {
            Ok((chat, block, question)) => chat.cards.push(Card {
                block,
                question,
                reply,
                choosing: None,
                read: Cell::default(),
            }),
            Err(err) => reply.send(Err(err)),
        }
    }

    /// Shows the question of `params` in its block.
    fn put(
        &mut self,
        editor: &mut EditorState,
        plugin: &str,
        params: &UiConfirmParams,
    ) -> Result<(&mut ChatTab, u64, ValidatedConfirm), ResponseError> {
        let (mut question, ChatBlockRef { tab, block }) = self.check(plugin, params)?;
        question.bind_approve(self.options.approve_key);
        let chat = self.own(plugin, tab)?;
        chat.take_search(editor);
        let before = chat.log.version();
        let delta = chat.log.update(block, &question.chat_text());
        Self::changed(chat, editor, before, delta.map_err(|err| bad(&err))?)?;
        chat.set_answers(block, question.choices().to_vec(), editor);
        Ok((chat, block, question))
    }

    /// `params` checked, and where it asks.
    fn check(
        &mut self,
        plugin: &str,
        params: &UiConfirmParams,
    ) -> Result<(ValidatedConfirm, ChatBlockRef), ResponseError> {
        let at = params.chat.ok_or_else(|| invalid("no `chat`"))?;
        let question = validate_confirm(plugin, params)?;
        let own = self.tabs.iter().filter(|t| t.plugin == plugin);
        if own.map(|t| t.cards.len()).sum::<usize>() >= MAX_PENDING_PER_PLUGIN {
            return Err(invalid("too many questions wait in the chat"));
        }
        if self
            .own(plugin, at.tab)?
            .cards
            .iter()
            .any(|c| c.block == at.block)
        {
            return Err(invalid(format!("block {} already asks", at.block)));
        }
        Ok((question, at))
    }

    /// Feeds `key` to the question on the selected block of the active tab.
    /// `<CR>` starts choosing; an answer's letter picks it at
    /// once, unless `[keymaps]` uses the key in a chat. The approve key
    /// picks the yes even then, so `y` copies everywhere else. While the user is
    /// choosing, the question has every key. Returns whether it took the key.
    pub(crate) fn answer_key(
        &mut self,
        key: KeyPress,
        editor: &mut EditorState,
        registry: &KeymapRegistry,
        now: Instant,
    ) -> bool {
        let delay = self.options.question_delay;
        let Some(chat) = self.active_mut(editor).filter(|c| !c.cards.is_empty()) else {
            return false;
        };
        let selected = chat
            .selected(editor)
            .map(|index| chat.log.blocks()[index].id);
        for card in chat.cards.iter_mut().filter(|c| Some(c.block) != selected) {
            card.choosing = None;
        }
        let Some(card) = chat.cards.iter_mut().find(|c| Some(c.block) == selected) else {
            return false;
        };
        let (block, input) = (card.block, input_for_key(key));
        let picked = input.and_then(|input| card.picked(input));
        let count = card.question.choices().len();
        let approves = picked.is_some_and(|at| card.question.choices()[at].approve);
        let answered = match (card.choosing, input) {
            (None, Some(DialogInput::Confirm)) => {
                if card.takes_answer(now, delay) {
                    card.choosing = Some(card.question.first_choice());
                    // What comes meanwhile must not move the selection.
                    chat.view.follow = false;
                    chat.show_choice(block, editor);
                }
                return true;
            }
            (None, _)
                if picked.is_none()
                    || (!approves && is_bound(registry, CHAT_FILETYPE, key.normalized())) =>
            {
                return false;
            }
            (Some(at), Some(DialogInput::Next | DialogInput::SelectNext)) => {
                card.choosing = Some((at + 1) % count);
                None
            }
            (Some(at), Some(DialogInput::Prev | DialogInput::SelectPrev)) => {
                card.choosing = Some((at + count - 1) % count);
                None
            }
            (Some(_), Some(DialogInput::Cancel)) => {
                card.choosing = None;
                chat.follow_again(editor);
                return true;
            }
            (Some(at), Some(DialogInput::Confirm)) => Some(at),
            _ => picked,
        };
        let ready = card.takes_answer(now, delay);
        if let Some(choice) = answered.filter(|_| ready) {
            chat.answer(block, choice, editor);
        } else {
            chat.show_choice(block, editor);
        }
        true
    }

    /// A click anywhere on the row of an answer picks it, as in a dialog.
    /// Returns whether there is one.
    pub(crate) fn click_answer(
        &mut self,
        editor: &mut EditorState,
        (_, row): (u16, u16),
        now: Instant,
    ) -> bool {
        let delay = self.options.question_delay;
        let Some(chat) = self.active_mut(editor) else {
            return false;
        };
        let area = chat.area(editor);
        if row < area.row {
            return false;
        }
        for card in &mut chat.cards {
            card.choosing = None;
        }
        chat.settle(editor, area);
        let at = chat.view.top + usize::from(row.saturating_sub(area.row));
        let line = chat.layout_for(area.width).rows.get(at).copied();
        let Some((index, ChatRowKind::Answer { index: choice, .. })) =
            line.map(|l| (l.block, l.kind))
        else {
            return false;
        };
        let block = chat.log.blocks()[index].id;
        let Some(card) = chat.cards.iter().find(|c| c.block == block) else {
            return false;
        };
        if card.takes_answer(now, delay) {
            chat.answer(block, choice, editor);
        }
        true
    }

    /// Notes at `now` that a frame drew the chat of the active tab with
    /// nothing over it.
    pub(crate) fn note_shown(&self, editor: &EditorState, now: Instant) {
        let tab = editor.active_tab_id();
        if let Some(chat) = self.tabs.iter().find(|t| t.tab == tab) {
            chat.note_shown(editor, now);
        }
    }
}

#[cfg(test)]
#[path = "chat_card_tests.rs"]
mod tests;
