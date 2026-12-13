//! Diagnostics shown in the editor (signs, underlines, virtual text, `]d` / `[d`).
//!
//! The language server layer converts what a server published into
//! [`Diagnostic`]s with byte ranges and hands them to
//! [`DiagnosticStore::publish`]. The store keeps them anchored while the text
//! changes: every set remembers the buffer version its ranges are valid for,
//! and [`Buffer::changes_since`] plus [`crate::tx::ChangeSet::map_offset`] carry them
//! forward to the current version. A set whose history is gone (a reload from
//! disk, or more than the change history holds) is dropped; the server
//! publishes again after the next change.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::ops::Range;

use crate::buffer::Buffer;
use crate::editor::BufferId;
use crate::tx::{BufferVersion, Gravity};

/// Severity, ordered from worst (`Error`) to mildest (`Hint`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DiagnosticSeverity {
    /// Error.
    Error,
    /// Warning.
    Warn,
    /// Information.
    Info,
    /// Hint.
    Hint,
}

impl DiagnosticSeverity {
    /// Whether the range gets an undercurl: WARN and ERROR only, like
    /// Rue's `vim.diagnostic.config`.
    #[must_use]
    pub const fn underlined(self) -> bool {
        matches!(self, Self::Error | Self::Warn)
    }

    /// The sign-column letter (Neovim's defaults: `E`, `W`, `I`, `H`).
    #[must_use]
    pub const fn sign(self) -> char {
        match self {
            Self::Error => 'E',
            Self::Warn => 'W',
            Self::Info => 'I',
            Self::Hint => 'H',
        }
    }

    /// The name used in messages (`error`, `warning`, ...).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warn => "warning",
            Self::Info => "info",
            Self::Hint => "hint",
        }
    }
}

/// One diagnostic with byte offsets into its buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    /// Byte range (may be empty).
    pub range: Range<usize>,
    /// Severity.
    pub severity: DiagnosticSeverity,
    /// Message (may span lines).
    pub message: String,
    /// Reporting tool (`rustc`, `clippy`), if given.
    pub source: Option<String>,
    /// Diagnostic code (`E0308`), if given.
    pub code: Option<String>,
    /// Name of the server that published it.
    pub server: String,
}

/// What the renderer needs to draw one buffer row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiagnosticRow {
    /// Worst severity of a diagnostic that starts on this row (the sign).
    pub sign: Option<DiagnosticSeverity>,
    /// Byte ranges within the row to underline, worst severity last so it
    /// wins where ranges overlap (WARN and ERROR only).
    pub underlines: Vec<(usize, usize, DiagnosticSeverity)>,
    /// End-of-line texts, worst first: first line of each message.
    pub virtual_text: Vec<(DiagnosticSeverity, String)>,
}

#[derive(Clone, Debug)]
struct Entry {
    /// Buffer version the ranges are valid for.
    version: BufferVersion,
    items: Vec<Diagnostic>,
}

/// Diagnostics per buffer and server.
#[derive(Clone, Debug, Default)]
pub struct DiagnosticStore {
    sets: BTreeMap<(BufferId, String), Entry>,
}

impl DiagnosticStore {
    /// Replaces what `server` said about `buffer`. The ranges of `items` are
    /// valid for `base` (the version the server looked at); they are carried
    /// to the buffer's current version. Returns `false` when that is not
    /// possible (the history no longer reaches back to `base`): the set is
    /// then dropped.
    pub fn publish(
        &mut self,
        id: BufferId,
        server: &str,
        base: BufferVersion,
        mut items: Vec<Diagnostic>,
        buf: &Buffer,
    ) -> bool {
        let key = (id, server.to_owned());
        if items.is_empty() {
            self.sets.remove(&key);
            return true;
        }
        if !rebase(&mut items, base, buf) {
            self.sets.remove(&key);
            return false;
        }
        self.sets.insert(
            key,
            Entry {
                version: buf.version(),
                items,
            },
        );
        true
    }

