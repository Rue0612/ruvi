//! Live `:substitute` preview calculation (`inccommand=split`) with exact
//! replacement byte spans for highlighting and syntax-span projection.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::ops::Range;

use ruvi_core::buffer::Buffer;
use ruvi_core::coords::BufferRow;
use ruvi_core::editor::{
    SubstitutePreviewRow, SubstitutePreviewSnapshot, SubstituteReplacementSpan, TypedSubstitute,
};

use super::{
    SubstituteSpec, compile_substitute_regex, resolve_line_range, translate_vim_replacement,
};
use crate::search::SearchOptions;

/// Single line diff entry produced by [`compute_substitute_preview`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubstitutePreviewLine {
    /// 0-based buffer row index.
    pub row: BufferRow,
    /// Original line text (excluding trailing line ending).
    pub before: String,
    /// Proposed line text after substitution.
    pub after: String,
    /// Sorted, non-overlapping replacement byte spans mapping `before` to `after`.
    pub replacements: Vec<SubstituteReplacementSpan>,
}

/// Read-only live preview for `inccommand=split`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubstitutePreview {
    /// Preview rows (capped at `max_preview_lines`).
    pub lines: Vec<SubstitutePreviewLine>,
    /// Total number of matches across the targeted range.
    pub total_matches: usize,
    /// Total number of lines affected across the targeted range.
    pub affected_lines: usize,
    /// The range goes on past what was read, so both totals are minimums.
    pub more: bool,
}

impl SubstitutePreview {
    /// Converts this preview into a [`SubstitutePreviewSnapshot`] for [`ruvi_core::editor::EditorState`].
    #[must_use]
    pub fn to_snapshot(&self) -> SubstitutePreviewSnapshot {
        SubstitutePreviewSnapshot {
            command: TypedSubstitute::default(),
            lines: self
                .lines
                .iter()
                .map(|line| SubstitutePreviewRow {
                    row: line.row,
                    before: line.before.clone(),
                    after: line.after.clone(),
                    replacements: line.replacements.clone(),
                    syntax: Vec::new(),
                })
                .collect(),
            total_matches: self.total_matches,
            affected_lines: self.affected_lines,
            more: self.more,
        }
    }
}

/// Read-only `inccommand=split` preview calculation.
///
/// Uses row `0` when `spec.range` refers to the current line; callers with an active
/// cursor row should prefer [`compute_substitute_preview_at`].
#[must_use]
pub fn compute_substitute_preview(
    buf: &Buffer,
    spec: &SubstituteSpec,
    last_search: Option<&str>,
    opts: SearchOptions,
    max_preview_lines: usize,
) -> Option<SubstitutePreview> {
    compute_substitute_preview_at(buf, 0, spec, last_search, opts, max_preview_lines)
}

/// Cursor-aware read-only `inccommand=split` preview calculation over the whole range.
#[must_use]
pub fn compute_substitute_preview_at(
    buf: &Buffer,
    cursor_row: usize,
    spec: &SubstituteSpec,
    last_search: Option<&str>,
    opts: SearchOptions,
    max_preview_lines: usize,
) -> Option<SubstitutePreview> {
    let limits = PreviewLimits {
        lines: max_preview_lines,
        bytes: usize::MAX,
    };
    live_substitute(buf, cursor_row, spec, last_search, opts, limits, &[])?.preview
}

/// How much of the range a preview may go through.
#[derive(Clone, Copy)]
pub(crate) struct PreviewLimits {
    /// Most changed lines listed.
    pub(crate) lines: usize,
    /// Text read, from the start of the range, to list and count matches.
    pub(crate) bytes: usize,
}

/// Everything shown while a `:s` command is typed.
pub(crate) struct LiveSubstitute {
    /// The preview pane's content; `None` when nothing matches.
    pub(crate) preview: Option<SubstitutePreview>,
    /// Byte ranges to be replaced on the marked rows.
    pub(crate) matches: BTreeMap<BufferRow, Vec<(usize, usize)>>,
}

