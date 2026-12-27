//! What the chat tab's keys do (decision 0032): commands bound in the
//! `chat` context of `[keymaps]`, active only in a plugin's chat tab.

use std::time::Instant;

use ruvi_core::editor::EditorState;
use ruvi_core::layout::Rect;
use ruvi_core::registers::{RegisterEntry, RegisterKind};
use ruvi_modal::KeyPress;
use ruvi_modal::keymap_spec::{CHAT_CONTEXT, DefaultBinding};
use ruvi_protocols::jsonrpc::ResponseError;
use ruvi_protocols::plugin::TabFocusParams;

use super::chat_tab::{ChatStep, PendingTarget, chat_area};
use super::docked::dock_area;
use super::host_ui::PluginUi;
use super::tabs;

/// Selects the next message.
pub(crate) const NEXT_MESSAGE: &str = "chat.next_message";
/// Selects the previous message.
pub(crate) const PREV_MESSAGE: &str = "chat.prev_message";
/// Selects the first message.
pub(crate) const FIRST_MESSAGE: &str = "chat.first_message";
/// Selects the last message and follows new ones.
pub(crate) const LAST_MESSAGE: &str = "chat.last_message";
/// Copies the selected message, as `yy` copies a line.
pub(crate) const COPY_MESSAGE: &str = "chat.copy_message";
/// Goes to the text box (Insert mode).
pub(crate) const INSERT: &str = "chat.insert";
/// Marks the selected message to reply to, or unmarks it (Visual mode).
pub(crate) const MARK_MESSAGE: &str = "chat.mark_message";
/// Unmarks every message and the search highlight.
pub(crate) const CLEAR_MARKS: &str = "chat.clear_marks";
/// Opens the selected message.
pub(crate) const OPEN_MESSAGE: &str = "chat.open_message";
/// Lists what waits for the user, from every chat; works in any tab.
pub(crate) const PENDING: &str = "chat.pending";
/// Goes to what waits for the user next.
pub(crate) const NEXT_PENDING: &str = "chat.next_pending";
/// Shows the chat's card on its plugin's map.
pub(crate) const MAP: &str = "chat.map";
/// Goes to the map of the chat's plugin.
pub(crate) const OPEN_MAP: &str = "chat.open_map";
/// Scrolls one line down.
pub(crate) const SCROLL_DOWN: &str = "chat.scroll_down";
/// Scrolls one line up.
pub(crate) const SCROLL_UP: &str = "chat.scroll_up";
/// Scrolls half the chat down.
pub(crate) const HALF_PAGE_DOWN: &str = "chat.half_page_down";
/// Scrolls half the chat up.
pub(crate) const HALF_PAGE_UP: &str = "chat.half_page_up";

const fn key(keys: &'static str, action: &'static str, desc: &'static str) -> DefaultBinding {
    DefaultBinding {
        context: CHAT_CONTEXT,
        keys,
        action,
        desc,
    }
}

/// Default keys of the chat tab. The chat is not editable text, so short
/// keys are fine there.
pub(crate) const KEYS: &[DefaultBinding] = &[
    DefaultBinding {
        context: "normal",
        keys: "<leader>hp",
        action: PENDING,
        desc: "[H]arness [P]ending",
    },
    key("p", PENDING, "What waits for you"),
    key("<C-n>", NEXT_PENDING, "Next thing that waits for you"),
    key("-", MAP, "Show the chat on the map"),
    key("m", OPEN_MAP, "Go to the map; m there comes back"),
    key("j", NEXT_MESSAGE, "Next message"),
    key("<Down>", NEXT_MESSAGE, "Next message"),
    key("k", PREV_MESSAGE, "Previous message"),
    key("<Up>", PREV_MESSAGE, "Previous message"),
    key("gg", FIRST_MESSAGE, "First message"),
    key("G", LAST_MESSAGE, "Last message, following new ones"),
    key("yy", COPY_MESSAGE, "Copy the message"),
    key("i", INSERT, "Write a message"),
    key("a", INSERT, "Write a message"),
    key("I", INSERT, "Write a message"),
    key("A", INSERT, "Write a message"),
    key("v", MARK_MESSAGE, "Mark the message to reply to"),
    key("V", MARK_MESSAGE, "Mark the message to reply to"),
    key("<C-v>", MARK_MESSAGE, "Mark the message to reply to"),
    key("<Esc>", CLEAR_MARKS, "Unmark all messages"),
    key("<CR>", OPEN_MESSAGE, "Open the message"),
    key("<C-e>", SCROLL_DOWN, "Scroll one line down"),
    key("<C-y>", SCROLL_UP, "Scroll one line up"),
    key("<C-d>", HALF_PAGE_DOWN, "Scroll half the chat down"),
    key("<C-u>", HALF_PAGE_UP, "Scroll half the chat up"),
];

