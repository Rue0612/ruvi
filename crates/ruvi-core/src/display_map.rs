//! Display pipeline mapping buffer rows to visual rows (`Fold -> Inlay -> SoftWrap`).

use std::borrow::Cow;
use std::ops::Range;

use compact_str::CompactString;
use ropey::{Rope, RopeSlice};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::coords::{BufferPoint, BufferRow, ByteIdx, DisplayCol, VisualPoint, VisualRow};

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
    inlays: Vec<InlaySpan>,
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
    folded: bool,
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

    /// Returns the registered inlay spans (Stage 2 hook).
    #[must_use]
    pub fn inlays(&self) -> &[InlaySpan] {
        &self.inlays
    }

    /// Sets inlay spans for future rebuilds.
    pub fn set_inlays(&mut self, inlays: Vec<InlaySpan>) {
        self.inlays = inlays;
    }

    /// Returns the configured viewport width from the last rebuild.
    #[must_use]
    pub const fn viewport_width(&self) -> u16 {
        self.width
    }

    /// Returns whether soft-wrapping was enabled on the last rebuild.
    #[must_use]
    pub const fn wrap_enabled(&self) -> bool {
        self.wrap
    }

    /// Returns whether `breakindent` was enabled on the last rebuild.
    #[must_use]
    pub const fn breakindent_enabled(&self) -> bool {
        self.breakindent
    }

    /// Returns the tabstop width used on the last rebuild.
    #[must_use]
    pub const fn tabstop(&self) -> u8 {
        self.tabstop
    }

    /// Rebuilds the visual row table from `rope` using the provided layout options.
    ///
    /// Guarantees forward progress by always placing at least 1 grapheme per visual
    /// row when `wrap == true`, even at `width <= 1` or when a 2-column CJK/emoji
    /// grapheme exceeds remaining row width. Continuation `breakindent` is strictly
    /// clamped below `viewport_width.saturating_sub(1)`.
    pub fn rebuild(&mut self, rope: &Rope, width: u16, wrap: bool, breakindent: bool, tabstop: u8) {
        let ts_u8 = tabstop.max(1);
        let ts = usize::from(ts_u8);
        let effective_width = usize::from(width).max(1);
        let max_indent = effective_width.saturating_sub(2);
        let layout = LineLayout {
            ts,
            wrap,
            breakindent,
            effective_width,
            max_indent,
        };
        let same_layout = self.width == width
            && self.wrap == wrap
            && self.breakindent == breakindent
            && self.tabstop == ts_u8;
        if same_layout && self.folds.is_empty() && self.rebuild_changed_rows(rope, layout) {
            return;
        }

        self.width = width;
        self.wrap = wrap;
        self.breakindent = breakindent;
        self.tabstop = ts_u8;

        let line_count = rope.len_lines().max(1);
        self.rows.clear();
        self.line_to_first_vrow.clear();
        self.line_to_first_vrow.reserve(line_count);

        // Closed folds, outermost only, sorted by start row.
        let mut closed: Vec<(usize, usize)> = self
            .folds
            .iter()
            .map(|f| (f.start_row.0, f.end_row.0.min(line_count - 1)))
            .filter(|(s, e)| s < e)
            .collect();
        closed.sort_unstable();
        let mut next_fold = 0usize;
        let mut fold_until: Option<usize> = None;

        for row_idx in 0..line_count {
            if let Some(end) = fold_until {
                if row_idx <= end {
                    // Hidden row inside a closed fold: maps to the fold's visual row.
                    self.line_to_first_vrow.push(self.rows.len() - 1);
                    continue;
                }
                fold_until = None;
            }
            while next_fold < closed.len() && closed[next_fold].0 < row_idx {
                next_fold += 1;
            }
            if let Some(&(start, end)) = closed.get(next_fold)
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
                continue;
            }
            self.line_to_first_vrow.push(self.rows.len());
            Self::layout_line(rope, row_idx, layout, &mut self.rows);
        }
        self.built = Some(BuiltState {
            rope: rope.clone(),
            folded: !self.folds.is_empty(),
        });
    }

    /// Lays out again only the rows where `rope` differs from the text of the
    /// last rebuild, shifting the rows after them. Returns `false` (nothing
    /// changed) when that is not possible and a full rebuild is needed.
    fn rebuild_changed_rows(&mut self, rope: &Rope, layout: LineLayout) -> bool {
        let Some(built) = self.built.as_ref() else {
            return false;
        };
        if built.folded {
            return false;
        }
        let old = &built.rope;
        let old_lines = old.len_lines().max(1);
        let new_lines = rope.len_lines().max(1);
        if self.line_to_first_vrow.len() != old_lines {
            return false;
        }
        let (old_len, new_len) = (old.len_bytes(), rope.len_bytes());
        let prefix = common_prefix_bytes(old, rope);
        if prefix == old_len && prefix == new_len {
            self.built = Some(BuiltState {
                rope: rope.clone(),
                folded: false,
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
        let old_end = old.byte_to_line((old_len - suffix + 1).min(old_len));
        let new_end = rope.byte_to_line((new_len - suffix + 1).min(new_len));
        if old_end < first || new_end < first || old_lines - old_end != new_lines - new_end {
            return false;
        }

        let vstart = self.line_to_first_vrow[first];
        let vend = self
            .line_to_first_vrow
            .get(old_end + 1)
            .copied()
            .unwrap_or(self.rows.len());
        let mut new_rows = Vec::new();
        let mut new_firsts = Vec::with_capacity(new_end + 1 - first);
        for row_idx in first..=new_end {
            new_firsts.push(vstart + new_rows.len());
            Self::layout_line(rope, row_idx, layout, &mut new_rows);
        }
        let old_vcount = vend - vstart;
        let (rows_grow, row_delta) = (new_end >= old_end, new_end.abs_diff(old_end));
        let (vrows_grow, vrow_delta) = (
            new_rows.len() >= old_vcount,
            new_rows.len().abs_diff(old_vcount),
        );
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
        for v in &mut self.line_to_first_vrow[old_end + 1..] {
            *v = if vrows_grow {
                *v + vrow_delta
            } else {
                *v - vrow_delta
            };
        }
        self.rows.splice(vstart..vend, new_rows);
        self.line_to_first_vrow.splice(first..=old_end, new_firsts);
        self.built = Some(BuiltState {
            rope: rope.clone(),
            folded: false,
        });
        true
    }

    /// Appends the visual rows of buffer row `row_idx` (no closed fold) to `out`.
    fn layout_line(rope: &Rope, row_idx: usize, layout: LineLayout, out: &mut Vec<VisualRowEntry>) {
        let line_cow = line_content_str(rope.line(row_idx));
        let line = line_cow.as_ref();

        if line.is_empty() {
            out.push(VisualRowEntry {
                buffer_row: BufferRow(row_idx),
                byte_range: 0..0,
                breakindent_cols: 0,
                is_continuation: false,
                display_width: 0,
                fold_end: None,
            });
            return;
        }

        // Printable ASCII: every byte is one column, so rows are plain slices.
        if line.bytes().all(|b| matches!(b, b' '..=b'~')) {
            Self::layout_printable_ascii(line, row_idx, layout, out);
        } else {
            Self::layout_graphemes(line, row_idx, layout, out);
        }
    }

    /// [`DisplayMap::layout_line`] for a non-empty line, grapheme by grapheme.
    fn layout_graphemes(
        line: &str,
        row_idx: usize,
        layout: LineLayout,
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
            let mut total_width = 0usize;
            for (_, g) in line_graphemes(line) {
                total_width += grapheme_width(g, total_width, ts);
            }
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

            if row_has_graphemes && row_width + gw > effective_width {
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

            row_width += gw;
            logical_col += gw;
            row_has_graphemes = true;
        }

        out.push(VisualRowEntry {
            buffer_row: BufferRow(row_idx),
            byte_range: row_byte_start..line.len(),
            breakindent_cols: row_indent,
            is_continuation,
            display_width: row_width,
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
        if self.rows.is_empty() || rope.len_lines() == 0 {
            return VisualPoint::default();
        }

        let clamped_row = row.0.min(rope.len_lines().saturating_sub(1));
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

        VisualPoint::new(VisualRow(target_vrow), DisplayCol(col))
    }

    /// Maps a visual `(vrow, vcol)` position back to its [`BufferPoint`].
    #[must_use]
    pub fn visual_to_buffer(&self, vrow: VisualRow, vcol: DisplayCol, rope: &Rope) -> BufferPoint {
        if self.rows.is_empty() || rope.len_lines() == 0 {
            return BufferPoint::default();
        }

        let clamped_vrow = vrow.0.min(self.rows.len() - 1);
        let entry = &self.rows[clamped_vrow];
        let row_idx = entry.buffer_row.0.min(rope.len_lines().saturating_sub(1));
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

        for (rel_start, g) in seg.grapheme_indices(true) {
            last_g_start = seg_start + rel_start;
            let gw = grapheme_width(g, logical_col, ts);
            if col + gw > target_content_col {
                return BufferPoint::new(entry.buffer_row, last_g_start);
            }
            col += gw;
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

/// Number of leading bytes `a` and `b` share.
fn common_prefix_bytes(a: &Rope, b: &Rope) -> usize {
    let (mut ca, mut cb) = (a.chunks(), b.chunks());
    let (mut sa, mut sb): (&[u8], &[u8]) = (&[], &[]);
    let mut same = 0;
    loop {
        while sa.is_empty() {
            let Some(c) = ca.next() else { return same };
            sa = c.as_bytes();
        }
        while sb.is_empty() {
            let Some(c) = cb.next() else { return same };
            sb = c.as_bytes();
        }
        let k = sa.len().min(sb.len());
        if sa[..k] != sb[..k] {
            return same + sa.iter().zip(sb).take_while(|(x, y)| x == y).count();
        }
        same += k;
        sa = &sa[k..];
        sb = &sb[k..];
    }
}

/// Number of trailing bytes `a` and `b` share.
fn common_suffix_bytes(a: &Rope, b: &Rope) -> usize {
    let (mut ca, mut cb) = (
        a.chunks_at_byte(a.len_bytes()).0,
        b.chunks_at_byte(b.len_bytes()).0,
    );
    let (mut sa, mut sb): (&[u8], &[u8]) = (&[], &[]);
    let mut same = 0;
    loop {
        while sa.is_empty() {
            let Some(c) = ca.prev() else { return same };
            sa = c.as_bytes();
        }
        while sb.is_empty() {
            let Some(c) = cb.prev() else { return same };
            sb = c.as_bytes();
        }
        let k = sa.len().min(sb.len());
        let (ta, tb) = (&sa[sa.len() - k..], &sb[sb.len() - k..]);
        if ta != tb {
            return same
                + ta.iter()
                    .rev()
                    .zip(tb.iter().rev())
                    .take_while(|(x, y)| x == y)
                    .count();
        }
        same += k;
        sa = &sa[..sa.len() - k];
        sb = &sb[..sb.len() - k];
    }
}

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
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn narrow_viewport_cjk_emoji_terminates_and_places_one_grapheme() {
        let rope = Rope::from_str("    🦀界a\n");
        let mut dm = DisplayMap::new();

        // Width 1 with 2-col emoji and CJK chars must still terminate cleanly
        dm.rebuild(&rope, 1, true, true, 8);
        // Line 0 ("    🦀界a"): 4 spaces + 🦀 + 界 + a = 7 visual rows, line 1 ("") = 1 row -> 8 total
        assert_eq!(dm.visual_line_count(), 8);
        for vidx in 0..dm.visual_line_count() {
            let entry = dm.visual_row(VisualRow(vidx)).unwrap();
            assert_eq!(entry.breakindent_cols, 0);
        }

        // Width 2: breakindent still clamped < (2 - 1) = 1 -> 0
        dm.rebuild(&rope, 2, true, true, 8);
        for vidx in 0..dm.visual_line_count() {
            let entry = dm.visual_row(VisualRow(vidx)).unwrap();
            assert!(entry.breakindent_cols < 1);
        }
    }

    #[test]
    fn breakindent_and_tabstop_mapping() {
        let rope = Rope::from_str("\tabcdefghij");
        let mut dm = DisplayMap::new();
        // tabstop = 4 -> '\t' is 4 cols, indent is 4 cols, width = 10 (< 9 max_indent = 8)
        dm.rebuild(&rope, 10, true, true, 4);
        assert_eq!(dm.visual_line_count(), 2);

        let r0 = dm.visual_row(VisualRow(0)).unwrap();
        assert_eq!(r0.breakindent_cols, 0);
        assert!(!r0.is_continuation);
        assert_eq!(r0.byte_range, 0..7); // '\t' (4) + "abcdef" (6) = 10

        let r1 = dm.visual_row(VisualRow(1)).unwrap();
        assert_eq!(r1.breakindent_cols, 4);
        assert!(r1.is_continuation);
        assert_eq!(r1.byte_range, 7..11); // indent (4) + "ghij" (4) = 8

        // 'g' at byte 7 maps to visual row 1, col 4 (after breakindent)
        assert_eq!(
            dm.buffer_to_visual(BufferRow(0), 7, &rope),
            VisualPoint::new(VisualRow(1), DisplayCol(4))
        );
        assert_eq!(
            dm.visual_to_buffer(VisualRow(1), DisplayCol(4), &rope),
            BufferPoint::new(BufferRow(0), 7)
        );
    }

    #[test]
    fn nowrap_single_visual_row_per_buffer_row() {
        let rope = Rope::from_str("hello world\nsecond line");
        let mut dm = DisplayMap::new();
        dm.rebuild(&rope, 4, false, true, 8);
        assert_eq!(dm.visual_line_count(), 2);
        assert_eq!(dm.visual_row(VisualRow(0)).unwrap().display_width, 11);
        assert_eq!(dm.visual_row(VisualRow(1)).unwrap().display_width, 11);
    }

    proptest! {
        #[test]
        fn prop_display_map_invariants(
            text in "([a-z \t🦀界]{0,24}\n?){1,5}",
            width in 0u16..40,
            wrap in any::<bool>(),
            breakindent in any::<bool>(),
            tabstop in 1u8..12,
            vcol in 0usize..50,
        ) {
            let rope = Rope::from_str(&text);
            let mut dm = DisplayMap::new();
            dm.rebuild(&rope, width, wrap, breakindent, tabstop);

            let effective_width = usize::from(width).max(1);
            prop_assert!(dm.visual_line_count() >= rope.len_lines());

            for vidx in 0..dm.visual_line_count() {
                let entry = dm.visual_row(VisualRow(vidx)).unwrap();
                let line_cow = line_content_str(rope.line(entry.buffer_row.0));
                let line = line_cow.as_ref();

                // Byte range is valid and char-boundary aligned
                prop_assert!(entry.byte_range.start <= entry.byte_range.end);
                prop_assert!(entry.byte_range.end <= line.len());
                prop_assert!(line.is_char_boundary(entry.byte_range.start));
                prop_assert!(line.is_char_boundary(entry.byte_range.end));

                // Continuation indent strictly < viewport_width.saturating_sub(1) when width >= 2
                if effective_width >= 2 {
                    prop_assert!(entry.breakindent_cols < effective_width.saturating_sub(1));
                } else {
                    prop_assert_eq!(entry.breakindent_cols, 0);
                }

                // Non-empty line segment always contains at least 1 grapheme
                if !line.is_empty() {
                    prop_assert!(!entry.byte_range.is_empty());
                }

                // visual_to_buffer -> buffer_to_visual stays on the same visual row
                let bp = dm.visual_to_buffer(VisualRow(vidx), DisplayCol(vcol), &rope);
                let vp = dm.buffer_to_visual(bp.row, bp.byte_col, &rope);
                prop_assert_eq!(vp.row, VisualRow(vidx));
            }

            // Every char boundary on every buffer row maps to a valid visual point
            for row_idx in 0..rope.len_lines() {
                let line_cow = line_content_str(rope.line(row_idx));
                let line = line_cow.as_ref();
                for (b_idx, _) in line.char_indices() {
                    let vp = dm.buffer_to_visual(BufferRow(row_idx), b_idx, &rope);
                    prop_assert!(vp.row.0 < dm.visual_line_count());
                    prop_assert_eq!(dm.visual_row(vp.row).unwrap().buffer_row, BufferRow(row_idx));
                }
            }
        }
    }

    proptest! {
        #[test]
        fn prop_rebuilding_changed_rows_matches_a_full_rebuild(
            text in "([a-z \t\r界]{0,12}\n?){1,8}",
            edits in proptest::collection::vec(
                (0usize..200, 0usize..6, "([a-z \r界]{0,6}\n?){0,2}"),
                1..6,
            ),
            width in 1u16..16,
            wrap in any::<bool>(),
        ) {
            let mut rope = Rope::from_str(&text);
            let mut dm = DisplayMap::new();
            dm.rebuild(&rope, width, wrap, true, 4);
            for (at, del, insert) in edits {
                let len = rope.len_chars();
                let start = at.min(len);
                let end = (start + del).min(len);
                rope.remove(start..end);
                rope.insert(start, &insert);
                dm.rebuild(&rope, width, wrap, true, 4);
                let mut full = DisplayMap::new();
                full.rebuild(&rope, width, wrap, true, 4);
                prop_assert_eq!(&dm.rows, &full.rows);
                prop_assert_eq!(&dm.line_to_first_vrow, &full.line_to_first_vrow);
            }
        }
    }

    proptest! {
        #[test]
        fn prop_ascii_lines_split_like_unicode_segmentation(line in "[\\x00-\\x09\\x0b\\x0c\\x0e-\\x7f]{0,40}") {
            let fast: Vec<_> = line_graphemes(&line).collect();
            let full: Vec<_> = line.grapheme_indices(true).collect();
            prop_assert_eq!(fast, full);
        }
    }

    proptest! {
        #[test]
        fn prop_printable_ascii_fast_path_matches_grapheme_layout(
            line in "[ -~]{1,60}",
            width in 0u16..30,
            wrap in any::<bool>(),
            breakindent in any::<bool>(),
        ) {
            let effective_width = usize::from(width).max(1);
            let layout = LineLayout {
                ts: 4,
                wrap,
                breakindent,
                effective_width,
                max_indent: effective_width.saturating_sub(2),
            };
            let (mut fast, mut slow) = (Vec::new(), Vec::new());
            DisplayMap::layout_printable_ascii(&line, 3, layout, &mut fast);
            DisplayMap::layout_graphemes(&line, 3, layout, &mut slow);
            prop_assert_eq!(fast, slow);
        }
    }

    #[test]
    fn common_prefix_and_suffix_cross_chunks() {
        let a = Rope::from_str(&"abc\n".repeat(2000));
        let mut b = a.clone();
        b.insert(4000, "X");
        assert_eq!(common_prefix_bytes(&a, &b), 4000);
        assert_eq!(common_suffix_bytes(&a, &b), 4000);
        assert_eq!(common_prefix_bytes(&a, &a), 8000);
        assert_eq!(common_suffix_bytes(&a, &Rope::new()), 0);
    }

    fn fold(start: usize, end: usize) -> FoldRegion {
        FoldRegion {
            start_row: BufferRow(start),
            end_row: BufferRow(end),
            text: crate::foldtext::FoldText::default(),
        }
    }

    #[test]
    fn closed_folds_collapse_to_one_visual_row() {
        let rope = Rope::from_str("a\nb\nc\nd\ne\nf\n");
        let mut dm = DisplayMap::new();
        // Nested fold 2..=3 is hidden by the outer closed fold 1..=4.
        dm.set_folds(vec![fold(2, 3), fold(1, 4)]);
        dm.rebuild(&rope, 80, true, true, 8);
        // rows: a, [fold b..e], f, "" (trailing empty line)
        assert_eq!(dm.visual_line_count(), 4);
        let entry = dm.visual_row(VisualRow(1)).unwrap();
        assert_eq!(entry.buffer_row, BufferRow(1));
        assert_eq!(entry.fold_end, Some(BufferRow(4)));
        for row in 1..=4 {
            assert_eq!(
                dm.visual_rows_for_buffer_row(BufferRow(row)),
                1..2,
                "row {row}"
            );
            assert_eq!(
                dm.closed_fold_at(BufferRow(row)),
                Some((BufferRow(1), BufferRow(4)))
            );
            let vp = dm.buffer_to_visual(BufferRow(row), 0, &rope);
            assert_eq!((vp.row, vp.col), (VisualRow(1), DisplayCol(0)));
        }
        assert_eq!(dm.closed_fold_at(BufferRow(5)), None);
        assert_eq!(
            dm.visual_row(VisualRow(2)).unwrap().buffer_row,
            BufferRow(5)
        );
        assert_eq!(
            dm.visual_to_buffer(VisualRow(1), DisplayCol(3), &rope).row,
            BufferRow(1)
        );
    }

    #[test]
    fn folds_past_the_end_are_clamped_and_empty_ones_ignored() {
        let rope = Rope::from_str("a\nb\nc");
        let mut dm = DisplayMap::new();
        dm.set_folds(vec![fold(1, 99), fold(0, 0)]);
        dm.rebuild(&rope, 80, false, false, 8);
        assert_eq!(dm.visual_line_count(), 2);
        assert_eq!(
            dm.visual_row(VisualRow(1)).unwrap().fold_end,
            Some(BufferRow(2))
        );
    }
}
