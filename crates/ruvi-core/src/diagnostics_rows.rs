//! Building one [`DiagnosticRow`] per line from the diagnostics that touch it.

use super::*;

pub(super) fn accumulate_diagnostic_row(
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
