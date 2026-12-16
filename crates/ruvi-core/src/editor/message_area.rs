//! The message area's state on the editor: the more prompt's page, and what
//! takes the bottom row before a message does.

use super::EditorState;
use crate::message_pager::MessagePager;

impl EditorState {
    /// Page of the status message shown by the more prompt.
    #[must_use]
    pub const fn message_pager(&self) -> &MessagePager {
        &self.message_pager
    }

    /// Mutable access to the page of the status message.
    pub const fn message_pager_mut(&mut self) -> &mut MessagePager {
        &mut self.message_pager
    }

    /// The interactive `:confirm` prompt, which the bottom row shows instead
    /// of the status message.
    #[must_use]
    pub fn confirm_prompt(&self) -> Option<&str> {
        self.confirm_prompt.as_deref()
    }
}
