//! What the chat tab's keys do (decision 0032): commands bound in the
//! `chat` context of `[keymaps]`, active only in a plugin's chat tab.

use ruvi_core::editor::EditorState;
use ruvi_core::registers::{RegisterEntry, RegisterKind};
use ruvi_modal::keymap_spec::{CHAT_CONTEXT, DefaultBinding};

use super::chat_tab::ChatStep;
use super::host_ui::PluginUi;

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
    key("j", NEXT_MESSAGE, "Next message"),
    key("<Down>", NEXT_MESSAGE, "Next message"),
    key("k", PREV_MESSAGE, "Previous message"),
    key("<Up>", PREV_MESSAGE, "Previous message"),
    key("gg", FIRST_MESSAGE, "First message"),
    key("G", LAST_MESSAGE, "Last message, following new ones"),
    key("yy", COPY_MESSAGE, "Copy the message"),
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

/// Copies of more lines than this are told, as Vim's `report` option.
const REPORT_LINES: usize = 2;

impl PluginUi {
    /// Runs chat command `id` in the chat of the active tab. Returns the
    /// message to show, if any.
    pub(crate) fn chat_command(&mut self, id: &str, editor: &mut EditorState) -> Option<String> {
        if id == COPY_MESSAGE {
            return self.copy_message(editor);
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
        (!self.chats.step(editor, step)).then(|| NO_CHAT.to_owned())
    }

    /// Copies the selected message to the unnamed register, line-wise.
    fn copy_message(&mut self, editor: &mut EditorState) -> Option<String> {
        if !self.chats.here(editor) {
            return Some(NO_CHAT.to_owned());
        }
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

    /// The mouse wheel over the chat of the active tab scrolls it by
    /// `rows`. Returns whether the active tab is a chat tab.
    pub(crate) fn chat_wheel(&mut self, editor: &mut EditorState, rows: isize) -> bool {
        self.chats.step(editor, ChatStep::Scroll(rows))
    }
}
