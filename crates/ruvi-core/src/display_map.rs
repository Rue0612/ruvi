//! Display pipeline mapping buffer rows to visual rows (`Fold -> Inlay -> SoftWrap`).

use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;

use compact_str::CompactString;
use ropey::{Rope, RopeSlice};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::coords::{BufferPoint, BufferRow, ByteIdx, DisplayCol, VisualPoint, VisualRow};
use crate::file_lines::line_count;
use crate::tx::InputEdit;

/// Folded range of logical buffer lines (Stage 1 hook for M3 Tree-sitter folds).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoldRegion {
    /// First folded buffer line (inclusive).
    pub start_row: BufferRow,
    /// Last folded buffer line (inclusive).
    pub end_row: BufferRow,
    /// Text shown on the line when the fold is closed.
    pub text: crate::foldtext::FoldText,
}

/// Inline virtual annotation span (Stage 2 hook for M4 LSP inlay hints).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlaySpan {
    /// Byte offset in the buffer where this inlay appears.
    pub pos: ByteIdx,
    /// Virtual text rendered inline.
    pub text: CompactString,
}

/// Metadata describing a single visual row in [`DisplayMap`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VisualRowEntry {
    /// Source logical buffer row.
    pub buffer_row: BufferRow,
    /// Byte range within the buffer row's content (excluding trailing `\n` / `\r\n`).
    pub byte_range: Range<usize>,
    /// Number of `breakindent` columns prepended before `byte_range` text.
    pub breakindent_cols: usize,
    /// Whether this visual row is a soft-wrapped continuation of `buffer_row`.
    pub is_continuation: bool,
    /// Total display column width of this visual row (including `breakindent_cols`).
    pub display_width: usize,
    /// For a closed fold's single visual row: the fold's last buffer row
    /// (`buffer_row` is its first). `None` for ordinary rows.
    pub fold_end: Option<BufferRow>,
}

/// Maps between logical buffer lines and soft-wrapped visual rows.
///
/// Pipeline: `BufferRow -> FoldTransform -> InlayTransform -> SoftWrapTransform -> VisualRow`.
/// In Milestone 1, fold and inlay transforms act as identity hooks while
/// `SoftWrapTransform` performs full grapheme- and display-width-aware wrapping
/// with `breakindent` and tabstop expansion.
#[derive(Clone, Debug, Default)]
pub struct DisplayMap {
    rows: Vec<VisualRowEntry>,
    line_to_first_vrow: Vec<usize>,
    folds: Vec<FoldRegion>,
    inlays: Arc<Vec<InlaySpan>>,
    width: u16,
    wrap: bool,
    breakindent: bool,
    tabstop: u8,
    /// Text and folds of the last [`DisplayMap::rebuild`], so the next one
    /// can lay out only the rows that changed.
    built: Option<BuiltState>,
}

/// What the last [`DisplayMap::rebuild`] laid out.
#[derive(Clone, Debug)]
struct BuiltState {
    rope: Rope,
    /// Disjoint, sorted, clamped closed folds that were collapsed in the last build.
    effective_folds: Vec<(usize, usize)>,
}

/// Soft-wrap settings shared by every row of one rebuild.
#[derive(Clone, Copy)]
struct LineLayout {
    ts: usize,
    wrap: bool,
    breakindent: bool,
    effective_width: usize,
    max_indent: usize,
}

impl DisplayMap {
    /// Creates an empty [`DisplayMap`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the registered fold regions (Stage 1 hook).
    #[must_use]
    pub fn folds(&self) -> &[FoldRegion] {
        &self.folds
    }

    /// Returns the closed fold whose visual row shows buffer `row`, as `(start, end)`.
    #[must_use]
    pub fn closed_fold_at(&self, row: BufferRow) -> Option<(BufferRow, BufferRow)> {
        let &vrow = self.line_to_first_vrow.get(row.0)?;
        let entry = self.rows.get(vrow)?;
        let end = entry.fold_end?;
        (entry.buffer_row <= row && row <= end).then_some((entry.buffer_row, end))
    }

    /// Sets closed fold regions for future rebuilds. Overlapping regions are
    /// allowed; a region inside an earlier, larger one is hidden by it.
    pub fn set_folds(&mut self, folds: Vec<FoldRegion>) {
        self.folds = folds;
    }

