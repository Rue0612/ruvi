//! A plugin's chat tab (decision 0032): a tab opened with `chat: true`, whose
//! one window shows an empty scratch buffer of filetype [`CHAT_FILETYPE`],
//! so the chat's keys are ordinary `[keymaps]` of the `chat` context. Ruvi
//! draws the chat's blocks over that window, like the map tab, and the
//! buffer carries the tab's title so the statusline names the chat.

use compact_str::CompactString;
use ruvi_core::chat::{ChatBlockKind, ChatError, ChatLayout, ChatLog, ChatMove, ChatView};
use ruvi_core::editor::{BufferId, EditorState, TabId};
use ruvi_core::layout::Rect;
use ruvi_modal::keymap_spec::CHAT_FILETYPE;
use ruvi_protocols::jsonrpc::{ResponseError, error_codes};
use ruvi_protocols::plugin::{self as wire, PERMISSION_DENIED};
use ruvi_tui::ui::chat::render_chat;
use ruvi_tui::ui::{CellGrid, UiTheme};

use super::map_tab::map_area;
use crate::config::{ChatMoveName, RuviConfig};

/// One plugin's chat in one tab.
#[derive(Clone, Debug)]
struct ChatTab {
    tab: TabId,
    plugin: String,
    log: ChatLog,
    view: ChatView,
}

/// How j and k move, from `config.toml`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ChatOptions {
    /// `chat_move`.
    pub(crate) how: ChatMove,
    /// `chat_block_max_height`.
    pub(crate) max_height: f64,
}

impl Default for ChatOptions {
    fn default() -> Self {
        Self::of(&RuviConfig::default())
    }
}

impl ChatOptions {
    /// The chat settings of `config`.
    pub(crate) const fn of(config: &RuviConfig) -> Self {
        Self {
            how: match config.chat_move {
                ChatMoveName::Mixed => ChatMove::Mixed,
                ChatMoveName::Block => ChatMove::Block,
                ChatMoveName::Line => ChatMove::Line,
            },
            max_height: config.chat_block_max_height,
        }
    }
}

/// The chat tabs plugins opened.
#[derive(Clone, Debug, Default)]
pub(crate) struct ChatTabs {
    tabs: Vec<ChatTab>,
    pub(crate) options: ChatOptions,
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
    }
}

/// The chat's area: the tab's window above its statusline.
fn chat_area(editor: &EditorState) -> Rect {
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
        plugin: &str,
        p: wire::ChatAppendParams,
    ) -> Result<(), ResponseError> {
        let chat = self.own(plugin, p.tab)?;
        let mut log = chat.log.clone();
        for block in p.blocks {
            log.append(block.id, kind(block.kind), &block.text)
                .map_err(|err| bad(&err))?;
        }
        chat.log = log;
        Ok(())
    }

    /// `chat/write`.
    pub(crate) fn write(
        &mut self,
        plugin: &str,
        p: &wire::ChatWriteParams,
    ) -> Result<(), ResponseError> {
        let chat = self.own(plugin, p.tab)?;
        chat.log.write(p.block, &p.text).map_err(|err| bad(&err))
    }

    /// `chat/update`.
    pub(crate) fn update(
        &mut self,
        plugin: &str,
        p: &wire::ChatUpdateParams,
    ) -> Result<(), ResponseError> {
        let chat = self.own(plugin, p.tab)?;
        chat.log.update(p.block, &p.text).map_err(|err| bad(&err))
    }

    /// Forgets the chats of closed tabs and of plugins not in `running`.
    pub(crate) fn retain(&mut self, editor: &EditorState, running: &[String]) {
        let open = editor.tab_order();
        self.tabs
            .retain(|t| open.contains(&t.tab) && running.contains(&t.plugin));
    }

    /// Whether the active tab is a chat tab.
    pub(crate) fn here(&self, editor: &EditorState) -> bool {
        self.tabs.iter().any(|t| t.tab == editor.active_tab_id())
    }

    /// Moves in the chat of the active tab. Returns whether it is a chat tab.
    pub(crate) fn step(&mut self, editor: &EditorState, step: ChatStep) -> bool {
        let options = self.options;
        let area = chat_area(editor);
        let Some(chat) = self
            .tabs
            .iter_mut()
            .find(|t| t.tab == editor.active_tab_id())
        else {
            return false;
        };
        let layout = ChatLayout::new(chat.log.blocks(), area.width);
        chat.view.settle(&layout, area.height);
        let max = ChatView::max_block_rows(area.height, options.max_height);
        let half = isize::try_from(area.height / 2).unwrap_or(1).max(1);
        match step {
            ChatStep::Down => chat.view.down(&layout, options.how, max),
            ChatStep::Up => chat.view.up(&layout, options.how, max),
            ChatStep::First => chat.view.first(&layout),
            ChatStep::Last => chat.view.last(&layout),
            ChatStep::Scroll(rows) => chat.view.scroll(&layout, rows, area.height),
            ChatStep::HalfPage(down) => {
                chat.view
                    .scroll(&layout, if down { half } else { -half }, area.height);
            }
        }
        if !matches!(step, ChatStep::Scroll(_) | ChatStep::HalfPage(_)) {
            chat.view.settle(&layout, area.height);
        }
        true
    }

    /// The text of the selected block in the chat of the active tab.
    pub(crate) fn selected_text(&mut self, editor: &EditorState) -> Option<String> {
        let area = chat_area(editor);
        let chat = self
            .tabs
            .iter_mut()
            .find(|t| t.tab == editor.active_tab_id())?;
        let layout = ChatLayout::new(chat.log.blocks(), area.width);
        chat.view.settle(&layout, area.height);
        let index = chat.view.selected(&layout)?;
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
        let area = chat_area(editor);
        let Some(chat) = self.tabs.iter().find(|t| t.tab == editor.active_tab_id()) else {
            return;
        };
        let layout = ChatLayout::new(chat.log.blocks(), area.width);
        let mut view = chat.view;
        view.settle(&layout, area.height);
        let theme = theme.for_plugin(&chat.plugin);
        render_chat(grid, area, chat.log.blocks(), &layout, &view, &theme);
        if !input_focused {
            grid.set_cursor(None, grid.cursor_shape());
        }
    }
}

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