/// Whether `id` is one of the chat commands.
#[must_use]
pub(crate) fn is_chat_command(id: &str) -> bool {
    KEYS.iter().any(|k| k.action == id)
}

/// Told when a chat key runs outside a chat tab.
const NO_CHAT: &str = "No chat in this tab";
/// Told when nothing waits for the user.
pub(crate) const NOTHING_PENDING: &str = "Nothing pending";
/// Told when a chat has no card to show.
const NOT_ON_MAP: &str = "This chat is not on a map";

/// Copies of more lines than this are told, as Vim's `report` option.
const REPORT_LINES: usize = 2;

/// Whether screen cell `(col, row)` is in `rect`.
fn rect_has(rect: Rect, (col, row): (u16, u16)) -> bool {
    crate::rect_contains(rect, col, row)
}

impl PluginUi {
    /// Runs chat command `id` in the chat of the active tab. Returns the
    /// message to show, if any.
    pub(crate) fn chat_command(&mut self, id: &str, editor: &mut EditorState) -> Option<String> {
        if !self.chats.here(editor) {
            return Some(NO_CHAT.to_owned());
        }
        match id {
            COPY_MESSAGE => return self.copy_message(editor),
            INSERT => {
                self.docked.set_focus(editor.active_tab_id(), true);
                return None;
            }
            MARK_MESSAGE => self.chats.toggle_mark(editor),
            CLEAR_MARKS => self.chats.clear_marks(editor),
            OPEN_MESSAGE => return self.chats.open_selected(editor),
            NEXT_PENDING => return self.next_pending(editor),
            MAP => {
                let shown = self.chats.show_on_map(editor);
                return (!shown).then(|| NOT_ON_MAP.to_owned());
            }
            OPEN_MAP => self.chats.ask_for_map(editor),
            _ => {}
        }
        let step = match id {
            NEXT_MESSAGE => ChatStep::Down,
            PREV_MESSAGE => ChatStep::Up,
            FIRST_MESSAGE => ChatStep::First,
            LAST_MESSAGE => ChatStep::Last,
            SCROLL_DOWN => ChatStep::Scroll(1),
            SCROLL_UP => ChatStep::Scroll(-1),
            HALF_PAGE_DOWN => ChatStep::HalfPage(true),
            HALF_PAGE_UP => ChatStep::HalfPage(false),
            _ => return None,
        };
        let _ = self.chats.step(editor, step);
        None
    }

    /// Goes to what waits for the user next. Returns the message to show.
    fn next_pending(&mut self, editor: &mut EditorState) -> Option<String> {
        let Some(target) = self.chats.next_pending(editor) else {
            return Some(NOTHING_PENDING.to_owned());
        };
        self.go_to_pending(editor, &target, false);
        None
    }

    /// Goes to `target`, or to its card on the map when `map` is set.
    pub(crate) fn go_to_pending(
        &mut self,
        editor: &mut EditorState,
        target: &PendingTarget,
        map: bool,
    ) {
        match *target {
            PendingTarget::Block { tab, block } if !map => {
                if self.chats.go_to(editor, tab, block) {
                    // The chat takes the keys, not its text box.
                    self.docked.set_focus(tab, false);
                }
            }
            _ => self.chats.ask_for(target, map),
        }
    }