    /// Carries every set of `id` to the buffer's current version.
    pub fn rebase_buffer(&mut self, id: BufferId, buf: &Buffer) {
        let keys: Vec<_> = self
            .sets
            .range((id, String::new())..)
            .take_while(|((b, _), _)| *b == id)
            .map(|(k, _)| k.clone())
            .collect();
        for key in keys {
            let Some(entry) = self.sets.get_mut(&key) else {
                continue;
            };
            if entry.version == buf.version() {
                continue;
            }
            if rebase(&mut entry.items, entry.version, buf) {
                entry.version = buf.version();
            } else {
                self.sets.remove(&key);
            }
        }
    }

    /// Forgets every set of buffers that are not in `alive`.
    pub fn retain_buffers(&mut self, alive: &BTreeSet<BufferId>) {
        self.sets.retain(|(id, _), _| alive.contains(id));
    }

    /// Forgets everything `server` reported (it stopped).
    pub fn clear_server(&mut self, server: &str) {
        self.sets.retain(|(_, name), _| name != server);
    }

    /// Whether anything is stored.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.sets.is_empty()
    }

    /// The diagnostics of `id` at the buffer's current text, worst severity
    /// first within a position (`severity_sort`), ordered by start byte.
    #[must_use]
    pub fn for_buffer(&self, id: BufferId, buf: &Buffer) -> Vec<Diagnostic> {
        let mut out = Vec::new();
        for ((b, _), entry) in self.sets.range((id, String::new())..) {
            if *b != id {
                break;
            }
            let mut items = entry.items.clone();
            if entry.version != buf.version() && !rebase(&mut items, entry.version, buf) {
                continue;
            }
            out.extend(items);
        }
        out.sort_by(|a, b| {
            (a.range.start, a.severity, a.range.end).cmp(&(b.range.start, b.severity, b.range.end))
        });
        out
    }
}

/// Carries `items` from `from` to the buffer's current version.
fn rebase(items: &mut Vec<Diagnostic>, from: BufferVersion, buf: &Buffer) -> bool {
    let Some(changes) = buf.changes_since(from) else {
        return false;
    };
    let changes: Vec<_> = changes.collect();
    let len = buf.len_bytes();
    items.retain_mut(|d| {
        let was_empty = d.range.is_empty();
        let (mut start, mut end) = (
            crate::coords::ByteIdx(d.range.start),
            crate::coords::ByteIdx(d.range.end),
        );
        for change in &changes {
            // Text typed at the start pushes the diagnostic right; text typed
            // at its end stays outside it.
            start = change.changes.map_offset(start, Gravity::Right);
            end = change.changes.map_offset(end, Gravity::Left);
        }
        let end = end.0.min(len);
        let start = start.0.min(end);
        d.range = start..end;
        // An edit that removed the whole range removes the diagnostic.
        was_empty || !d.range.is_empty()
    });
    true
}

/// The rows of `rows` that diagnostics touch, for drawing.
#[must_use]
pub fn rows(
    diagnostics: &[Diagnostic],
    buf: &Buffer,
    rows: Range<usize>,
) -> BTreeMap<usize, DiagnosticRow> {
    let rope = buf.rope();
    let line_count = rope.len_lines();
    let mut out: BTreeMap<usize, DiagnosticRow> = BTreeMap::new();
    for d in diagnostics {
        let start_row = rope.byte_to_line(d.range.start.min(rope.len_bytes()));
        let end_row = rope.byte_to_line(d.range.end.min(rope.len_bytes()));
        if start_row < line_count && rows.contains(&start_row) {
            let row = out.entry(start_row).or_default();
            row.sign = Some(row.sign.map_or(d.severity, |s| s.min(d.severity)));
            let first = d.message.lines().next().unwrap_or("").trim();
            row.virtual_text.push((d.severity, first.to_owned()));
        }
        if !d.severity.underlined() {
            continue;
        }
        for r in start_row.max(rows.start)..=end_row.min(rows.end.saturating_sub(1)) {
            if r >= line_count {
                break;
            }
            let line_start = rope.line_to_byte(r);
            let line_end = if r + 1 < line_count {
                rope.line_to_byte(r + 1)
            } else {
                rope.len_bytes()
            };
            let from = d.range.start.max(line_start) - line_start;
            let to = d.range.end.min(line_end).saturating_sub(line_start);
            // An empty range still marks the character it sits on.
            let to = if to <= from { from + 1 } else { to };
            out.entry(r)
                .or_default()
                .underlines
                .push((from, to, d.severity));
        }
    }
    for row in out.values_mut() {
        row.virtual_text.sort_by_key(|(severity, _)| *severity);
        // Worst last, so it is drawn on top of milder ones.
        row.underlines
            .sort_by_key(|&(_, _, s)| std::cmp::Reverse(s));
    }
    out
}

