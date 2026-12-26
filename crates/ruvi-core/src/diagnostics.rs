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

    /// Short non-color prefix for inline virtual text and floats
    /// (`E:`, `W:`, `I:`, `H:`).
    #[must_use]
    pub const fn prefix(self) -> &'static str {
        match self {
            Self::Error => "E:",
            Self::Warn => "W:",
            Self::Info => "I:",
            Self::Hint => "H:",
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
    /// Diagnostics sorted by `(range.start, severity, range.end)`.
    items: Vec<Diagnostic>,
    /// Prefix maximum of `range.end`: `prefix_max_end[i] = max_{j <= i} items[j].range.end`.
    prefix_max_end: Vec<usize>,
    /// Cached counts by severity (`Error`, `Warn`, `Info`, `Hint`).
    counts: [usize; 4],
}

impl Entry {
    fn new(version: BufferVersion, items: Vec<Diagnostic>) -> Self {
        let mut entry = Self {
            version,
            items,
            prefix_max_end: Vec::new(),
            counts: [0; 4],
        };
        entry.rebuild_index();
        entry
    }

    fn rebuild_index(&mut self) {
        sort_diagnostics(&mut self.items);
        self.prefix_max_end.clear();
        self.prefix_max_end.reserve(self.items.len());
        let mut max_end = 0;
        let mut sev_counts = [0; 4];
        for d in &self.items {
            max_end = max_end.max(d.range.end);
            self.prefix_max_end.push(max_end);
            sev_counts[d.severity as usize] += 1;
        }
        self.counts = sev_counts;
    }

    /// Returns the subslice of `items` that may overlap `[view_start_byte, next_line_byte)`.
    fn viewport_slice(
        &self,
        view_start_byte: usize,
        next_line_byte: Option<usize>,
    ) -> &[Diagnostic] {
        let hi = next_line_byte.map_or(self.items.len(), |end| {
            self.items.partition_point(|d| d.range.start < end)
        });
        let lo = self.prefix_max_end[..hi].partition_point(|&max_end| max_end < view_start_byte);
        &self.items[lo..hi]
    }
}

fn diag_sort_key(d: &Diagnostic) -> (usize, DiagnosticSeverity, usize) {
    (d.range.start, d.severity, d.range.end)
}

fn sort_diagnostics(items: &mut [Diagnostic]) {
    items.sort_by_key(diag_sort_key);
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
        self.sets.insert(key, Entry::new(buf.version(), items));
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
                entry.rebuild_index();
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
        let mut entry_count = 0usize;
        let mut any_rebased = false;
        for ((b, _), entry) in self.sets.range((id, String::new())..) {
            if *b != id {
                break;
            }
            let mut items = entry.items.clone();
            if entry.version != buf.version() {
                if !rebase(&mut items, entry.version, buf) {
                    continue;
                }
                any_rebased = true;
            }
            entry_count += 1;
            out.extend(items);
        }
        if entry_count > 1 || any_rebased {
            sort_diagnostics(&mut out);
        }
        out
    }

    /// Diagnostic counts of `id` by severity (`Error`, `Warn`, `Info`, `Hint`)
    /// without cloning or sorting when entries match `buf.version()`.
    #[must_use]
    pub fn counts_for_buffer(&self, id: BufferId, buf: &Buffer) -> [usize; 4] {
        let mut total = [0; 4];
        for ((b, _), entry) in self.sets.range((id, String::new())..) {
            if *b != id {
                break;
            }
            let add = if entry.version == buf.version() {
                entry.counts
            } else {
                let mut items = entry.items.clone();
                if !rebase(&mut items, entry.version, buf) {
                    continue;
                }
                counts(&items)
            };
            for (acc, n) in total.iter_mut().zip(add) {
                *acc += n;
            }
        }
        total
    }

    /// The rows of `rows` that diagnostics of `id` touch, using pre-sorted
    /// viewport slices without cloning off-screen diagnostics.
    #[must_use]
    pub fn rows_for_buffer(
        &self,
        id: BufferId,
        buf: &Buffer,
        rows: Range<usize>,
    ) -> BTreeMap<usize, DiagnosticRow> {
        let rope = buf.rope();
        let Some((vis_rows, view_start_byte, next_line_byte)) = viewport_byte_bounds(rope, rows)
        else {
            return BTreeMap::new();
        };

        let mut slices: Vec<EntrySlice<'_>> = Vec::new();
        for ((b, _), entry) in self.sets.range((id, String::new())..) {
            if *b != id {
                break;
            }
            if entry.version == buf.version() {
                let slice = entry.viewport_slice(view_start_byte, next_line_byte);
                if !slice.is_empty() {
                    slices.push(EntrySlice::Fresh(slice));
                }
            } else {
                let mut items = entry.items.clone();
                if rebase(&mut items, entry.version, buf) && !items.is_empty() {
                    let rebased = Entry::new(buf.version(), items);
                    if !rebased
                        .viewport_slice(view_start_byte, next_line_byte)
                        .is_empty()
                    {
                        slices.push(EntrySlice::Stale(rebased));
                    }
                }
            }
        }

        let mut out: BTreeMap<usize, DiagnosticRow> = BTreeMap::new();
        let line_count = rope.len_lines();
        match slices.as_slice() {
            [] => return out,
            [only] => {
                for d in only.as_slice(view_start_byte, next_line_byte) {
                    if d.range.end >= view_start_byte {
                        accumulate_diagnostic_row(d, rope, line_count, &vis_rows, &mut out);
                    }
                }
            }
            many => {
                let mut visible: Vec<&Diagnostic> = many
                    .iter()
                    .flat_map(|s| s.as_slice(view_start_byte, next_line_byte))
                    .filter(|d| d.range.end >= view_start_byte)
                    .collect();
                visible.sort_by_key(|d| diag_sort_key(d));
                for d in visible {
                    accumulate_diagnostic_row(d, rope, line_count, &vis_rows, &mut out);
                }
            }
        }
        finalize_rows(&mut out);
        out
    }
}

