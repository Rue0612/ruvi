//! Live `:substitute` preview snapshot (`inccommand=split`) with replacement
//! byte spans and projected Tree-sitter syntax highlights.

use super::{Buffer, BufferRow, EditorState, WindowState};
use crate::highlight::RowHighlights;

/// Byte range of one replacement inside a `:substitute` preview row, in both
/// original (`before`) and proposed (`after`) UTF-8 byte coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SubstituteReplacementSpan {
    /// Inclusive UTF-8 byte start in `before`.
    pub before_start: usize,
    /// Exclusive UTF-8 byte end in `before`.
    pub before_end: usize,
    /// Inclusive UTF-8 byte start in `after`.
    pub after_start: usize,
    /// Exclusive UTF-8 byte end in `after`.
    pub after_end: usize,
}

/// Single line diff row for `inccommand=split` live `:substitute` preview.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubstitutePreviewRow {
    /// 0-based buffer row index.
    pub row: BufferRow,
    /// Original line text.
    pub before: String,
    /// Proposed line text after substitution.
    pub after: String,
    /// Sorted, non-overlapping replacement byte spans mapping `before` to `after`.
    pub replacements: Vec<SubstituteReplacementSpan>,
    /// Tree-sitter syntax highlight spans projected onto `after` byte coordinates.
    pub syntax: RowHighlights,
}

/// The `:s` command as typed so far.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TypedSubstitute {
    /// What it looks for.
    pub find: String,
    /// What it writes instead; `None` until the pattern is closed.
    pub with: Option<String>,
    /// Whether the lines show the new text, and not yet what was found.
    pub replaces: bool,
    /// Whether the pattern and the range make sense, so that the totals count.
    pub counted: bool,
    /// The range is the whole file (`%`).
    pub whole_file: bool,
    /// Every match of a line, not only the first (`g`).
    pub every_match: bool,
    /// Ask before each one (`c`).
    pub ask_first: bool,
    /// Upper and lower case are the same (`i`).
    pub any_case: bool,
    /// Whether to show those letters (`which_key`).
    pub hints: bool,
}

/// Live preview snapshot for `inccommand=split` (`:substitute`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SubstitutePreviewSnapshot {
    /// The command it previews.
    pub command: TypedSubstitute,
    /// Preview rows (capped for display).
    pub lines: Vec<SubstitutePreviewRow>,
    /// Total number of matches across the targeted range.
    pub total_matches: usize,
    /// Total number of lines modified by the substitution.
    pub affected_lines: usize,
    /// The range goes on past what was counted, so both totals are minimums.
    pub more: bool,
}

/// Projects sorted, disjoint Tree-sitter syntax spans from a row's original
/// (`before`) byte coordinates onto the proposed (`after`) line, excluding the
/// replaced byte ranges themselves (which are highlighted separately).
#[must_use]
pub fn project_syntax_spans(
    before_spans: &RowHighlights,
    replacements: &[SubstituteReplacementSpan],
) -> RowHighlights {
    if before_spans.is_empty() {
        return Vec::new();
    }
    if replacements.is_empty() {
        return before_spans.clone();
    }

    // Build untouched (before_start, before_end, after_start) segments between replacements.
    let mut segments: Vec<(usize, usize, usize)> = Vec::with_capacity(replacements.len() + 1);
    let mut cur_before = 0usize;
    let mut cur_after = 0usize;
    for repl in replacements {
        if repl.before_start > cur_before {
            segments.push((cur_before, repl.before_start, cur_after));
        }
        cur_before = repl.before_end;
        cur_after = repl.after_end;
    }
    segments.push((cur_before, usize::MAX, cur_after));

    let mut out = Vec::with_capacity(before_spans.len());
    let mut seg_idx = 0usize;

    for &(span_start, span_end, group) in before_spans {
        while seg_idx < segments.len() && segments[seg_idx].1 <= span_start {
            seg_idx += 1;
        }
        let mut idx = seg_idx;
        while idx < segments.len() {
            let (seg_b_start, seg_b_end, seg_a_start) = segments[idx];
            if seg_b_start >= span_end {
                break;
            }
            let ov_start = span_start.max(seg_b_start);
            let ov_end = span_end.min(seg_b_end);
            if ov_start < ov_end {
                let mapped_start = seg_a_start + (ov_start - seg_b_start);
                let mapped_end = seg_a_start + (ov_end - seg_b_start);
                out.push((mapped_start, mapped_end, group));
            }
            idx += 1;
        }
    }

    out
}

