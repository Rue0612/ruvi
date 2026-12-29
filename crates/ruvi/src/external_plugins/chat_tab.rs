//! A plugin's chat tab (decision 0032): a tab opened with `chat: true`, whose
//! one window shows an empty scratch buffer of filetype [`CHAT_FILETYPE`],
//! so the chat's keys are ordinary `[keymaps]` of the `chat` context. Ruvi
//! draws the chat's blocks over that window, like the map tab, and the
//! buffer carries the tab's title so the statusline names the chat.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::time::Duration;

use compact_str::CompactString;
use ruvi_core::chat::{
    ChatBlockKind, ChatDelta, ChatError, ChatLayout, ChatLog, ChatMove, ChatRowKind, ChatView,
};
use ruvi_core::editor::{BufferId, EditorState, TabId};
use ruvi_core::flow::FlowSession;
use ruvi_core::flow::map::MapView;
use ruvi_core::layout::Rect;
use ruvi_modal::keymap_spec::CHAT_FILETYPE;
use ruvi_protocols::jsonrpc::{ResponseError, error_codes};
use ruvi_protocols::plugin::{self as wire, PERMISSION_DENIED};
use ruvi_tui::ui::chat::{ChatFrame, chat_cursor, render_chat};
use ruvi_tui::ui::{CellGrid, CursorShape, UiTheme};

use super::chat_images::{self, ChatImage};
use super::chat_mirror::ChatMirror;
use super::host_ui::Notice;
use super::map_tab::map_area;
use super::roots::Root;
use crate::config::{ChatMoveName, RuviConfig};
use crate::images::config::ImagesConfig;

/// One plugin's chat in one tab.
#[derive(Debug)]
struct ChatTab {
    tab: TabId,
    plugin: String,
    log: ChatLog,
    view: ChatView,
    mirror: ChatMirror,
    layout_cache: RefCell<CachedLayout>,
    /// Ids of the blocks marked to reply to, in chat order.
    marked: Vec<u64>,
    /// Ids of the blocks that wait for the user, in chat order.
    pending: Vec<u64>,
    /// The questions asked in the chat.
    cards: Vec<Card>,
    /// The file of each image card.
    pub(super) images: Vec<ChatImage>,
    /// The chat's name, as its tab shows it.
    title: String,
    /// The way to the chat on its plugin's map, when it has one.
    trail: Vec<String>,
    /// What the pending list calls the chat; its title when empty.
    name: String,
    /// The map of its minimap.
    map: Option<(MapView, FlowSession)>,
}

impl ChatTab {
    /// Moves the selection to the cursor when a search moved it in the
    /// chat's buffer since the selection last matched it.
    fn reconcile(&self, view: &mut ChatView, editor: &EditorState, layout: &ChatLayout) {
        if editor.active_buffer_id() != self.mirror.buffer || editor.cursor() == self.mirror.cursor
        {
            return;
        }
        if let Some(row) = self.row_at_cursor(editor, layout) {
            view.select_row(layout, row);
        }
    }

    /// The chat row the cursor of its buffer, the active one, is on.
    fn row_at_cursor(&self, editor: &EditorState, layout: &ChatLayout) -> Option<usize> {
        let rope = editor.active_buffer().rope();
        let byte = rope.char_to_byte(editor.cursor().0.min(rope.len_chars()));
        let (block, offset) = self.mirror.locate(byte)?;
        layout.row_of(block, offset)
    }

    /// Keeps a search's move before new text arrives, which would otherwise
    /// be taken for the selection's own cursor.
    fn take_search(&mut self, editor: &EditorState) {
        if editor.active_buffer_id() != self.mirror.buffer || editor.cursor() == self.mirror.cursor
        {
            return;
        }
        let width = chat_area(editor).width;
        let mut view = self.view;
        {
            let layout = self.layout_for(width);
            self.reconcile(&mut view, editor, &layout);
        }
        self.view = view;
        self.mirror.cursor = editor.cursor();
    }

    /// Takes in a search's move, then puts the buffer's cursor on the
    /// selected row, so the next search starts there.
    pub(super) fn settle(&mut self, editor: &mut EditorState, area: Rect) {
        let mut view = self.view;
        {
            let layout = self.layout_for(area.width);
            self.reconcile(&mut view, editor, &layout);
            view.settle(&layout, area.height);
        }
        self.view = view;
        self.place_cursor(editor, area.width);
    }

    pub(super) fn place_cursor(&mut self, editor: &mut EditorState, width: u16) {
        if editor.active_buffer_id() != self.mirror.buffer {
            return;
        }
        let layout = self.layout_for(width);
        // A cursor already on the selected row stays, on its match.
        if self.row_at_cursor(editor, &layout) == Some(self.view.cursor) {
            drop(layout);
            self.mirror.cursor = editor.cursor();
            return;
        }
        let at = layout
            .rows
            .get(self.view.cursor)
            .and_then(|row| match row.kind {
                ChatRowKind::Text { start, .. } => self.mirror.char_at(editor, row.block, start),
                _ => self.mirror.char_at(editor, row.block, 0),
            });
        drop(layout);
        if let Some(at) = at {
            editor.set_cursor(at);
            self.mirror.cursor = editor.cursor();
        }
    }
}