    /// The inlay hints laid out, sorted by position.
    #[must_use]
    pub fn inlays(&self) -> &[InlaySpan] {
        &self.inlays
    }

    /// Sets the hints for future rebuilds; positions are in the rope given to
    /// them.
    pub fn set_inlays(&mut self, inlays: Arc<Vec<InlaySpan>>) {
        self.inlays = inlays;
    }

    /// The hints of buffer row `row` (byte positions in the whole text), and
    /// the byte where the row starts.
    #[must_use]
    pub fn row_inlays(&self, rope: &Rope, row: usize) -> (usize, &[InlaySpan]) {
        if self.inlays.is_empty() || row >= line_count(rope) {
            return (0, &[]);
        }
        let start = rope.line_to_byte(row);
        let len = line_content_str(rope.line(row)).len();
        (start, line_spans(&self.inlays, start, len))
    }

    /// Columns the hints before and at `bytes` of `row` add to them.
    #[must_use]
    pub fn inlay_width(&self, rope: &Rope, row: usize, bytes: Range<usize>) -> usize {
        let (start, spans) = self.row_inlays(rope, row);
        width_in(spans, start + bytes.start..start + bytes.end)
    }

    /// Returns the configured viewport width from the last rebuild.
    #[must_use]
    pub const fn viewport_width(&self) -> u16 {
        self.width
    }

    /// Returns the tabstop width used on the last rebuild.
    #[must_use]
    pub const fn tabstop(&self) -> u8 {
        self.tabstop
    }

    /// Drops the cached layout state so the next [`Self::rebuild`] performs a
    /// clean full layout without diffing against the previous rope.
    pub(crate) fn clear_built_cache(&mut self) {
        self.built = None;
    }

    /// Rebuilds the visual row table from `rope` using the provided layout options.
    ///
    /// Guarantees forward progress by always placing at least 1 grapheme per visual
    /// row when `wrap == true`, even at `width <= 1` or when a 2-column CJK/emoji
    /// grapheme exceeds remaining row width. Continuation `breakindent` is strictly
    /// clamped below `viewport_width.saturating_sub(1)`.
    pub fn rebuild(&mut self, rope: &Rope, width: u16, wrap: bool, breakindent: bool, tabstop: u8) {
        let (ts_u8, layout) = Self::make_layout(width, wrap, breakindent, tabstop);
        let same_layout = self.same_layout(width, wrap, breakindent, ts_u8);
        if same_layout && self.folds.is_empty() && self.rebuild_changed_rows(rope, layout) {
            return;
        }
        self.rebuild_full(rope, width, ts_u8, layout);
    }

    /// Incrementally updates the visual row table from `rope` using the
    /// sequential [`InputEdit`] deltas produced by a buffer commit, undo, or
    /// redo, avoiding full-buffer byte scans and supporting active closed folds.
    ///
    /// Falls back to a full rebuild when layout options changed, no prior build
    /// exists, or edit coordinates cannot be reconciled incrementally.
    pub fn rebuild_with_edits(
        &mut self,
        rope: &Rope,
        edits: &[InputEdit],
        width: u16,
        wrap: bool,
        breakindent: bool,
        tabstop: u8,
    ) {
        let (ts_u8, layout) = Self::make_layout(width, wrap, breakindent, tabstop);
        if self.same_layout(width, wrap, breakindent, ts_u8)
            && self.rebuild_changed_rows_from_edits(rope, edits, layout)
        {
            return;
        }
        self.rebuild_full(rope, width, ts_u8, layout);
    }

    fn make_layout(width: u16, wrap: bool, breakindent: bool, tabstop: u8) -> (u8, LineLayout) {
        let ts_u8 = tabstop.max(1);
        let ts = usize::from(ts_u8);
        let effective_width = usize::from(width).max(1);
        let max_indent = effective_width.saturating_sub(2);
        (
            ts_u8,
            LineLayout {
                ts,
                wrap,
                breakindent,
                effective_width,
                max_indent,
            },
        )
    }

    const fn same_layout(&self, width: u16, wrap: bool, breakindent: bool, ts_u8: u8) -> bool {
        self.width == width
            && self.wrap == wrap
            && self.breakindent == breakindent
            && self.tabstop == ts_u8
    }