    /// `tab/focus`: goes to a tab of `plugin`, and to a block of its chat.
    pub(super) fn focus_tab(
        &mut self,
        editor: &mut EditorState,
        plugin: &str,
        params: TabFocusParams,
    ) -> Result<(), ResponseError> {
        tabs::focus(editor, &self.tabs, plugin, params)?;
        let tab = editor.active_tab_id();
        if let Some(block) = params.block
            && self.chats.select(editor, tab, block)
        {
            // The chat takes the keys, not its text box.
            self.docked.set_focus(tab, false);
        }
        Ok(())
    }

    /// Copies the selected message to the unnamed register, line-wise.
    fn copy_message(&mut self, editor: &mut EditorState) -> Option<String> {
        let mut text = self.chats.selected_text(editor)?;
        if !text.ends_with('\n') {
            text.push('\n');
        }
        let lines = text.lines().count();
        editor.yank_to_register(
            None,
            RegisterEntry {
                text,
                kind: RegisterKind::Linewise,
                block_width: None,
            },
        );
        (lines > REPORT_LINES).then(|| format!("{lines} lines yanked"))
    }

    /// Feeds `key` to the text box of the active tab; a sent message takes
    /// the chat's marks, and the chat goes to its end to follow the answer.
    /// Returns whether the box took the key.
    pub(crate) fn input_key(
        &mut self,
        key: KeyPress,
        editor: &mut EditorState,
        normal: bool,
    ) -> bool {
        let sends = self.docked.sends(key, editor);
        let mut none = Vec::new();
        let tab = editor.active_tab_id();
        let marked = self.chats.marks_mut(tab).unwrap_or(&mut none);
        let taken = self.docked.key(key, editor, normal, marked);
        if sends {
            let _ = self.chats.step(editor, ChatStep::Last);
        }
        taken
    }

    /// Why the last paste into a text box failed, once.
    pub(crate) fn take_image_notice(&mut self) -> Option<String> {
        self.docked.notice.take()
    }

    /// A left click in a chat tab: in the text box it goes there, on a
    /// message it selects it, and on a review also opens it. Returns whether
    /// the click was in the chat or its box.
    pub(crate) fn chat_click(&mut self, editor: &mut EditorState, at: (u16, u16)) -> bool {
        if !self.chats.here(editor) {
            return false;
        }
        let tab = editor.active_tab_id();
        if rect_has(dock_area(editor), at) {
            self.docked.set_focus(tab, true);
            true
        } else if rect_has(chat_area(editor), at) {
            self.docked.set_focus(tab, false);
            if !self.chats.click_answer(editor, at, Instant::now()) {
                let problem = self.chats.click(editor, at.1);
                self.docked.notice = problem;
            }
            true
        } else {
            false
        }
    }

    /// Whether `(col, row)` is in the chat of the active tab or its box,
    /// where a drag must not select the hidden buffer's text.
    pub(crate) fn over_chat(&self, editor: &EditorState, at: (u16, u16)) -> bool {
        self.chats.here(editor)
            && (rect_has(chat_area(editor), at) || rect_has(dock_area(editor), at))
    }

    /// The mode the statusline names in a chat or a home: the text box is Insert,
    /// marked messages are Visual.
    pub(crate) fn chat_mode_label(&self, editor: &EditorState) -> Option<&'static str> {
        if self.homes.here(editor).is_some() {
            let focused = self.docked.has_focus(editor.active_tab_id());
            focused.then_some("INSERT")
        } else if !self.chats.here(editor) {
            None
        } else if self.docked.has_focus(editor.active_tab_id()) {
            Some("INSERT")
        } else {
            self.chats.has_marks(editor).then_some("VISUAL")
        }
    }

    /// The mouse wheel over the chat of the active tab scrolls it by
    /// `rows`. Returns whether the active tab is a chat tab.
    pub(crate) fn chat_wheel(&mut self, editor: &mut EditorState, rows: isize) -> bool {
        self.chats.step(editor, ChatStep::Scroll(rows))
    }
}