/// How j and k move, from `config.toml`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ChatOptions {
    /// `chat_move`.
    pub(crate) how: ChatMove,
    /// `chat_block_max_height`.
    pub(crate) max_height: f64,
    /// `question_delay`.
    pub(crate) question_delay: Duration,
    /// The key that says yes (`[keymaps.dialog]`).
    pub(crate) approve_key: char,
}

impl Default for ChatOptions {
    fn default() -> Self {
        Self::of(&RuviConfig::default())
    }
}

impl ChatOptions {
    /// The chat settings of `config`.
    pub(crate) fn of(config: &RuviConfig) -> Self {
        Self {
            how: match config.chat_move {
                ChatMoveName::Mixed => ChatMove::Mixed,
                ChatMoveName::Block => ChatMove::Block,
                ChatMoveName::Line => ChatMove::Line,
            },
            max_height: config.chat_block_max_height,
            question_delay: config.question_delay(),
            approve_key: config.approve_key(),
        }
    }
}

/// The chat tabs plugins opened.
#[derive(Debug, Default)]
pub(crate) struct ChatTabs {
    tabs: Vec<ChatTab>,
    pub(crate) options: ChatOptions,
    pub(super) images: ImagesConfig,
    outgoing: Vec<Notice>,
    /// What waits for the user outside the open chats, by plugin.
    items: BTreeMap<String, Vec<wire::UiPendingItem>>,
    /// Keys and what they do, on the line that says where a chat is.
    place_keys: Vec<(String, String)>,
}

/// A move in the chat of the active tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChatStep {
    /// One step down (`j`).
    Down,
    /// One step up (`k`).
    Up,
    /// The first block (`gg`).
    First,
    /// The last block, following new ones (`G`).
    Last,
    /// Scroll by rows, down when positive.
    Scroll(isize),
    /// Scroll half the chat's height, down when `true`.
    HalfPage(bool),
}

fn denied(message: impl Into<String>) -> ResponseError {
    ResponseError::new(PERMISSION_DENIED, message.into())
}

fn bad(err: &ChatError) -> ResponseError {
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
    }
}

/// The chat's area: the tab's window above its statusline.
pub(crate) fn chat_area(editor: &EditorState) -> Rect {
    map_area(editor)
}

impl ChatTabs {
    /// Makes tab `tab`, just opened by `plugin`, a chat tab: its window's
    /// buffer becomes an empty scratch buffer of filetype [`CHAT_FILETYPE`]
    /// named `title`, with no gutter.
    pub(crate) fn open(
        &mut self,
        editor: &mut EditorState,
        tab: TabId,
        plugin: &str,
        title: Option<&str>,
    ) {
        let Some(&window) = editor.tabs().get(&tab).and_then(|w| w.first()) else {
            return;
        };
        let Some(buffer) = editor.window(window).map(|w| w.buffer_id) else {
            return;
        };
        chat_buffer(editor, buffer, title);
        let _ = editor.hide_window_gutter(window);
        self.tabs.push(ChatTab {
            tab,
            plugin: plugin.to_owned(),
            log: ChatLog::default(),
            view: ChatView::following(),
            mirror: ChatMirror::new(buffer),
            layout_cache: RefCell::new(CachedLayout::default()),
            marked: Vec::new(),
            pending: Vec::new(),
            cards: Vec::new(),
            images: Vec::new(),
            title: title.unwrap_or(CHAT_FILETYPE).to_owned(),
            trail: Vec::new(),
            name: String::new(),
            map: None,
        });
    }