    fn rebuild_full(&mut self, rope: &Rope, width: u16, ts_u8: u8, layout: LineLayout) {
        self.width = width;
        self.wrap = layout.wrap;
        self.breakindent = layout.breakindent;
        self.tabstop = ts_u8;

        let lines = line_count(rope);
        self.rows.clear();
        self.line_to_first_vrow.clear();
        self.line_to_first_vrow.reserve(lines);

        let effective = effective_closed_folds(&self.folds, lines);
        let mut next_fold = 0usize;
        let mut fold_until: Option<usize> = None;

        for row_idx in 0..lines {
            if let Some(end) = fold_until {
                if row_idx <= end {
                    // Hidden row inside a closed fold: maps to the fold's visual row.
                    self.line_to_first_vrow.push(self.rows.len() - 1);
                    continue;
                }
                fold_until = None;
            }
            if let Some(&(start, end)) = effective.get(next_fold)
                && start == row_idx
            {
                self.line_to_first_vrow.push(self.rows.len());
                self.rows.push(VisualRowEntry {
                    buffer_row: BufferRow(row_idx),
                    byte_range: 0..0,
                    breakindent_cols: 0,
                    is_continuation: false,
                    display_width: 0,
                    fold_end: Some(BufferRow(end)),
                });
                fold_until = Some(end);
                next_fold += 1;
                continue;
            }
            self.line_to_first_vrow.push(self.rows.len());
            Self::layout_line(rope, row_idx, layout, &self.inlays, &mut self.rows);
        }
        self.built = Some(BuiltState {
            rope: rope.clone(),
            effective_folds: effective,
        });
    }

    /// Incrementally lays out only the rows affected by `edits` (expanded for
    /// `\r\n` boundaries and overlapping/changed closed folds), shifting
    /// trailing rows without scanning unchanged buffer bytes.
    fn rebuild_changed_rows_from_edits(
        &mut self,
        rope: &Rope,
        edits: &[InputEdit],
        layout: LineLayout,
    ) -> bool {
        let Some(built) = self.built.as_ref() else {
            return false;
        };
        let old_lines = line_count(&built.rope);
        let new_lines = line_count(rope);
        if self.line_to_first_vrow.len() != old_lines {
            return false;
        }
        let new_effective = effective_closed_folds(&self.folds, new_lines);
        if edits.is_empty() {
            if old_lines == new_lines && built.effective_folds == new_effective {
                self.built = Some(BuiltState {
                    rope: rope.clone(),
                    effective_folds: new_effective,
                });
                return true;
            }
            return false;
        }
        let Some((mut first, mut old_end, mut new_end)) =
            dirty_span_from_edits(edits, old_lines, new_lines)
        else {
            return false;
        };
        if !expand_dirty_span_for_folds(
            &mut first,
            &mut old_end,
            &mut new_end,
            &built.effective_folds,
            &new_effective,
            old_lines,
            new_lines,
        ) {
            return false;
        }
        self.splice_changed_rows(rope, layout, first, old_end, new_end, new_effective);
        true
    }

    /// Lays out again only the rows where `rope` differs from the text of the
    /// last rebuild, shifting the rows after them. Returns `false` (nothing
    /// changed) when that is not possible and a full rebuild is needed.
    fn rebuild_changed_rows(&mut self, rope: &Rope, layout: LineLayout) -> bool {
        let Some(built) = self.built.as_ref() else {
            return false;
        };
        if !built.effective_folds.is_empty() {
            return false;
        }
        let old = &built.rope;
        let old_lines = line_count(old);
        let new_lines = line_count(rope);
        if self.line_to_first_vrow.len() != old_lines {
            return false;
        }
        let (old_len, new_len) = (old.len_bytes(), rope.len_bytes());
        let prefix = common_prefix_bytes(old, rope);
        if prefix == old_len && prefix == new_len {
            self.built = Some(BuiltState {
                rope: rope.clone(),
                effective_folds: Vec::new(),
            });
            return true;
        }
        let suffix = common_suffix_bytes(old, rope).min(old_len.min(new_len) - prefix);
        // One extra row on each side keeps line breaks such as `\r\n` that
        // straddle the changed bytes inside the re-laid-out rows.
        let first = old
            .byte_to_line(prefix)
            .min(rope.byte_to_line(prefix))
            .saturating_sub(1);
        let old_end = old
            .byte_to_line((old_len - suffix + 1).min(old_len))
            .min(old_lines - 1);
        let new_end = rope
            .byte_to_line((new_len - suffix + 1).min(new_len))
            .min(new_lines - 1);
        if old_end < first || new_end < first || old_lines - old_end != new_lines - new_end {
            return false;
        }
        self.splice_changed_rows(rope, layout, first, old_end, new_end, Vec::new());
        true
    }