/// Previews `spec` within `limits`, and finds its matches on `marked_rows`.
/// `None` when the pattern or the range is not valid yet.
pub(crate) fn live_substitute(
    buf: &Buffer,
    cursor_row: usize,
    spec: &SubstituteSpec,
    last_search: Option<&str>,
    opts: SearchOptions,
    limits: PreviewLimits,
    marked_rows: &[Range<usize>],
) -> Option<LiveSubstitute> {
    let (_, regex) = compile_substitute_regex(spec, last_search, opts).ok()?;
    let (start_row, end_row) =
        resolve_line_range(buf, spec.range.as_ref(), cursor_row, last_search, opts).ok()?;
    let rust_repl = translate_vim_replacement(&spec.replacement);
    let per_line = if spec.flags.global { usize::MAX } else { 1 };

    let mut preview = SubstitutePreview {
        lines: Vec::new(),
        total_matches: 0,
        affected_lines: 0,
        more: false,
    };
    let mut bytes_left = limits.bytes;
    for row in start_row..=end_row {
        if bytes_left == 0 {
            preview.more = true;
            break;
        }
        bytes_left = bytes_left.saturating_sub(buf.rope().line(row).len_bytes().max(1));
        let text = line_text(buf, row);
        let found = regex.find_iter(&text).take(per_line).count();
        if found == 0 {
            continue;
        }
        preview.total_matches += found;
        preview.affected_lines += 1;
        if preview.lines.len() < limits.lines {
            let line = preview_line(&regex, &rust_repl, BufferRow(row), &text, per_line);
            preview.lines.push(line);
        }
    }

    let mut matches = BTreeMap::new();
    let marked = marked_rows
        .iter()
        .flat_map(|rows| rows.start.max(start_row)..rows.end.min(end_row + 1));
    for row in marked {
        let text = line_text(buf, row);
        let ranges: Vec<_> = regex
            .find_iter(&text)
            .take(per_line)
            .map(|m| (m.start(), m.end()))
            .collect();
        if !ranges.is_empty() {
            matches.insert(BufferRow(row), ranges);
        }
    }

    let preview = (preview.total_matches > 0 || preview.more).then_some(preview);
    Some(LiveSubstitute { preview, matches })
}

/// The text of `row` without its line ending, borrowed when the rope allows.
fn line_text(buf: &Buffer, row: usize) -> Cow<'_, str> {
    let slice = buf.rope().line(row);
    let mut len = slice.len_bytes();
    if len > 0 && slice.byte(len - 1) == b'\n' {
        len -= 1;
        if len > 0 && slice.byte(len - 1) == b'\r' {
            len -= 1;
        }
    }
    Cow::from(slice.byte_slice(..len))
}

/// `before` as it is and as the command would leave it.
fn preview_line(
    regex: &regex::Regex,
    replacement: &str,
    row: BufferRow,
    before: &str,
    per_line: usize,
) -> SubstitutePreviewLine {
    let mut after = String::new();
    let mut replacements = Vec::new();
    let mut last_end = 0;
    for caps in regex.captures_iter(before).take(per_line) {
        let Some(m) = caps.get(0) else {
            continue;
        };
        after.push_str(&before[last_end..m.start()]);
        let after_start = after.len();
        caps.expand(replacement, &mut after);
        replacements.push(SubstituteReplacementSpan {
            before_start: m.start(),
            before_end: m.end(),
            after_start,
            after_end: after.len(),
        });
        last_end = m.end();
    }
    after.push_str(&before[last_end..]);
    SubstitutePreviewLine {
        row,
        before: before.to_owned(),
        after,
        replacements,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ex::{LineRange, SubstituteFlags};

    #[test]
    fn preview_records_multiple_replacement_spans_on_same_line() {
        let buf = Buffer::from_text("Self::Ui, Self::Exec, Self::Network\n");
        let spec = SubstituteSpec {
            range: Some(LineRange::WholeBuffer),
            pattern: "Self::".to_owned(),
            replacement: "Capability::".to_owned(),
            flags: SubstituteFlags {
                global: true,
                ..SubstituteFlags::default()
            },
        };
        let preview =
            compute_substitute_preview(&buf, &spec, None, SearchOptions::default(), 16).unwrap();
        assert_eq!(preview.total_matches, 3);
        assert_eq!(preview.affected_lines, 1);
        let row = &preview.lines[0];
        assert_eq!(
            row.after,
            "Capability::Ui, Capability::Exec, Capability::Network"
        );
        assert_eq!(row.replacements.len(), 3);
        for span in &row.replacements {
            assert_eq!(&row.before[span.before_start..span.before_end], "Self::");
            assert_eq!(&row.after[span.after_start..span.after_end], "Capability::");
        }
    }
}