    fn own(&mut self, plugin: &str, tab: wire::TabRef) -> Result<&mut ChatTab, ResponseError> {
        self.tabs
            .iter_mut()
            .find(|t| t.tab.0 == tab.0 && t.plugin == plugin)
            .ok_or_else(|| denied(format!("tab {} has no chat of this plugin", tab.0)))
    }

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
        let blocks = p.blocks.into_iter().map(|mut b| {
            if b.kind == wire::ChatBlockKind::Image {
                let (text, found) = chat_images::card(&b.text, allowed_roots, &options);
                images.extend(found.map(|(path, root)| ChatImage {
                    block: b.id,
                    path,
                    root,
                }));
                b.text = text;
            }
            (b.id, kind(b.kind), b.text)
        });
        let delta = chat.log.append_batch(blocks).map_err(|err| bad(&err))?;
        chat.images.extend(images);
        Self::changed(chat, editor, prev_version, delta)
    }

    /// Writes the chat's new text to its buffer, keeping the cursor on the
    /// last block while the chat follows new ones.
    fn changed(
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
        p: &wire::ChatUpdateParams,
    ) -> Result<(), ResponseError> {
        let chat = self.own(plugin, p.tab)?;
        chat.take_search(editor);
        chat.end_question(p.block, editor);
        // Other text: no longer the card of that file.
        chat.images.retain(|img| img.block != p.block);
        let prev_version = chat.log.version();
        let delta = chat.log.update(p.block, &p.text).map_err(|err| bad(&err))?;
        Self::changed(chat, editor, prev_version, delta)
    }

    /// Forgets the chats of closed tabs and of plugins not in `running`.
    pub(crate) fn retain(&mut self, editor: &EditorState, running: &[String]) {
        let open = editor.tab_order();
        self.tabs
            .retain(|t| open.contains(&t.tab) && running.contains(&t.plugin));
        self.items.retain(|plugin, _| running.contains(plugin));
    }

    /// Whether the active tab is a chat tab.
    pub(crate) fn here(&self, editor: &EditorState) -> bool {
        self.tabs.iter().any(|t| t.tab == editor.active_tab_id())
    }

    /// Moves in the chat of the active tab. Returns whether it is a chat tab.
    pub(crate) fn step(&mut self, editor: &mut EditorState, step: ChatStep) -> bool {
        let options = self.options;
        let Some(chat) = self.active_mut(editor) else {
            return false;
        };
        let area = chat.area(editor);
        chat.settle(editor, area);
        let max = ChatView::max_block_rows(area.height, options.max_height);
        let half = isize::try_from(area.height / 2).unwrap_or(1).max(1);
        let mut view = chat.view;
        {
            let layout = chat.layout_for(area.width);
            match step {
                ChatStep::Down => view.down(&layout, options.how, max),
                ChatStep::Up => view.up(&layout, options.how, max),
                ChatStep::First => view.first(&layout),
                ChatStep::Last => view.last(&layout),
                ChatStep::Scroll(rows) => view.scroll(&layout, rows, area.height),
                ChatStep::HalfPage(down) => {
                    view.scroll(&layout, if down { half } else { -half }, area.height);
                }
            }
            if !matches!(step, ChatStep::Scroll(_) | ChatStep::HalfPage(_)) {
                view.settle(&layout, area.height);
            }
        }
        chat.view = view;
        chat.place_cursor(editor, area.width);
        true
    }

    /// The text of the selected block in the chat of the active tab.
    pub(crate) fn selected_text(&mut self, editor: &mut EditorState) -> Option<String> {
        let chat = self.active_mut(editor)?;
        let area = chat.area(editor);
        chat.settle(editor, area);
        let index = {
            let layout = chat.layout_for(area.width);
            chat.view.selected(&layout)?
        };
        chat.log.blocks().get(index).map(|b| b.text.clone())
    }

    /// Draws the chat of the active tab over its window, and hides the
    /// editor's cursor there unless `input_focused` (the tab's docked input
    /// has the keys and its own cursor).
    pub(crate) fn render(
        &self,
        editor: &EditorState,
        grid: &mut CellGrid,
        theme: &UiTheme,
        input_focused: bool,
    ) {
        let Some(chat) = self.tabs.iter().find(|t| t.tab == editor.active_tab_id()) else {
            return;
        };
        let area = chat.area(editor);
        let layout = chat.layout_for(area.width);
        let mut view = chat.view;
        chat.reconcile(&mut view, editor, &layout);
        view.settle(&layout, area.height);
        let theme = theme.for_plugin(&chat.plugin);
        let frame = ChatFrame {
            blocks: chat.log.blocks(),
            layout: &layout,
            view: &view,
            matches: &chat.mirror.matches_by_block(editor),
            marked: &chat.marked_blocks(),
            cards: &chat.shown_cards(view.selected(&layout), input_focused),
        };
        render_chat(grid, area, &frame, &theme);
        self.render_place(chat, editor, grid, &theme);
        if !input_focused {
            grid.set_cursor(chat_cursor(area, &frame), CursorShape::Block);
        }
    }
}

#[path = "chat_card.rs"]
mod card;

#[path = "chat_layout.rs"]
mod layout;

#[path = "chat_select.rs"]
mod select;

#[path = "chat_pending.rs"]
mod pending;

#[path = "chat_place.rs"]
mod place;

use self::card::Card;
pub(crate) use self::card::is_in_chat;
use self::layout::CachedLayout;
pub(crate) use self::pending::{PendingItem, PendingTarget};

/// Makes `buffer` the chat's empty scratch buffer, named `title`.
fn chat_buffer(editor: &mut EditorState, buffer: BufferId, title: Option<&str>) {
    let _ = editor.set_scratch(buffer);
    let _ = editor.set_unsaved_name(buffer, title.map(CompactString::from));
    let _ = editor.set_view_buffer(buffer);
    if let Some(buf) = editor.buffer_mut(buffer) {
        buf.set_filetype(Some(CompactString::new(CHAT_FILETYPE)));
    }
}

#[cfg(test)]
#[path = "chat_tab_tests.rs"]
mod tests;