impl EditorState {
    /// Clones the active `:substitute` preview and projects Tree-sitter syntax
    /// spans from `buf` onto each preview row's proposed `after` line.
    pub(super) fn substitute_preview_snapshot(
        &self,
        win: &WindowState,
        buf: &Buffer,
    ) -> Option<SubstitutePreviewSnapshot> {
        let preview = self.substitute_preview.as_ref()?;
        let lines = preview
            .lines
            .iter()
            .map(|line| {
                let syntax = self.projected_row_syntax(win, buf, line);
                SubstitutePreviewRow {
                    row: line.row,
                    before: line.before.clone(),
                    after: line.after.clone(),
                    replacements: line.replacements.clone(),
                    syntax,
                }
            })
            .collect();
        Some(SubstitutePreviewSnapshot {
            command: preview.command.clone(),
            lines,
            total_matches: preview.total_matches,
            affected_lines: preview.affected_lines,
            more: preview.more,
        })
    }

    #[cfg_attr(
        not(feature = "treesitter"),
        expect(clippy::unused_self, reason = "uses `self` with tree-sitter")
    )]
    fn projected_row_syntax(
        &self,
        win: &WindowState,
        buf: &Buffer,
        line: &SubstitutePreviewRow,
    ) -> RowHighlights {
        let rows = line.row.0..line.row.0.saturating_add(1);
        #[cfg(feature = "treesitter")]
        let mut map = self
            .syntax_map
            .row_highlights(win.buffer_id, buf.rope(), rows.clone());
        #[cfg(not(feature = "treesitter"))]
        let mut map = {
            let _ = win;
            std::collections::BTreeMap::new()
        };
        super::paint_server_colors(buf, std::slice::from_ref(&rows), &mut map);
        map.get(&line.row)
            .map(|spans| project_syntax_spans(spans, &line.replacements))
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::highlight::HighlightGroup;

    #[test]
    fn project_syntax_spans_shifts_after_longer_replacement() {
        // before: "pub enum Capability {"
        //          0..3     4..8    9..19  20..21
        // after:  "pub enum Permission {"  (+0 bytes) or "pub enum Grant {" (-5 bytes)
        let before = vec![
            (0, 3, HighlightGroup::Keyword),
            (4, 8, HighlightGroup::Keyword),
            (9, 19, HighlightGroup::Type),
            (20, 21, HighlightGroup::PunctuationSpecial),
        ];
        let repls = vec![SubstituteReplacementSpan {
            before_start: 9,
            before_end: 19,
            after_start: 9,
            after_end: 14, // "Grant" (5 bytes, -5 shift)
        }];
        let projected = project_syntax_spans(&before, &repls);
        assert_eq!(
            projected,
            vec![
                (0, 3, HighlightGroup::Keyword),
                (4, 8, HighlightGroup::Keyword),
                (15, 16, HighlightGroup::PunctuationSpecial),
            ]
        );
    }

    #[test]
    fn project_syntax_spans_splits_span_around_multiple_replacements() {
        // before: "/// foo and foo!" (single Comment span 0..16)
        // after:  "/// bar1 and bar1!" (each "foo" -> "bar1", +1 byte twice)
        let before = vec![(0, 16, HighlightGroup::Comment)];
        let repls = vec![
            SubstituteReplacementSpan {
                before_start: 4,
                before_end: 7,
                after_start: 4,
                after_end: 8,
            },
            SubstituteReplacementSpan {
                before_start: 12,
                before_end: 15,
                after_start: 13,
                after_end: 17,
            },
        ];
        let projected = project_syntax_spans(&before, &repls);
        assert_eq!(
            projected,
            vec![
                (0, 4, HighlightGroup::Comment),
                (8, 13, HighlightGroup::Comment),
                (17, 18, HighlightGroup::Comment),
            ]
        );
    }

    #[test]
    fn project_syntax_spans_handles_deletion_replacement() {
        // before: "let foo_bar = 1;"
        // after:  "let _bar = 1;" (delete "foo" at 4..7)
        let before = vec![
            (0, 3, HighlightGroup::Keyword),
            (4, 11, HighlightGroup::Variable),
            (14, 15, HighlightGroup::Number),
        ];
        let repls = vec![SubstituteReplacementSpan {
            before_start: 4,
            before_end: 7,
            after_start: 4,
            after_end: 4,
        }];
        let projected = project_syntax_spans(&before, &repls);
        assert_eq!(
            projected,
            vec![
                (0, 3, HighlightGroup::Keyword),
                (4, 8, HighlightGroup::Variable),
                (11, 12, HighlightGroup::Number),
            ]
        );
    }
}