    /// Re-lays out `first..=new_end` (collapsing any `new_effective` folds in
    /// that span), adjusts trailing row/fold/vrow offsets, and splices them
    /// into `self.rows` and `self.line_to_first_vrow`.
    fn splice_changed_rows(
        &mut self,
        rope: &Rope,
        layout: LineLayout,
        first: usize,
        old_end: usize,
        new_end: usize,
        new_effective: Vec<(usize, usize)>,
    ) {
        let vstart = self.line_to_first_vrow[first];
        let vend = self
            .line_to_first_vrow
            .get(old_end + 1)
            .copied()
            .unwrap_or(self.rows.len());
        let mut new_rows = Vec::new();
        let mut new_firsts = Vec::with_capacity(new_end + 1 - first);
        let mut next_fold = new_effective.partition_point(|&(s, _)| s < first);
        let mut fold_until: Option<usize> = None;

        for row_idx in first..=new_end {
            if let Some(end) = fold_until {
                if row_idx <= end {
                    new_firsts.push(vstart + new_rows.len() - 1);
                    continue;
                }
                fold_until = None;
            }
            if let Some(&(start, end)) = new_effective.get(next_fold)
                && start == row_idx
            {
                new_firsts.push(vstart + new_rows.len());
                new_rows.push(VisualRowEntry {
                    buffer_row: BufferRow(row_idx),
                    byte_range: 0..0,
                    breakindent_cols: 0,
                    is_continuation: false,
                    display_width: 0,
                    fold_end: Some(BufferRow(end)),
                });
                fold_until = Some(end);
                next_fold += 1;
                continue;
            }
            new_firsts.push(vstart + new_rows.len());
            Self::layout_line(rope, row_idx, layout, &self.inlays, &mut new_rows);
        }

        let old_vcount = vend - vstart;
        let (rows_grow, row_delta) = (new_end >= old_end, new_end.abs_diff(old_end));
        let (vrows_grow, vrow_delta) = (
            new_rows.len() >= old_vcount,
            new_rows.len().abs_diff(old_vcount),
        );
        if row_delta > 0 {
            for entry in &mut self.rows[vend..] {
                let row = &mut entry.buffer_row.0;
                *row = if rows_grow {
                    *row + row_delta
                } else {
                    *row - row_delta
                };
                if let Some(end) = entry.fold_end.as_mut() {
                    end.0 = if rows_grow {
                        end.0 + row_delta
                    } else {
                        end.0 - row_delta
                    };
                }
            }
        }
        if vrow_delta > 0 {
            for v in &mut self.line_to_first_vrow[old_end + 1..] {
                *v = if vrows_grow {
                    *v + vrow_delta
                } else {
                    *v - vrow_delta
                };
            }
        }
        self.rows.splice(vstart..vend, new_rows);
        self.line_to_first_vrow.splice(first..=old_end, new_firsts);
        self.built = Some(BuiltState {
            rope: rope.clone(),
            effective_folds: new_effective,
        });
    }

    /// Appends the visual rows of buffer row `row_idx` (no closed fold) to `out`.
    fn layout_line(
        rope: &Rope,
        row_idx: usize,
        layout: LineLayout,
        inlays: &[InlaySpan],
        out: &mut Vec<VisualRowEntry>,
    ) {
        let line_cow = line_content_str(rope.line(row_idx));
        let line = line_cow.as_ref();
        let (start, hints) = if inlays.is_empty() {
            (0, inlays)
        } else {
            let start = rope.line_to_byte(row_idx);
            (start, line_spans(inlays, start, line.len()))
        };

        if line.is_empty() {
            out.push(VisualRowEntry {
                buffer_row: BufferRow(row_idx),
                byte_range: 0..0,
                breakindent_cols: 0,
                is_continuation: false,
                display_width: width_in(hints, start..start + 1),
                fold_end: None,
            });
            return;
        }

        // Printable ASCII: every byte is one column, so rows are plain slices.
        if hints.is_empty() && line.bytes().all(|b| matches!(b, b' '..=b'~')) {
            Self::layout_printable_ascii(line, row_idx, layout, out);
        } else {
            Self::layout_graphemes(line, row_idx, layout, (start, hints), out);
        }
    }

