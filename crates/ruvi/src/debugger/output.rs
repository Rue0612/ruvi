//! What the program, Cargo and the debugger print.

use std::collections::VecDeque;

use ruvi_core::debug_view::{OutputKind, OutputLine};
use ruvi_tui::ui::output_line_width;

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
}

/// A visible slice of buffered output together with scroll counts.
pub(super) struct ShownOutput {
    pub(super) lines: Vec<OutputLine>,
    pub(super) total_lines: usize,
    pub(super) hidden_above: usize,
    pub(super) hidden_below: usize,
}
/// What a panic prints between its thread and its place.
const PANICKED: &str = " panicked at ";
/// What follows the message of a panic.
const AFTER_PANIC: [&str; 2] = ["note: ", "stack backtrace:"];

impl Output {
    pub(super) fn clear(&mut self) {
        *self = Self::default();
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
    }

    /// The program goes on.
    pub(super) const fn go_on(&mut self) {
        self.new = 0;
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
        self.up = self.up.saturating_add_signed(lines).min(most);
    }

    /// Scrolls the view within a pane of `rows` text lines, up when `lines` is positive.
    pub(super) fn scroll_by(&mut self, lines: isize, rows: usize) {
        let most = self.lines.len().saturating_sub(rows.max(1));
        self.up = self.up.min(most).saturating_add_signed(lines).min(most);
    }

    /// Scrolls to the earliest buffered lines for a pane of `rows` text lines.
    pub(super) fn scroll_to_top(&mut self, rows: usize) {
        self.up = self.lines.len().saturating_sub(rows.max(1));
    }

    /// Scrolls to the latest buffered lines.
    pub(super) const fn scroll_to_bottom(&mut self) {
        self.up = 0;
    }

    /// The lines to show in a pane of `rows` text lines, plus scroll counts.
    pub(super) fn shown(&self, rows: usize) -> ShownOutput {
        let total_lines = self.lines.len();
        let rows = rows.max(1);
        let max_up = total_lines.saturating_sub(rows);
        let hidden_below = self.up.min(max_up);
        let end = total_lines - hidden_below;
        let start = end.saturating_sub(rows);
        let lines = self.lines.range(start..end).cloned().collect();
        ShownOutput {
            lines,
            total_lines,
            hidden_above: start,
            hidden_below,
        }
    }

    /// Display width of the widest line in the active slice.
    pub(super) fn max_shown_width(&self, rows: usize) -> usize {
        self.shown(rows)
            .lines
            .iter()
            .map(|line| output_line_width(&line.text))
            .max()
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use ruvi_core::debug_view::OUTPUT_MAX_ROWS;

    use super::*;

    fn texts(output: &Output) -> Vec<String> {
        texts_in(output, usize::from(OUTPUT_MAX_ROWS))
    }

    fn texts_in(output: &Output, rows: usize) -> Vec<String> {
        output
            .shown(rows)
            .lines
            .into_iter()
            .map(|line| line.text)
            .collect()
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

    #[test]
    fn shown_uses_active_pane_height_and_reports_hidden_counts() {
        let mut output = Output::default();
        for line in 0..20 {
            output.line(OutputKind::Program, &format!("line {line}"));
        }
        let bottom = output.shown(5);
        assert_eq!(bottom.lines.len(), 5);
        assert_eq!(bottom.lines[0].text, "line 15");
        assert_eq!(bottom.lines[4].text, "line 19");
        assert_eq!(
            (bottom.total_lines, bottom.hidden_above, bottom.hidden_below),
            (20, 15, 0)
        );

        output.scroll_by(4, 5);
        let mid = output.shown(5);
        assert_eq!(mid.lines[0].text, "line 11");
        assert_eq!(mid.lines[4].text, "line 15");
        assert_eq!(
            (mid.total_lines, mid.hidden_above, mid.hidden_below),
            (20, 11, 4)
        );

        output.scroll_to_top(5);
        let top = output.shown(5);
        assert_eq!(top.lines[0].text, "line 0");
        assert_eq!(top.lines[4].text, "line 4");
        assert_eq!(
            (top.total_lines, top.hidden_above, top.hidden_below),
            (20, 0, 15)
        );

        // New lines preserve the scrolled view.
        output.line(OutputKind::Program, "line 20");
        let after = output.shown(5);
        assert_eq!(
            texts_in(&output, 5),
            ["line 0", "line 1", "line 2", "line 3", "line 4"]
        );
        assert_eq!(
            (after.total_lines, after.hidden_above, after.hidden_below),
            (21, 0, 16)
        );

        output.scroll_to_bottom();
        let end = output.shown(5);
        assert_eq!(end.lines[4].text, "line 20");
        assert_eq!(
            (end.total_lines, end.hidden_above, end.hidden_below),
            (21, 16, 0)
        );
    }
}
