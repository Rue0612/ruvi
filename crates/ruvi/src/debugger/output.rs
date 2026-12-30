//! What the program, Cargo and the debugger print.

use std::collections::VecDeque;

use ruvi_core::debug_view::{OUTPUT_MAX_ROWS, OutputKind, OutputLine};

/// Most lines kept: a program can print for ever.
const MAX_LINES: usize = 10_000;
/// Most bytes of a line. What follows goes to the next one.
const MAX_LINE_BYTES: usize = 4096;

/// The last lines printed.
#[derive(Debug, Default)]
pub(super) struct Output {
    lines: VecDeque<OutputLine>,
    /// The last line has no line break yet.
    open: bool,
    /// How many lines the view is scrolled up from the end.
    up: usize,
    /// How many of the lines came since the program last went on.
    new: usize,
    revision: u64,
}

/// What a panic prints between its thread and its place.
const PANICKED: &str = " panicked at ";
/// What follows the message of a panic.
const AFTER_PANIC: [&str; 2] = ["note: ", "stack backtrace:"];

impl Output {
    pub(super) const fn revision(&self) -> u64 {
        self.revision
    }

    pub(super) fn clear(&mut self) {
        let revision = self.revision.wrapping_add(1);
        *self = Self {
            revision,
            ..Self::default()
        };
    }

    /// Adds `text`, which can end in the middle of a line.
    pub(super) fn print(&mut self, kind: OutputKind, text: &str) {
        for piece in text.split_inclusive('\n') {
            let ends = piece.ends_with('\n');
            let mut piece = piece.trim_end_matches(['\r', '\n']);
            while piece.len() > MAX_LINE_BYTES {
                let ends = |&at: &usize| piece.is_char_boundary(at);
                let end = (1..=MAX_LINE_BYTES).rev().find(ends);
                let (now, later) = piece.split_at(end.unwrap_or(piece.len()));
                self.add(kind, now, true);
                piece = later;
            }
            self.add(kind, piece, ends);
        }
    }

    /// Adds a whole line.
    pub(super) fn line(&mut self, kind: OutputKind, text: &str) {
        self.open = false;
        self.print(kind, text);
        self.open = false;
    }

    fn add(&mut self, kind: OutputKind, text: &str, ends: bool) {
        match self.lines.back_mut() {
            Some(last)
                if self.open
                    && last.kind == kind
                    && last.text.len() + text.len() <= MAX_LINE_BYTES =>
            {
                last.text.push_str(text);
            }
            _ => {
                let text = text.to_owned();
                self.lines.push_back(OutputLine { kind, text });
                if self.up > 0 {
                    // What the user reads stays in its place.
                    self.scroll(1);
                }
            }
        }
        self.open = !ends;
        self.new += 1;
        if self.lines.len() > MAX_LINES {
            self.lines.pop_front();
            self.scroll(0);
        }
        self.revision = self.revision.wrapping_add(1);
    }

    /// The program goes on.
    pub(super) const fn go_on(&mut self) {
        if self.new != 0 {
            self.new = 0;
            self.revision = self.revision.wrapping_add(1);
        }
    }

    /// The message of the panic the program printed since it last went on.
    pub(super) fn panic_message(&self) -> Option<String> {
        let first = self.lines.len().saturating_sub(self.new);
        let new = || self.lines.range(first..).map(|line| line.text.as_str());
        let at = new().rposition(|text| {
            text.starts_with("thread '") && text.contains(PANICKED) && text.ends_with(':')
        })?;
        let ends = |text: &&str| AFTER_PANIC.iter().any(|after| text.starts_with(after));
        let message: Vec<&str> = new().skip(at + 1).take_while(|text| !ends(text)).collect();
        let message = message.join("\n").trim_end().to_owned();
        (!message.is_empty()).then_some(message)
    }

    /// Scrolls the view, up when `lines` is positive.
    pub(super) fn scroll(&mut self, lines: isize) {
        let most = self.lines.len().saturating_sub(1);
        let next = self.up.saturating_add_signed(lines).min(most);
        if next != self.up {
            self.up = next;
            self.revision = self.revision.wrapping_add(1);
        }
    }

    /// The lines to show.
    pub(super) fn shown(&self) -> Vec<OutputLine> {
        let end = self.lines.len() - self.up;
        let start = end.saturating_sub(usize::from(OUTPUT_MAX_ROWS));
        self.lines.range(start..end).cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(output: &Output) -> Vec<String> {
        output.shown().into_iter().map(|line| line.text).collect()
    }

    #[test]
    fn pieces_of_a_line_come_together() {
        let mut output = Output::default();
        output.print(OutputKind::Program, "one\r\ntw");
        output.print(OutputKind::Program, "o\n");
        output.print(OutputKind::Program, "thr");
        output.print(OutputKind::Debugger, "log\n");
        output.line(OutputKind::Build, "whole");
        assert_eq!(texts(&output), ["one", "two", "thr", "log", "whole"]);
    }

    #[test]
    fn finds_the_message_of_the_last_panic() {
        let panic = "thread 'main' (7) panicked at src/main.rs:6:5:\r\n";
        let mut output = Output::default();
        output.print(OutputKind::Program, panic);
        output.print(OutputKind::Program, "old\r\n");
        output.go_on();
        output.print(OutputKind::Program, "thread 'main' panicked at last\r\n");
        assert_eq!(output.panic_message(), None);
        output.print(OutputKind::Program, panic);
        let assertion = "assertion `left == right` failed\r\n  left: 1\r\n right: 2\r\n";
        output.print(OutputKind::Program, assertion);
        output.print(OutputKind::Program, "note: run with `RUST_BACKTRACE=1`\r\n");
        let message = "assertion `left == right` failed\n  left: 1\n right: 2";
        assert_eq!(output.panic_message().as_deref(), Some(message));
    }

    #[test]
    fn a_program_that_never_stops_printing_fills_no_memory() {
        let mut output = Output::default();
        for line in 0..MAX_LINES + 5 {
            output.line(OutputKind::Program, &line.to_string());
        }
        assert_eq!(output.lines.len(), MAX_LINES);
        assert_eq!(output.lines[0].text, "5");
        output.print(OutputKind::Program, &"é".repeat(MAX_LINE_BYTES));
        assert!(output.lines.iter().all(|l| l.text.len() <= MAX_LINE_BYTES));
    }

    #[test]
    fn a_scrolled_view_stays_while_more_lines_come() {
        let mut output = Output::default();
        for line in 0..40 {
            output.line(OutputKind::Program, &line.to_string());
        }
        output.scroll(10);
        let before = texts(&output);
        assert_eq!(before.last().unwrap(), "29");
        output.line(OutputKind::Program, "new");
        assert_eq!(texts(&output), before);
        output.scroll(-100);
        assert_eq!(texts(&output).last().unwrap(), "new");
    }
}