    /// [`DisplayMap::layout_line`] for a non-empty line, grapheme by grapheme.
    fn layout_graphemes(
        line: &str,
        row_idx: usize,
        layout: LineLayout,
        (start, hints): (usize, &[InlaySpan]),
        out: &mut Vec<VisualRowEntry>,
    ) {
        let LineLayout {
            ts,
            wrap,
            breakindent,
            effective_width,
            max_indent,
        } = layout;
        if !wrap {
            let mut text_width = 0usize;
            for (_, g) in line_graphemes(line) {
                text_width += grapheme_width(g, text_width, ts);
            }
            let total_width = text_width + width_in(hints, start..start + line.len() + 1);
            out.push(VisualRowEntry {
                buffer_row: BufferRow(row_idx),
                byte_range: 0..line.len(),
                breakindent_cols: 0,
                is_continuation: false,
                display_width: total_width,
                fold_end: None,
            });
            return;
        }

        let raw_indent = if breakindent {
            compute_leading_indent_cols(line, ts)
        } else {
            0
        };
        let clamped_indent = raw_indent.min(max_indent);

        let mut row_byte_start = 0usize;
        let mut row_indent = 0usize;
        let mut row_width = 0usize;
        let mut row_has_graphemes = false;
        let mut is_continuation = false;
        let mut logical_col = 0usize;

        for (g_start, g) in line_graphemes(line) {
            let gw = grapheme_width(g, logical_col, ts);
            // A hint stays on the row of the character it comes before.
            let hint = width_in(hints, start + g_start..start + g_start + g.len());

            if row_has_graphemes && row_width + hint + gw > effective_width {
                out.push(VisualRowEntry {
                    buffer_row: BufferRow(row_idx),
                    byte_range: row_byte_start..g_start,
                    breakindent_cols: row_indent,
                    is_continuation,
                    display_width: row_width,
                    fold_end: None,
                });
                row_byte_start = g_start;
                is_continuation = true;
                row_indent = if breakindent { clamped_indent } else { 0 };
                row_width = row_indent;
            }

            row_width += hint + gw;
            logical_col += gw;
            row_has_graphemes = true;
        }

        out.push(VisualRowEntry {
            buffer_row: BufferRow(row_idx),
            byte_range: row_byte_start..line.len(),
            breakindent_cols: row_indent,
            is_continuation,
            display_width: row_width + width_in(hints, start + line.len()..start + line.len() + 1),
            fold_end: None,
        });
    }

    /// [`DisplayMap::layout_line`] for a non-empty line of printable ASCII,
    /// without walking it column by column.
    fn layout_printable_ascii(
        line: &str,
        row_idx: usize,
        layout: LineLayout,
        out: &mut Vec<VisualRowEntry>,
    ) {
        let len = line.len();
        let row = |range: Range<usize>, indent: usize, is_continuation: bool| VisualRowEntry {
            buffer_row: BufferRow(row_idx),
            display_width: indent + range.len(),
            byte_range: range,
            breakindent_cols: indent,
            is_continuation,
            fold_end: None,
        };
        if !layout.wrap {
            out.push(row(0..len, 0, false));
            return;
        }
        let width = layout.effective_width;
        let indent = if layout.breakindent {
            (len - line.trim_start_matches(' ').len()).min(layout.max_indent)
        } else {
            0
        };
        let mut start = width.min(len);
        out.push(row(0..start, 0, false));
        // A continuation row always takes at least one column.
        let per_row = width.saturating_sub(indent).max(1);
        while start < len {
            let end = (start + per_row).min(len);
            out.push(row(start..end, indent, true));
            start = end;
        }
    }

    /// Returns the total number of visual rows across the document.
    #[must_use]
    pub fn visual_line_count(&self) -> usize {
        self.rows.len()
    }

    /// Returns the [`VisualRowEntry`] for `vrow`, if in bounds.
    #[must_use]
    pub fn visual_row(&self, vrow: VisualRow) -> Option<&VisualRowEntry> {
        self.rows.get(vrow.0)
    }

