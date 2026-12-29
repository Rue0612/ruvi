//! Building one [`DiagnosticRow`] per line from the diagnostics that touch it.

use super::*;
use crate::file_lines;

pub(super) fn accumulate_diagnostic_row(
    d: &Diagnostic,
    rope: &ropey::Rope,
    line_count: usize,
    rows: &Range<usize>,
    out: &mut BTreeMap<usize, DiagnosticRow>,
) {
    let len_bytes = rope.len_bytes();
    // A problem after the last line break shows on the last line.
    let start_row = rope
        .byte_to_line(d.range.start.min(len_bytes))
        .min(line_count - 1);
    let end_row = rope.byte_to_line(d.range.end.min(len_bytes));
    if start_row < line_count && rows.contains(&start_row) {
        let row = out.entry(start_row).or_default();
        row.sign = Some(row.sign.map_or(d.severity, |s| s.min(d.severity)));
        // A plugin's message is drawn under the line, whole.
        if !d.from_plugin() {
            let first = d.message.lines().next().unwrap_or("").trim();
            row.virtual_text.push((d.severity, first.to_owned()));
        }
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

pub(super) fn finalize_rows(out: &mut BTreeMap<usize, DiagnosticRow>) {
    for row in out.values_mut() {
        row.virtual_text.sort_by_key(|(severity, _)| *severity);
        // Worst last, so it is drawn on top of milder ones.
        row.underlines
            .sort_by_key(|&(_, _, s)| std::cmp::Reverse(s));
    }
}

/// Converts a visible row range into clamped `(vis_rows, view_start_byte, next_line_byte)`.
/// Returns `None` when no buffer line overlaps `rows`.
pub(super) fn viewport_byte_bounds(
    rope: &ropey::Rope,
    rows: Range<usize>,
) -> Option<(Range<usize>, usize, Option<usize>)> {
    let line_count = file_lines::line_count(rope);
    let vis_start = rows.start;
    let vis_end = rows.end.min(line_count);
    if vis_start >= vis_end {
        return None;
    }
    let view_start_byte = rope.line_to_byte(vis_start);
    let next_line_byte = (vis_end < line_count).then(|| rope.line_to_byte(vis_end));
    Some((vis_start..vis_end, view_start_byte, next_line_byte))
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
    let line_count = file_lines::line_count(rope);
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

impl DiagnosticStore {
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
        let line_count = file_lines::line_count(rope);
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
