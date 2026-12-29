//! Cursor lookup, float formatting, and jump helpers for [`Diagnostic`]s.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use crate::buffer::Buffer;
use crate::editor::FloatInk;

use super::Diagnostic;

/// The diagnostics a float shows: those that cover byte `cursor`
/// (`line == false`, the float after `]d`) or touch the line of `cursor`
/// (`line == true`, `<C-w>d`).
#[must_use]
pub fn at_cursor(
    diagnostics: &[Diagnostic],
    buf: &Buffer,
    cursor: usize,
    line: bool,
) -> Vec<Diagnostic> {
    let rope = buf.rope();
    let cursor = cursor.min(rope.len_bytes());
    let row = rope.byte_to_line(cursor);
    diagnostics
        .iter()
        .filter(|d| {
            if line {
                let start = rope.byte_to_line(d.range.start.min(rope.len_bytes()));
                let end = rope.byte_to_line(d.range.end.min(rope.len_bytes()));
                (start..=end).contains(&row)
            } else {
                d.range.start == cursor || (d.range.start <= cursor && cursor < d.range.end)
            }
        })
        .cloned()
        .collect()
}

/// The lines of a diagnostics float: each message and nothing else, one
/// under the other with an empty row between them.
#[must_use]
pub fn float_lines(diagnostics: &[Diagnostic]) -> Vec<(FloatInk, String)> {
    let mut out = Vec::new();
    for d in diagnostics {
        if !out.is_empty() {
            out.push((FloatInk::Gap, String::new()));
        }
        for (n, text) in d.message.trim_end().lines().enumerate() {
            let ink = FloatInk::Diagnostic {
                severity: d.severity,
                head: n == 0,
            };
            out.push((ink, text.to_owned()));
        }
    }
    out
}

/// Message for the command line after a jump to `d`.
#[must_use]
pub fn jump_message(diagnostics: &[Diagnostic], target: &Diagnostic) -> String {
    let sources: BTreeSet<&str> = diagnostics
        .iter()
        .filter(|d| d.range.start == target.range.start)
        .filter_map(|d| d.source.as_deref())
        .collect();
    let mut text = target
        .message
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_owned();
    if let Some(code) = &target.code {
        let _ = write!(text, " [{code}]");
    }
    match (&target.source, sources.len() > 1) {
        (Some(source), true) => format!("{}: {source}: {text}", target.severity.name()),
        _ => format!("{}: {text}", target.severity.name()),
    }
}

/// The diagnostic `]d` (`forward`) or `[d` goes to from byte `cursor`,
/// `count` times, wrapping around the file like Neovim.
#[must_use]
pub fn jump_target(
    diagnostics: &[Diagnostic],
    cursor: usize,
    forward: bool,
    count: usize,
) -> Option<&Diagnostic> {
    if diagnostics.is_empty() {
        return None;
    }
    let mut by_pos: Vec<&Diagnostic> = diagnostics.iter().collect();
    by_pos.sort_by_key(|d| d.range.start);
    let mut pos = cursor;
    let mut found = None;
    for _ in 0..count.max(1) {
        let next = if forward {
            by_pos.iter().find(|d| d.range.start > pos)
        } else {
            by_pos.iter().rev().find(|d| d.range.start < pos)
        }
        .or_else(|| {
            if forward {
                by_pos.first()
            } else {
                by_pos.last()
            }
        })
        .copied()?;
        pos = next.range.start;
        found = Some(next);
    }
    found
}
