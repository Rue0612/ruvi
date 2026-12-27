//! The message line and its history (`:messages`, `:help :messages`).
//!
//! Every message shown on the command line is recorded once, at the point it
//! is set, in a bounded log that `:messages` shows and `:messages clear`
//! empties. Questions waiting for an answer (confirm prompts) are shown
//! without being recorded, as in Vim.

use std::borrow::Cow;
use std::collections::VecDeque;

use ruvi_core::message_pager::{MessageSeverity, StatusMessage, format_status_message};

use crate::ModalEngine;

/// Most messages `:messages` keeps; the oldest is dropped first (Neovim's default).
pub const MESSAGE_HISTORY_LEN: usize = 500;

/// The message currently on the command line plus the log of shown messages.
#[derive(Debug, Default)]
pub(crate) struct MessageLine {
    current: Option<StatusMessage>,
    history: VecDeque<StatusMessage>,
    /// Messages recorded since the one on the line could last be replaced.
    unseen: usize,
    /// Whether the user has had no chance yet to read the message on the line,
    /// so a lower-severity one must not replace it.
    held: bool,
}

impl MessageLine {
    /// Shows an informational `message` and records it in the history.
    pub(crate) fn show(&mut self, message: String) {
        self.show_with_severity(message, MessageSeverity::Info);
    }

    /// Shows a warning `message` and records it in the history.
    pub(crate) fn show_warn(&mut self, message: String) {
        self.show_with_severity(message, MessageSeverity::Warn);
    }

    /// Shows an error `message` and records it in the history.
    pub(crate) fn show_error(&mut self, message: String) {
        self.show_with_severity(message, MessageSeverity::Error);
    }

    /// Shows `message` with `severity` and records it in the history.
    ///
    /// While the message on the command line is held (no input arrived since it
    /// appeared), a lower-severity burst update is still recorded in
    /// `:messages` and increments the unseen count, while the higher-severity
    /// message remains visible.
    pub(crate) fn show_with_severity(&mut self, message: String, severity: MessageSeverity) {
        if message.is_empty() {
            self.held = false;
            self.current = Some(StatusMessage::new(message, severity));
            return;
        }
        let entry = StatusMessage::new(message, severity);
        if self.history.len() == MESSAGE_HISTORY_LEN {
            self.history.pop_front();
        }
        self.history.push_back(entry.clone());
        let held = std::mem::replace(&mut self.held, true);
        self.unseen = if held {
            self.unseen.saturating_add(1)
        } else {
            1
        };
        let lower = self
            .current
            .as_ref()
            .is_some_and(|existing| entry.severity < existing.severity);
        if !(held && lower) {
            self.current = Some(entry);
        }
    }

    /// Shows a question waiting for an answer, without recording it.
    pub(crate) fn prompt(&mut self, question: String) {
        self.held = false;
        self.current = Some(StatusMessage::info(question));
    }

    /// Clears the command line and resets the unseen count; the history is kept.
    pub(crate) fn clear(&mut self) {
        self.current = None;
        self.unseen = 0;
        self.held = false;
    }

    /// Lets the next message replace the one on the line, whatever its severity.
    pub(crate) fn release(&mut self) {
        self.held = false;
    }

    /// Marks all recorded messages as seen (e.g. when opening `:messages`).
    pub(crate) fn mark_seen(&mut self) {
        self.unseen = 0;
        self.held = false;
    }

    pub(crate) fn current(&self) -> Option<&str> {
        self.current.as_ref().map(|entry| entry.text.as_str())
    }

    pub(crate) fn current_severity(&self) -> MessageSeverity {
        self.current
            .as_ref()
            .map_or(MessageSeverity::Info, |entry| entry.severity)
    }

    /// Number of additional unseen messages beyond the currently visible one.
    pub(crate) const fn unseen_more(&self) -> usize {
        self.unseen.saturating_sub(1)
    }

    /// Formatted command-line text including severity cue and unread badge.
    pub(crate) fn display_text(&self) -> Option<Cow<'_, str>> {
        let entry = self.current.as_ref()?;
        Some(format_status_message(
            &entry.text,
            entry.severity,
            self.unseen_more(),
        ))
    }

    pub(crate) fn history(&self) -> impl ExactSizeIterator<Item = &str> {
        self.history.iter().map(|entry| entry.text.as_str())
    }

    pub(crate) fn history_entries(&self) -> impl ExactSizeIterator<Item = &StatusMessage> {
        self.history.iter()
    }

    pub(crate) fn clear_history(&mut self) {
        self.history.clear();
        self.unseen = 0;
    }
}

impl ModalEngine {
    /// Returns the current status or error message text, if any.
    #[must_use]
    pub fn status_message(&self) -> Option<&str> {
        self.status_message.current()
    }

    /// Returns the severity of the current status message (defaults to `Info`).
    #[must_use]
    pub fn status_message_severity(&self) -> MessageSeverity {
        self.status_message.current_severity()
    }

    /// Returns how many additional unseen messages are hidden behind the
    /// currently visible status message.
    #[must_use]
    pub const fn unseen_more_count(&self) -> usize {
        self.status_message.unseen_more()
    }