/// How many diagnostics there are of each severity, indexed like
/// [`DiagnosticSeverity`] (`Error`, `Warn`, `Info`, `Hint`).
#[must_use]
pub fn counts(diagnostics: &[Diagnostic]) -> [usize; 4] {
    let mut out = [0; 4];
    for d in diagnostics {
        out[d.severity as usize] += 1;
    }
    out
}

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
/// Several diagnostics are numbered (`1. message`) and the source is shown
/// only when more than one tool reported (`source = "if_many"`). Messages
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
        let prefix = if many {
            format!("{}. ", i + 1)
        } else {
            String::new()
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

#[cfg(test)]
mod tests {
    use crate::coords::ByteIdx;
    use crate::tx::{ChangeSet, Edit, Transaction, TxOrigin};

    use super::*;

    fn diag(range: Range<usize>, severity: DiagnosticSeverity, msg: &str) -> Diagnostic {
        Diagnostic {
            range,
            severity,
            message: msg.to_owned(),
            source: None,
            code: None,
            server: "ls".to_owned(),
        }
    }

    fn edit(buf: &mut Buffer, start: usize, end: usize, text: &str) {
        let changes =
            ChangeSet::single(Edit::new(ByteIdx(start), ByteIdx(end), text), buf.rope()).unwrap();
        buf.commit(Transaction::new(changes, None, None, None, TxOrigin::User))
            .unwrap();
    }

    const ID: BufferId = BufferId(1);

    #[test]
    fn diagnostics_follow_the_text_they_were_published_for() {
        let mut buf = Buffer::from_text("let x = 1;\nlet y = 2;\n");
        let v0 = buf.version();
        let mut store = DiagnosticStore::default();
        // The server looked at v0 and flagged `y` (byte 15).
        edit(&mut buf, 0, 0, "// head\n");
        assert!(store.publish(
            ID,
            "ls",
            v0,
            vec![diag(15..16, DiagnosticSeverity::Error, "bad y")],
            &buf
        ));
        let at = |buf: &Buffer, store: &DiagnosticStore| {
            let d = store.for_buffer(ID, buf);
            buf.rope().byte_slice(d[0].range.clone()).to_string()
        };
        assert_eq!(at(&buf, &store), "y");
        // More edits: typing before, undo, redo.
        edit(&mut buf, 0, 0, "// more\n");
        edit(&mut buf, 25, 26, "");
        assert_eq!(at(&buf, &store), "y");
        buf.undo().unwrap();
        buf.undo().unwrap();
        assert_eq!(at(&buf, &store), "y");
        store.rebase_buffer(ID, &buf);
        buf.redo().unwrap();
        assert_eq!(at(&buf, &store), "y");
    }

    #[test]
    fn deleting_the_range_removes_the_diagnostic_and_typing_at_its_end_stays_out() {
        let mut buf = Buffer::from_text("foo bar");
        let mut store = DiagnosticStore::default();
        let v = buf.version();
        store.publish(
            ID,
            "ls",
            v,
            vec![diag(0..3, DiagnosticSeverity::Warn, "w")],
            &buf,
        );
        edit(&mut buf, 3, 3, "!");
        assert_eq!(store.for_buffer(ID, &buf)[0].range, 0..3);
        edit(&mut buf, 0, 0, ">");
        assert_eq!(store.for_buffer(ID, &buf)[0].range, 1..4);
        edit(&mut buf, 0, 5, "");
        assert_eq!(store.for_buffer(ID, &buf), [] as [_; 0]);
    }

    #[test]
    fn a_publish_for_an_unreachable_version_is_dropped() {
        let mut buf = Buffer::from_text("a");
        let mut store = DiagnosticStore::default();
        let old = buf.version();
        for _ in 0..200 {
            let end = buf.len_bytes();
            edit(&mut buf, end, end, "a");
        }
        assert!(!store.publish(
            ID,
            "ls",
            old,
            vec![diag(0..1, DiagnosticSeverity::Error, "e")],
            &buf
        ));
        assert!(store.is_empty());
    }

    #[test]
    fn an_empty_publish_clears_only_that_server() {
        let buf = Buffer::from_text("abc");
        let mut store = DiagnosticStore::default();
        let v = buf.version();
        store.publish(
            ID,
            "a",
            v,
            vec![diag(0..1, DiagnosticSeverity::Hint, "x")],
            &buf,
        );
        store.publish(
            ID,
            "b",
            v,
            vec![diag(1..2, DiagnosticSeverity::Hint, "y")],
            &buf,
        );
        store.publish(ID, "a", v, vec![], &buf);
        let left = store.for_buffer(ID, &buf);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].message, "y");
    }

    #[test]
    fn rows_give_signs_underlines_and_virtual_text() {
        let buf = Buffer::from_text("one\ntwo three\nfour\n");
        let d = vec![
            diag(4..7, DiagnosticSeverity::Warn, "careful\nmore"),
            diag(4..7, DiagnosticSeverity::Error, "broken"),
            diag(8..13, DiagnosticSeverity::Hint, "hint"),
            diag(1..6, DiagnosticSeverity::Error, "spans"),
        ];
        let rows = rows(&d, &buf, 0..4);
        let r1 = &rows[&1];
        assert_eq!(r1.sign, Some(DiagnosticSeverity::Error));
        assert_eq!(
            r1.virtual_text,
            vec![
                (DiagnosticSeverity::Error, "broken".to_owned()),
                (DiagnosticSeverity::Warn, "careful".to_owned()),
                (DiagnosticSeverity::Hint, "hint".to_owned()),
            ]
        );
        assert!(r1.underlines.contains(&(0, 3, DiagnosticSeverity::Warn)));
        assert_eq!(r1.underlines.last().unwrap().2, DiagnosticSeverity::Error);
        // The hint is not underlined; the multi-line error covers rows 0-1.
        assert!(rows[&0].underlines.iter().any(|&(f, _, _)| f == 1));
        assert!(
            rows[&1]
                .underlines
                .iter()
                .any(|&(f, t, s)| f == 0 && t == 2 && s == DiagnosticSeverity::Error)
        );
        // Only visible rows.
        assert!(!super::rows(&d, &buf, 2..3).contains_key(&1));
    }

    #[test]
    fn jumps_wrap_and_repeat() {
        let d = vec![
            diag(2..3, DiagnosticSeverity::Error, "a"),
            diag(10..11, DiagnosticSeverity::Warn, "b"),
        ];
        assert_eq!(jump_target(&d, 0, true, 1).unwrap().range.start, 2);
        assert_eq!(jump_target(&d, 2, true, 1).unwrap().range.start, 10);
        assert_eq!(
            jump_target(&d, 10, true, 1).unwrap().range.start,
            2,
            "wraps"
        );
        assert_eq!(
            jump_target(&d, 2, false, 1).unwrap().range.start,
            10,
            "wraps"
        );
        assert_eq!(jump_target(&d, 0, true, 2).unwrap().range.start, 10);
        assert!(jump_target(&[], 0, true, 1).is_none());
    }
}