    /// Returns the range of visual row indices belonging to `row`.
    #[must_use]
    pub fn visual_rows_for_buffer_row(&self, row: BufferRow) -> Range<usize> {
        let Some(&start) = self.line_to_first_vrow.get(row.0) else {
            return 0..0;
        };
        if self.rows.get(start).is_some_and(|e| {
            e.fold_end
                .is_some_and(|end| e.buffer_row <= row && row <= end)
        }) {
            return start..start + 1;
        }
        let end = self
            .line_to_first_vrow
            .get(row.0 + 1)
            .copied()
            .unwrap_or(self.rows.len());
        start..end
    }

    /// Maps a buffer `(row, byte_col)` position to its [`VisualPoint`].
    #[must_use]
    pub fn buffer_to_visual(&self, row: BufferRow, byte_col: usize, rope: &Rope) -> VisualPoint {
        if self.rows.is_empty() {
            return VisualPoint::default();
        }

        let clamped_row = row.0.min(line_count(rope).saturating_sub(1));
        let vrange = self.visual_rows_for_buffer_row(BufferRow(clamped_row));
        if vrange.is_empty() {
            return VisualPoint::default();
        }
        if self.rows[vrange.start].fold_end.is_some() {
            return VisualPoint::new(VisualRow(vrange.start), DisplayCol(0));
        }

        let line_cow = line_content_str(rope.line(clamped_row));
        let line = line_cow.as_ref();

        let mut clamped_byte = byte_col.min(line.len());
        while clamped_byte > 0 && !line.is_char_boundary(clamped_byte) {
            clamped_byte -= 1;
        }

        let mut target_vrow = vrange.end - 1;
        if clamped_byte < line.len() {
            for vidx in vrange.clone() {
                let entry = &self.rows[vidx];
                if clamped_byte >= entry.byte_range.start && clamped_byte < entry.byte_range.end {
                    target_vrow = vidx;
                    break;
                }
            }
        }

        let entry = &self.rows[target_vrow];
        let ts = usize::from(self.tabstop.max(1));
        let mut logical_col = display_width_slice(line, 0, entry.byte_range.start, 0, ts);
        let mut col = entry.breakindent_cols;

        let seg = &line[entry.byte_range.start..clamped_byte.max(entry.byte_range.start)];
        for (_, g) in seg.grapheme_indices(true) {
            let gw = grapheme_width(g, logical_col, ts);
            col += gw;
            logical_col += gw;
        }
        // The cursor sits after a hint in front of its character, and before
        // one at the end of the line.
        let after = (clamped_byte + 1).min(line.len());
        col += self.inlay_width(rope, clamped_row, entry.byte_range.start..after);

        VisualPoint::new(VisualRow(target_vrow), DisplayCol(col))
    }

    /// Maps a visual `(vrow, vcol)` position back to its [`BufferPoint`].
    #[must_use]
    pub fn visual_to_buffer(&self, vrow: VisualRow, vcol: DisplayCol, rope: &Rope) -> BufferPoint {
        if self.rows.is_empty() {
            return BufferPoint::default();
        }

        let clamped_vrow = vrow.0.min(self.rows.len() - 1);
        let entry = &self.rows[clamped_vrow];
        let row_idx = entry.buffer_row.0.min(line_count(rope).saturating_sub(1));
        let line_cow = line_content_str(rope.line(row_idx));
        let line = line_cow.as_ref();

        if vcol.0 <= entry.breakindent_cols || entry.byte_range.is_empty() {
            return BufferPoint::new(entry.buffer_row, entry.byte_range.start.min(line.len()));
        }

        let ts = usize::from(self.tabstop.max(1));
        let mut logical_col = display_width_slice(line, 0, entry.byte_range.start, 0, ts);
        let target_content_col = vcol.0 - entry.breakindent_cols;
        let seg_start = entry.byte_range.start.min(line.len());
        let seg_end = entry.byte_range.end.min(line.len());
        let seg = &line[seg_start..seg_end];

        let mut col = 0usize;
        let mut last_g_start = seg_start;
        let (line_start, hints) = self.row_inlays(rope, row_idx);

        for (rel_start, g) in seg.grapheme_indices(true) {
            last_g_start = seg_start + rel_start;
            let gw = grapheme_width(g, logical_col, ts);
            let at = line_start + last_g_start;
            let hint = width_in(hints, at..at + g.len());
            if col + hint + gw > target_content_col {
                return BufferPoint::new(entry.buffer_row, last_g_start);
            }
            col += hint + gw;
            logical_col += gw;
        }

        let is_last_vrow_of_line = self
            .rows
            .get(clamped_vrow + 1)
            .is_none_or(|next| next.buffer_row != entry.buffer_row);

        let byte_col = if is_last_vrow_of_line {
            seg_end
        } else {
            last_g_start
        };
        BufferPoint::new(entry.buffer_row, byte_col)
    }
}

