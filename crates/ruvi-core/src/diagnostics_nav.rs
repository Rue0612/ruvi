//! Cursor lookup, float formatting, and jump helpers for [`Diagnostic`]s.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use crate::buffer::Buffer;

use super::{Diagnostic, DiagnosticSeverity};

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

/// The lines of a diagnostics float, each with the severity that colors it.
/// Each entry starts with its severity prefix (`E: message`), or is numbered
/// when several diagnostics are shown (`1. E: message`), and the source is
/// shown only when more than one tool reported (`source = "if_many"`). Messages
/// that span lines continue indented.
#[must_use]
pub fn float_lines(diagnostics: &[Diagnostic]) -> Vec<(DiagnosticSeverity, String)> {
    let sources: BTreeSet<&str> = diagnostics
        .iter()
        .filter_map(|d| d.source.as_deref())
        .collect();
    let many = diagnostics.len() > 1;
    let mut out = Vec::new();
    for (i, d) in diagnostics.iter().enumerate() {
        let severity_prefix = d.severity.prefix();
        let prefix = if many {
            format!("{}. {severity_prefix} ", i + 1)
        } else {
            format!("{severity_prefix} ")
        };
        let indent = " ".repeat(prefix.chars().count());
        let mut message = d.message.trim_end().to_owned();
        if let Some(source) = d.source.as_deref().filter(|_| sources.len() > 1) {
            message = format!("{source}: {message}");
        }
        if let Some(code) = &d.code {
            let _ = write!(message, " [{code}]");
        }
        for (n, text) in message.lines().enumerate() {
            let lead = if n == 0 { &prefix } else { &indent };
            out.push((d.severity, format!("{lead}{text}")));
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
