//! The message line and its history (`:messages`, `:help :messages`).
//!
//! Every message shown on the command line is recorded once, at the point it
//! is set, in a bounded log that `:messages` shows and `:messages clear`
//! empties. Questions waiting for an answer (confirm prompts) are shown
//! without being recorded, as in Vim.

use std::collections::VecDeque;

use crate::ModalEngine;

/// Most messages `:messages` keeps; the oldest is dropped first (Neovim's default).
pub const MESSAGE_HISTORY_LEN: usize = 500;

/// The message currently on the command line plus the log of shown messages.
#[derive(Debug, Default)]
pub(crate) struct MessageLine {
    current: Option<String>,
    /// The current message says that something went wrong.
    error: bool,
    /// The current message was set while the command line covered it.
    unread: bool,
    history: VecDeque<String>,
}

impl MessageLine {
    /// Shows `message` and records it in the history.
    pub(crate) fn show(&mut self, message: String) {
        if !message.is_empty() {
            if self.history.len() == MESSAGE_HISTORY_LEN {
                self.history.pop_front();
            }
            self.history.push_back(message.clone());
        }
        self.current = Some(message);
        self.error = false;
    }

    /// Shows a question waiting for an answer, without recording it.
    pub(crate) fn prompt(&mut self, question: String) {
        self.current = Some(question);
        self.error = false;
    }

    /// Clears the command line; the history is kept.
    pub(crate) fn clear(&mut self) {
        self.current = None;
        self.error = false;
    }

    pub(crate) fn current(&self) -> Option<&str> {
        self.current.as_deref()
    }

    pub(crate) fn history(&self) -> impl ExactSizeIterator<Item = &str> {
        self.history.iter().map(String::as_str)
    }

    pub(crate) fn clear_history(&mut self) {
        self.history.clear();
    }
}

impl ModalEngine {
    /// Returns the current status or error message, if any.
    #[must_use]
    pub fn status_message(&self) -> Option<&str> {
        self.status_message.current()
    }

    /// Shows `Some(message)` and records it in the `:messages` history, or
    /// clears the command line on `None` (the history is kept).
    pub fn set_status_message(&mut self, msg: Option<String>) {
        match msg {
            Some(message) => self.status_message.show(message),
            None => self.status_message.clear(),
        }
    }

    /// Shows that something went wrong, and records it like any message.
    pub fn show_error(&mut self, message: String) {
        self.status_message.show(message);
        self.status_message.error = true;
    }

    /// Whether the message on the command line is an error.
    #[must_use]
    pub const fn message_is_error(&self) -> bool {
        self.status_message.error
    }

    /// Notes that the message could not be read, because a command line
    /// covers it, or that it now can.
    pub const fn set_message_unread(&mut self, unread: bool) {
        self.status_message.unread = unread;
    }

    /// Whether the message was still unread, and counts it as read.
    pub const fn take_unread_message(&mut self) -> bool {
        std::mem::replace(&mut self.status_message.unread, false)
    }

    /// Returns the shown messages, oldest first, newest last (`:messages`).
    pub fn message_history(&self) -> impl ExactSizeIterator<Item = &str> {
        self.status_message.history()
    }

    /// Empties the message history (`:messages clear`).
    pub fn clear_message_history(&mut self) {
        self.status_message.clear_history();
    }

    /// Shows `message` and records it in the history.
    pub(crate) fn show_message(&mut self, message: String) {
        self.status_message.show(message);
    }

    pub(crate) fn clear_message_history_outcome(&mut self) -> crate::DispatchOutcome {
        self.clear_message_history();
        crate::DispatchOutcome::Continue
    }
}

#[cfg(test)]
mod tests {
    use super::{MESSAGE_HISTORY_LEN, MessageLine};

    /// `:messages` lists each shown message once, oldest first.
    #[test]
    fn show_records_each_message_in_order() {
        let mut line = MessageLine::default();
        line.show("first".to_owned());
        line.show("second".to_owned());
        assert_eq!(line.current(), Some("second"));
        assert_eq!(line.history().collect::<Vec<_>>(), ["first", "second"]);
    }

    /// The history is bounded: past the limit the oldest message goes first.
    #[test]
    fn history_drops_the_oldest_past_the_limit() {
        let mut line = MessageLine::default();
        for n in 0..=MESSAGE_HISTORY_LEN {
            line.show(n.to_string());
        }
        assert_eq!(line.history().len(), MESSAGE_HISTORY_LEN);
        assert_eq!(line.history().next(), Some("1"));
        assert_eq!(
            line.history().last(),
            Some(MESSAGE_HISTORY_LEN.to_string().as_str())
        );
    }

    /// Questions, empty messages and clearing the line leave the history alone.
    #[test]
    fn prompts_empty_messages_and_clears_are_not_recorded() {
        let mut line = MessageLine::default();
        line.show("kept".to_owned());
        line.prompt("Save changes? (y/n)".to_owned());
        assert_eq!(line.current(), Some("Save changes? (y/n)"));
        line.show(String::new());
        line.clear();
        assert_eq!(line.current(), None);
        assert_eq!(line.history().collect::<Vec<_>>(), ["kept"]);
        line.clear_history();
        assert_eq!(line.history().len(), 0);
    }
}