fn line_content_str(slice: RopeSlice<'_>) -> Cow<'_, str> {
    let raw: Cow<'_, str> = match slice.as_str() {
        Some(s) => Cow::Borrowed(s),
        None => Cow::Owned(slice.to_string()),
    };
    match raw {
        Cow::Borrowed(s) => Cow::Borrowed(trim_line_ending(s)),
        Cow::Owned(mut s) => {
            let trimmed_len = trim_line_ending(&s).len();
            s.truncate(trimmed_len);
            Cow::Owned(s)
        }
    }
}

#[path = "display_map_incremental.rs"]
mod incremental;
#[path = "display_map_inlays.rs"]
mod inlays;
use self::inlays::{line_spans, width_in};

#[cfg(test)]
use self::incremental::{byte_scan_calls, reset_byte_scan_calls};
use self::incremental::{
    common_prefix_bytes, common_suffix_bytes, dirty_span_from_edits, effective_closed_folds,
    expand_dirty_span_for_folds,
};

fn trim_line_ending(s: &str) -> &str {
    let s = s.strip_suffix('\n').unwrap_or(s);
    s.strip_suffix('\r').unwrap_or(s)
}

/// Display width of grapheme `g` at `logical_col`. An invisible one is as wide as its code.
#[must_use]
pub fn grapheme_display_width(g: &str, logical_col: usize, tabstop: usize) -> usize {
    let ts = tabstop.max(1);
    if g == "\t" {
        ts - (logical_col % ts)
    } else {
        UnicodeWidthStr::width(crate::visible_text::visible_grapheme(g).as_ref())
    }
}

/// Computes the terminal display width of a single Unicode scalar `ch`.
#[must_use]
pub fn char_display_width(ch: char) -> usize {
    UnicodeWidthChar::width(ch).unwrap_or(0)
}

fn grapheme_width(g: &str, logical_col: usize, tabstop: usize) -> usize {
    grapheme_display_width(g, logical_col, tabstop)
}

/// Grapheme clusters of one line (without its line ending) with their byte
/// offsets. ASCII text skips Unicode segmentation: there every byte is its
/// own cluster, as `\r\n` cannot occur inside a line.
fn line_graphemes(line: &str) -> LineGraphemes<'_> {
    if line.is_ascii() {
        LineGraphemes::Ascii(line, 0)
    } else {
        LineGraphemes::Unicode(line.grapheme_indices(true))
    }
}

enum LineGraphemes<'a> {
    Ascii(&'a str, usize),
    Unicode(unicode_segmentation::GraphemeIndices<'a>),
}

impl<'a> Iterator for LineGraphemes<'a> {
    type Item = (usize, &'a str);

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Ascii(line, at) => {
                let i = *at;
                let g = line.get(i..i + 1)?;
                *at += 1;
                Some((i, g))
            }
            Self::Unicode(it) => it.next(),
        }
    }
}

fn compute_leading_indent_cols(line: &str, tabstop: usize) -> usize {
    let mut cols = 0usize;
    for (_, g) in line_graphemes(line) {
        if g == " " {
            cols += 1;
        } else if g == "\t" {
            cols += tabstop - (cols % tabstop);
        } else {
            break;
        }
    }
    cols
}

fn display_width_slice(
    line: &str,
    start: usize,
    end: usize,
    mut logical_col: usize,
    tabstop: usize,
) -> usize {
    if start >= end || end > line.len() {
        return 0;
    }
    let mut width = 0usize;
    for (_, g) in line[start..end].grapheme_indices(true) {
        let gw = grapheme_width(g, logical_col, tabstop);
        width += gw;
        logical_col += gw;
    }
    width
}

#[cfg(test)]
#[path = "display_map_tests.rs"]
mod tests;
