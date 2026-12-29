//! Live `:substitute` preview calculation (`inccommand=split`) with exact
//! replacement byte spans for highlighting and syntax-span projection.

use std::collections::BTreeMap;

use ruvi_core::buffer::Buffer;
use ruvi_core::coords::BufferRow;
use ruvi_core::editor::{
    SubstitutePreviewRow, SubstitutePreviewSnapshot, SubstituteReplacementSpan,
};

use super::{
    SubstituteSpec, compile_substitute_regex, line_content_str_and_start, resolve_line_range,
    translate_vim_replacement,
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
}

impl SubstitutePreview {
    /// Converts this preview into a [`SubstitutePreviewSnapshot`] for [`ruvi_core::editor::EditorState`].
    #[must_use]
    pub fn to_snapshot(&self) -> SubstitutePreviewSnapshot {
        SubstitutePreviewSnapshot {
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

/// Cursor-aware read-only `inccommand=split` preview calculation.
#[must_use]
pub fn compute_substitute_preview_at(
    buf: &Buffer,
    cursor_row: usize,
    spec: &SubstituteSpec,
    last_search: Option<&str>,
    opts: SearchOptions,
    max_preview_lines: usize,
) -> Option<SubstitutePreview> {
    live_substitute(buf, cursor_row, spec, last_search, opts, max_preview_lines)?.preview
}

/// Everything shown while a `:s` command is typed.
pub(crate) struct LiveSubstitute {
    /// The preview pane's content; `None` when nothing matches.
    pub(crate) preview: Option<SubstitutePreview>,
    /// Byte ranges to be replaced, per line, over the whole range.
    pub(crate) matches: BTreeMap<BufferRow, Vec<(usize, usize)>>,
}

/// Scans the range of `spec`. `None` when the pattern or the range is not valid yet.
pub(crate) fn live_substitute(
    buf: &Buffer,
    cursor_row: usize,
    spec: &SubstituteSpec,
    last_search: Option<&str>,
    opts: SearchOptions,
    max_preview_lines: usize,
) -> Option<LiveSubstitute> {
    let (_, regex) = compile_substitute_regex(spec, last_search, opts).ok()?;
    let (start_row, end_row) =
        resolve_line_range(buf, spec.range.as_ref(), cursor_row, last_search, opts).ok()?;
    let rust_repl = translate_vim_replacement(&spec.replacement);

    let mut lines = Vec::new();
    let mut matches = BTreeMap::new();
    let mut total_matches = 0usize;
    let mut affected_lines = 0usize;

    for row in start_row..=end_row {
        let (_, before) = line_content_str_and_start(buf, row);
        let mut after = String::new();
        let mut replacements = Vec::new();
        let mut last_end = 0usize;
        let mut line_matches = 0usize;

        let mut apply_match = |caps: &regex::Captures<'_>| {
            let Some(m) = caps.get(0) else {
                return;
            };
            after.push_str(&before[last_end..m.start()]);
            let after_start = after.len();
            caps.expand(&rust_repl, &mut after);
            let after_end = after.len();
            replacements.push(SubstituteReplacementSpan {
                before_start: m.start(),
                before_end: m.end(),
                after_start,
                after_end,
            });
            last_end = m.end();
            line_matches += 1;
        };

        if spec.flags.global {
            for caps in regex.captures_iter(&before) {
                apply_match(&caps);
            }
        } else if let Some(caps) = regex.captures(&before) {
            apply_match(&caps);
        }

        if line_matches > 0 {
            after.push_str(&before[last_end..]);
            total_matches += line_matches;
            affected_lines += 1;
            let ranges = replacements
                .iter()
                .map(|span| (span.before_start, span.before_end))
                .collect();
            matches.insert(BufferRow(row), ranges);
            if lines.len() < max_preview_lines {
                lines.push(SubstitutePreviewLine {
                    row: BufferRow(row),
                    before,
                    after,
                    replacements,
                });
            }
        }
    }

    let preview = (total_matches > 0).then_some(SubstitutePreview {
        lines,
        total_matches,
        affected_lines,
    });
    Some(LiveSubstitute { preview, matches })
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
