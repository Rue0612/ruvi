//! The line of text an action of a step card asks for.

use super::session::FlowSession;
use super::types::{FlowActionEvent, MAX_INPUT_CHARS};

impl FlowSession {
    /// Inserts a printable character at the inline input cursor.
    pub fn input_insert_char(&mut self, ch: char) -> bool {
        let Some(input) = self.input.as_mut() else {
            return false;
        };
        if ch.is_control() || input.buffer.chars().count() >= MAX_INPUT_CHARS {
            return false;
        }
        let byte_idx = char_to_byte_idx(&input.buffer, input.cursor);
        input.buffer.insert(byte_idx, ch);
        input.cursor += 1;
        self.bump_revision();
        true
    }

    /// Deletes the character before the inline input cursor.
    pub fn input_backspace(&mut self) -> bool {
        let Some(input) = self.input.as_mut() else {
            return false;
        };
        if input.cursor == 0 {
            return false;
        }
        let end = char_to_byte_idx(&input.buffer, input.cursor);
        let start = char_to_byte_idx(&input.buffer, input.cursor - 1);
        input.buffer.replace_range(start..end, "");
        input.cursor -= 1;
        self.bump_revision();
        true
    }

    /// Moves the inline input cursor one character left.
    pub fn input_move_left(&mut self) -> bool {
        let Some(input) = self.input.as_mut() else {
            return false;
        };
        if input.cursor == 0 {
            return false;
        }
        input.cursor -= 1;
        self.bump_revision();
        true
    }

    /// Moves the inline input cursor one character right.
    pub fn input_move_right(&mut self) -> bool {
        let Some(input) = self.input.as_mut() else {
            return false;
        };
        if input.cursor >= input.buffer.chars().count() {
            return false;
        }
        input.cursor += 1;
        self.bump_revision();
        true
    }

    /// Submits the inline reply, closing only the input box while keeping the flow open.
    pub fn input_submit(&mut self) -> Option<FlowActionEvent> {
        let input = self.input.take()?;
        self.bump_revision();
        Some(FlowActionEvent {
            flow: self.id,
            plugin: self.plugin.clone(),
            node: self.active_node.clone(),
            action: input.action_id,
            text: Some(input.buffer),
        })
    }

    /// Cancels the inline reply prompt without closing the flow.
    pub fn input_cancel(&mut self) -> bool {
        let cancelled = self.input.take().is_some();
        if cancelled {
            self.bump_revision();
        }
        cancelled
    }
}

fn char_to_byte_idx(text: &str, char_idx: usize) -> usize {
    text.char_indices()
        .nth(char_idx)
        .map_or(text.len(), |(idx, _)| idx)
}
