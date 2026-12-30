//! The message area's state on the editor: the more prompt's page, and what
//! takes the bottom row before a message does.

use super::EditorState;
use crate::message_pager::MessagePager;

/// What `:s///c` asks about one match.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplaceQuestion {
    /// The text that would take its place.
    pub replacement: String,
    /// Which match it is, from 1.
    pub at: usize,
    /// How many there are.
    pub total: usize,
}

impl EditorState {
    /// Page of the status message when it is taller than the screen.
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

    /// Sets or clears the interactive `:confirm` prompt.
    pub fn set_confirm_prompt(&mut self, prompt: Option<String>) {
        self.confirm_prompt = prompt;
    }

    /// The match `:s///c` asks about, if any.
    #[must_use]
    pub const fn replace_question(&self) -> Option<&ReplaceQuestion> {
        self.replace_question.as_ref()
    }

    /// Sets or clears the match `:s///c` asks about.
    pub fn set_replace_question(&mut self, question: Option<ReplaceQuestion>) {
        self.replace_question = question;
    }
}
