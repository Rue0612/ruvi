//! Breakpoints of a file: where the user asked the debugger to stop, and when
//! (`:help debug`).
//!
//! A condition and a message run as code inside the debugger (decision 0059),
//! so a [`Breakpoint`] is only ever made from what the user typed in Ruvi's
//! own form: never from a project's file, a plugin or an agent.

use std::collections::BTreeMap;

use ropey::Rope;

use crate::tx::{ChangeSet, Edit};

/// When a line stops the program. All fields `None`: every time.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Breakpoint {
    /// Stops only when this expression is true.
    pub condition: Option<String>,
    /// Stops only after this many hits (`5`, `>= 5`, `% 5`).
    pub hits: Option<String>,
    /// Prints this and goes on, instead of stopping. `{name}` prints a value.
    pub message: Option<String>,
    /// It came back from disk and runs code, so it is off until the user says
    /// yes to it.
    pub waiting: bool,
}

/// How a breakpoint is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BreakpointKind {
    /// Stops every time.
    Plain,
    /// Stops when a condition or a number of hits is met.
    Conditional,
    /// Prints a message and goes on.
    Log,
    /// A conditional one that is off.
    ConditionalOff,
    /// One with a message that is off.
    LogOff,
}

impl BreakpointKind {
    /// Its sign.
    #[must_use]
    pub const fn sign(self) -> char {
        match self {
            Self::Plain => '●',
            Self::Conditional | Self::ConditionalOff => '◆',
            Self::Log | Self::LogOff => '◇',
        }
    }
}

impl Breakpoint {
    /// How it is drawn.
    #[must_use]
    pub const fn kind(&self) -> BreakpointKind {
        let conditional = self.condition.is_some() || self.hits.is_some();
        match (self.message.is_some(), conditional, self.waiting) {
            (true, _, false) => BreakpointKind::Log,
            (true, _, true) => BreakpointKind::LogOff,
            (false, true, false) => BreakpointKind::Conditional,
            (false, true, true) => BreakpointKind::ConditionalOff,
            (false, false, _) => BreakpointKind::Plain,
        }
    }
}

/// Whether `text` is a number of hits: digits, after an operator or alone.
/// Unlike a condition, it can't run code.
#[must_use]
pub fn is_hit_count(text: &str) -> bool {
    const OPERATORS: [&str; 6] = [">=", "<=", "==", ">", "<", "%"];
    let text = text.trim();
    let digits = OPERATORS.iter().find_map(|op| text.strip_prefix(op));
    let digits = digits.unwrap_or(text).trim_start();
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

/// The breakpoints of one file, by 0-based row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Breakpoints(BTreeMap<usize, Breakpoint>);

impl Breakpoints {
    /// The breakpoint of `row`.
    #[must_use]
    pub fn get(&self, row: usize) -> Option<&Breakpoint> {
        self.0.get(&row)
    }

    /// Puts `breakpoint` on `row`, over the one there.
    pub fn set(&mut self, row: usize, breakpoint: Breakpoint) {
        self.0.insert(row, breakpoint);
    }

    /// Takes the breakpoint off `row`.
    pub fn remove(&mut self, row: usize) -> Option<Breakpoint> {
        self.0.remove(&row)
    }

    /// Whether there is none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Every row and its breakpoint, from the top.
    pub fn iter(&self) -> impl Iterator<Item = (usize, &Breakpoint)> {
        self.0.iter().map(|(&row, point)| (row, point))
    }

    /// Turns on those that wait for the user's yes, or takes them away.
    /// Returns whether any breakpoint changed.
    pub(crate) fn settle_waiting(&mut self, turn_on: bool) -> bool {
        let mut changed = false;
        if !turn_on {
            let before = self.0.len();
            self.0.retain(|_, point| !point.waiting);
            changed = self.0.len() != before;
        }
        for point in self.0.values_mut() {
            if point.waiting {
                point.waiting = false;
                changed = true;
            }
        }
        changed
    }

    /// Follows `changes` made to the text `before`. A breakpoint goes when
    /// its whole line is deleted. Two that end on one line leave the first.
    /// Returns whether any breakpoint moved or was removed.
    pub(crate) fn follow(&mut self, changes: &ChangeSet, before: &Rope) -> bool {
        self.move_rows(|row| row_after(row, changes.edits(), before))
    }

    /// Keeps every breakpoint inside a text of `lines` lines that replaced
    /// the old one whole. Returns whether any breakpoint moved.
    pub(crate) fn clamp(&mut self, lines: usize) -> bool {
        self.move_rows(|row| Some(row.min(lines.saturating_sub(1))))
    }

    fn move_rows(&mut self, to: impl Fn(usize) -> Option<usize>) -> bool {
        if self.0.is_empty() {
            return false;
        }
        let mut changed = false;
        for (row, point) in std::mem::take(&mut self.0) {
            if let Some(next) = to(row) {
                if next != row || self.0.contains_key(&next) {
                    changed = true;
                }
                self.0.entry(next).or_insert(point);
            } else {
                changed = true;
            }
        }
        changed
    }
}

/// Where `row` of `before` is after `edits`, `None` when it was deleted.
fn row_after(row: usize, edits: &[Edit], before: &Rope) -> Option<usize> {
    let start = before.line_to_byte(row.min(before.len_lines()));
    // Rows that edits above added and removed.
    let (mut added, mut removed) = (0, 0);
    for edit in edits {
        let (from, to) = (edit.start.0, edit.old_end.0);
        if from > start {
            break;
        }
        let (first, last) = (before.byte_to_line(from), before.byte_to_line(to));
        let new_rows = edit.replacement.matches('\n').count();
        if start < to {
            let gone = last > row || (from < start && to >= content_end(before, row));
            if edit.replacement.is_empty() && gone {
                return None;
            }
            return Some(first + added - removed + new_rows.min(row - first));
        }
        added += new_rows;
        removed += last - first;
    }
    Some(row + added - removed)
}

/// Byte where the text of `row` ends, before its line break.
fn content_end(text: &Rope, row: usize) -> usize {
    let line = text.line(row);
    let breaks = line.chars_at(line.len_chars()).reversed();
    let breaks = breaks.take_while(|c| matches!(c, '\n' | '\r')).count();
    text.line_to_byte(row) + line.len_bytes() - breaks
}

#[cfg(test)]
#[path = "breakpoints_tests.rs"]
mod tests;