    /// Returns the command-line display text (with severity cue and unread
    /// badge) for layout, paging, and rendering.
    #[must_use]
    pub fn status_message_display(&self) -> Option<Cow<'_, str>> {
        self.status_message.display_text()
    }

    /// Shows `Some(message)` at `Info` severity and records it in `:messages`,
    /// or clears the command line on `None` (the history is kept).
    pub fn set_status_message(&mut self, msg: Option<String>) {
        match msg {
            Some(message) => self.status_message.show(message),
            None => self.status_message.clear(),
        }
    }

    /// Shows `message` with an explicit `severity` and records it in `:messages`.
    pub fn push_status_message(&mut self, message: String, severity: MessageSeverity) {
        self.status_message.show_with_severity(message, severity);
    }

    /// Call when input arrives: the user has had a chance to read the message
    /// on the command line, so a later one of any severity replaces it.
    pub fn release_message_hold(&mut self) {
        self.status_message.release();
    }

    /// Marks all pending unseen messages as seen (called when opening `:messages`).
    pub fn mark_messages_seen(&mut self) {
        self.status_message.mark_seen();
    }

    /// Returns the shown message texts, oldest first, newest last (`:messages`).
    pub fn message_history(&self) -> impl ExactSizeIterator<Item = &str> {
        self.status_message.history()
    }

    /// Returns the shown typed message entries, oldest first, newest last (`:messages`).
    pub fn message_history_entries(&self) -> impl ExactSizeIterator<Item = &StatusMessage> {
        self.status_message.history_entries()
    }

    /// Empties the message history (`:messages clear`).
    pub fn clear_message_history(&mut self) {
        self.status_message.clear_history();
    }

    /// Shows `message` at `Info` severity and records it in the history.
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
    use ruvi_core::message_pager::{MessageSeverity, StatusMessage};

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
        assert_eq!(line.unseen_more(), 0);
        assert_eq!(line.history().collect::<Vec<_>>(), ["kept"]);
        line.clear_history();
        assert_eq!(line.history().len(), 0);
    }

    /// Higher-severity unseen messages are preserved over lower-severity burst
    /// updates while every message enters `:messages` and bumps the unread badge.
    #[test]
    fn higher_severity_unseen_message_survives_lower_severity_burst() {
        let mut line = MessageLine::default();
        line.show_with_severity("startup failed".to_owned(), MessageSeverity::Error);
        line.show_with_severity("keymap warning".to_owned(), MessageSeverity::Warn);
        line.show_with_severity("ready".to_owned(), MessageSeverity::Info);

        assert_eq!(line.current(), Some("startup failed"));
        assert_eq!(line.current_severity(), MessageSeverity::Error);
        assert_eq!(line.unseen_more(), 2);
        assert_eq!(
            line.display_text().as_deref(),
            Some("[ERROR] startup failed (+2 more, :messages)")
        );
        assert_eq!(
            line.history_entries().cloned().collect::<Vec<_>>(),
            vec![
                StatusMessage::error("startup failed".to_owned()),
                StatusMessage::warn("keymap warning".to_owned()),
                StatusMessage::info("ready".to_owned()),
            ]
        );
    }

    /// Once input has arrived after an error, a later info message replaces
    /// it instead of staying hidden behind it until `:messages` is opened.
    #[test]
    fn input_after_an_error_lets_later_info_replace_it() {
        let mut line = MessageLine::default();
        line.show_error("not an editor command".to_owned());
        line.release();
        assert_eq!(line.current(), Some("not an editor command"));

        line.show("written".to_owned());
        assert_eq!(line.current(), Some("written"));
        assert_eq!(line.display_text().as_deref(), Some("written"));
        assert_eq!(line.history().len(), 2);
    }

    /// A higher-severity message replaces a lower-severity unseen message and
    /// retains the unread count of earlier unseen notices.
    #[test]
    fn higher_severity_replaces_lower_severity_and_tracks_unread() {
        let mut line = MessageLine::default();
        line.show_with_severity("first warn".to_owned(), MessageSeverity::Warn);
        line.show_with_severity("fatal error".to_owned(), MessageSeverity::Error);

        assert_eq!(line.current(), Some("fatal error"));
        assert_eq!(line.current_severity(), MessageSeverity::Error);
        assert_eq!(line.unseen_more(), 1);
    }

    /// Opening `:messages` (`mark_seen`) resets the unread count and allows
    /// subsequent lower-severity messages to replace the previously seen error.
    #[test]
    fn mark_seen_resets_unread_and_releases_priority_hold() {
        let mut line = MessageLine::default();
        line.show_with_severity("error".to_owned(), MessageSeverity::Error);
        line.show_with_severity("warn".to_owned(), MessageSeverity::Warn);
        assert_eq!(line.unseen_more(), 1);

        line.mark_seen();
        assert_eq!(line.unseen_more(), 0);
        assert_eq!(line.display_text().as_deref(), Some("[ERROR] error"));

        line.show_with_severity("written".to_owned(), MessageSeverity::Info);
        assert_eq!(line.current(), Some("written"));
        assert_eq!(line.current_severity(), MessageSeverity::Info);
        assert_eq!(line.unseen_more(), 0);
    }
}