enum EntrySlice<'a> {
    Fresh(&'a [Diagnostic]),
    Stale(Entry),
}

impl<'a> EntrySlice<'a> {
    fn as_slice(
        &'a self,
        view_start_byte: usize,
        next_line_byte: Option<usize>,
    ) -> &'a [Diagnostic] {
        match self {
            Self::Fresh(slice) => slice,
            Self::Stale(entry) => entry.viewport_slice(view_start_byte, next_line_byte),
        }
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

/// Converts a visible row range into clamped `(vis_rows, view_start_byte, next_line_byte)`.
/// Returns `None` when no buffer line overlaps `rows`.
fn viewport_byte_bounds(
    rope: &ropey::Rope,
    rows: Range<usize>,
) -> Option<(Range<usize>, usize, Option<usize>)> {
    let line_count = rope.len_lines();
    let vis_start = rows.start;
    let vis_end = rows.end.min(line_count);
    if vis_start >= vis_end {
        return None;
    }
    let view_start_byte = rope.line_to_byte(vis_start);
    let next_line_byte = (vis_end < line_count).then(|| rope.line_to_byte(vis_end));
    Some((vis_start..vis_end, view_start_byte, next_line_byte))
}

fn accumulate_diagnostic_row(
    d: &Diagnostic,
    rope: &ropey::Rope,
    line_count: usize,
    rows: &Range<usize>,
    out: &mut BTreeMap<usize, DiagnosticRow>,
) {
    let len_bytes = rope.len_bytes();
    let start_row = rope.byte_to_line(d.range.start.min(len_bytes));
    let end_row = rope.byte_to_line(d.range.end.min(len_bytes));
    if start_row < line_count && rows.contains(&start_row) {
        let row = out.entry(start_row).or_default();
        row.sign = Some(row.sign.map_or(d.severity, |s| s.min(d.severity)));
        let first = d.message.lines().next().unwrap_or("").trim();
        row.virtual_text.push((d.severity, first.to_owned()));
    }
    if !d.severity.underlined() {
        return;
    }
    for r in start_row.max(rows.start)..=end_row.min(rows.end.saturating_sub(1)) {
        if r >= line_count {
            break;
        }
        let line_start = rope.line_to_byte(r);
        let line_end = if r + 1 < line_count {
            rope.line_to_byte(r + 1)
        } else {
            len_bytes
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

fn finalize_rows(out: &mut BTreeMap<usize, DiagnosticRow>) {
    for row in out.values_mut() {
        row.virtual_text.sort_by_key(|(severity, _)| *severity);
        // Worst last, so it is drawn on top of milder ones.
        row.underlines
            .sort_by_key(|&(_, _, s)| std::cmp::Reverse(s));
    }
}

/// The rows of `rows` that diagnostics touch, for drawing.
#[must_use]
pub fn rows(
    diagnostics: &[Diagnostic],
    buf: &Buffer,
    rows: Range<usize>,
) -> BTreeMap<usize, DiagnosticRow> {
    let rope = buf.rope();
    let Some((vis_rows, view_start_byte, next_line_byte)) = viewport_byte_bounds(rope, rows) else {
        return BTreeMap::new();
    };
    let line_count = rope.len_lines();
    let mut out: BTreeMap<usize, DiagnosticRow> = BTreeMap::new();
    for d in diagnostics {
        if d.range.end < view_start_byte || next_line_byte.is_some_and(|end| d.range.start >= end) {
            continue;
        }
        accumulate_diagnostic_row(d, rope, line_count, &vis_rows, &mut out);
    }
    finalize_rows(&mut out);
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

#[path = "diagnostics_nav.rs"]
mod nav;

pub use nav::{at_cursor, float_lines, jump_message, jump_target};

#[cfg(test)]
#[path = "diagnostics_tests.rs"]
mod tests;
