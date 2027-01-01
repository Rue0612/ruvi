//! What a window draws over its text in the render snapshot: syntax
//! highlights, fold markers, mark signs, diagnostics, indent guides and
//! TODO comments.

use super::*;

#[cfg(feature = "treesitter")]
const TODO_CONTEXT_ROWS: usize = 10;

/// Row and byte range of the match a search is on.
pub(super) type CurrentMatch = Option<(BufferRow, usize, usize)>;

impl EditorState {
    /// Syntax highlights for the rows a window currently shows, plus (when
    /// `todo_comments` is enabled and the viewport starts below row 0) the
    /// highlight context for the 10 rows above the viewport.
    pub(super) fn window_syntax_highlights(
        &self,
        win: &WindowState,
        buf: &Buffer,
        height: u16,
    ) -> (
        BTreeMap<BufferRow, crate::highlight::RowHighlights>,
        BTreeMap<BufferRow, crate::highlight::RowHighlights>,
    ) {
        if let Some(look) = buf.look() {
            return (look.highlights.clone(), BTreeMap::new());
        }
        let ranges = visible_highlight_row_ranges(win, height);
        let (mut visible, above) = self.grammar_highlights(win, buf, ranges.clone());
        paint_server_colors(buf, &ranges, &mut visible);
        (visible, above)
    }

    /// The part of [`Self::window_syntax_highlights`] that the grammar finds.
    #[cfg_attr(
        not(feature = "treesitter"),
        expect(
            clippy::unused_self,
            reason = "method signature stays consistent when treesitter feature is disabled"
        )
    )]
    fn grammar_highlights(
        &self,
        win: &WindowState,
        buf: &Buffer,
        mut ranges: Vec<std::ops::Range<usize>>,
    ) -> (
        BTreeMap<BufferRow, crate::highlight::RowHighlights>,
        BTreeMap<BufferRow, crate::highlight::RowHighlights>,
    ) {
        #[cfg(feature = "treesitter")]
        {
            let Some(first_visible) = ranges.first().map(|r| r.start) else {
                return (BTreeMap::new(), BTreeMap::new());
            };
            let include_context = win.options.todo_comments
                && first_visible > 0
                && self.syntax_map.language(win.buffer_id).is_some();
            if include_context {
                ranges[0].start = first_visible.saturating_sub(TODO_CONTEXT_ROWS);
                let mut all =
                    self.syntax_map
                        .row_highlights_ranges(win.buffer_id, buf.rope(), &ranges);
                let visible = all.split_off(&BufferRow(first_visible));
                (visible, all)
            } else {
                let visible =
                    self.syntax_map
                        .row_highlights_ranges(win.buffer_id, buf.rope(), &ranges);
                (visible, BTreeMap::new())
            }
        }
        #[cfg(not(feature = "treesitter"))]
        {
            let _ = (win, buf, &mut ranges);
            (BTreeMap::new(), BTreeMap::new())
        }
    }

    /// Fold markers for the rows a window shows: rows where a fold starts,
    /// `true` when that fold is closed. Empty unless `foldcolumn` is on.
    #[cfg_attr(
        not(feature = "treesitter"),
        expect(clippy::unused_self, reason = "uses `self` with tree-sitter")
    )]
    pub(super) fn window_fold_markers(
        &self,
        win: &WindowState,
        buf: &Buffer,
        height: u16,
    ) -> BTreeMap<BufferRow, bool> {
        if !win.options.foldcolumn {
            return BTreeMap::new();
        }
        let rows = visible_buffer_rows(win, height);
        let closed = live_closed_folds(win, buf);
        let mut markers: BTreeMap<BufferRow, bool> = closed
            .iter()
            .filter(|(s, _)| rows.contains(s))
            .map(|&(s, _)| (BufferRow(s), true))
            .collect();
        #[cfg(feature = "treesitter")]
        for f in self
            .syntax_map
            .fold_ranges_starting_in(win.buffer_id, buf.rope(), rows.clone())
        {
            markers.entry(BufferRow(f.start_row)).or_insert(false);
        }
        for &(start, _) in buf.look().map_or(&[][..], |look| &look.folds) {
            if rows.contains(&start) {
                markers.entry(BufferRow(start)).or_insert(false);
            }
        }
        // A closed fold hides the markers of the folds inside it.
        markers
            .retain(|row, _| outermost_closed_fold(closed, row.0).is_none_or(|(s, _)| s == row.0));
        if !win.options.fold_open_markers {
            markers.retain(|_, closed| *closed);
        }
        markers
    }

    /// Visible rows of `win` that hold a mark, for the sign column. Local marks
    /// (`a`-`z`) come first, then global marks (`A`-`Z`) of this buffer; the
    /// first name in that order wins a row.
    pub(super) fn window_mark_signs(
        &self,
        win: &WindowState,
        buf: &Buffer,
        height: u16,
    ) -> BTreeMap<BufferRow, char> {
        let mut signs = BTreeMap::new();
        if !win.options.mark_signs || !win.options.signcolumn {
            return signs;
        }
        let rows = visible_buffer_rows(win, height);
        for (name, point) in buf.local_mark_points() {
            if rows.contains(&point.row.0) {
                signs.entry(point.row).or_insert(name);
            }
        }
        for (&name, mark) in &self.global_marks {
            if name.is_ascii_uppercase()
                && mark.buffer_id == Some(win.buffer_id)
                && rows.contains(&mark.row.0)
            {
                signs.entry(mark.row).or_insert(name);
            }
        }
        signs
    }

    /// Diagnostics for the rows `win` shows.
    pub(super) fn window_diagnostics(
        &self,
        win: &WindowState,
        buf: &Buffer,
        height: u16,
    ) -> BTreeMap<BufferRow, crate::diagnostics::DiagnosticRow> {
        if self.diagnostics.is_empty() {
            return BTreeMap::new();
        }
        self.diagnostics
            .rows_for_buffer(win.buffer_id, buf, visible_buffer_rows(win, height))
            .into_iter()
            .map(|(row, d)| (BufferRow(row), d))
            .collect()
    }

    /// Indent guides for the rows `win` shows, computed like
    /// indent-blankline.nvim: from 30 lines above the view to 30 below.
    pub(super) fn window_indent_guides(
        &self,
        win: &WindowState,
        buf: &Buffer,
        height: u16,
    ) -> BTreeMap<BufferRow, crate::indent_guides::GuideRow> {
        use crate::indent_guides::{GuideChars, IndentOptions, Scope, compute};
        const MARGIN: usize = 30;
        const EXCLUDED_FILETYPES: &[&str] = &[
            "lspinfo",
            "packer",
            "checkhealth",
            "help",
            "man",
            "gitcommit",
            "TelescopePrompt",
            "TelescopeResults",
            "",
        ];
        let mut guides = BTreeMap::new();
        if !win.options.indent_guides {
            return guides;
        }
        let filetype = self.buffer_filetype(win.buffer_id, buf).unwrap_or_default();
        if EXCLUDED_FILETYPES.contains(&filetype.as_str()) {
            return guides;
        }
        let rope = buf.rope();
        let line_count = buf.len_lines();
        let rows = visible_buffer_rows(win, height);
        let last_visible = rows.end.saturating_sub(2).min(line_count.saturating_sub(1));
        let start = rows.start.saturating_sub(MARGIN);
        let end = (last_visible + 1 + MARGIN).min(line_count);
        if start >= end {
            return guides;
        }
        let texts: Vec<String> = (start..end).map(|r| line_text(rope, r)).collect();
        let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
        let opts = IndentOptions {
            shiftwidth: usize::from(buf.options().shiftwidth),
            tabstop: usize::from(win.options.tabstop.max(1)),
            smart_indent_cap: true,
        };
        let list = win.options.list;
        let mut tab = win.options.listchars.tab.chars();
        let chars = GuideChars {
            indent: '\u{258e}',
            tab: list
                .then(|| {
                    let first = tab.next()?;
                    Some((first, tab.next().unwrap_or(' '), tab.next()))
                })
                .flatten(),
            trail: list.then_some(win.options.listchars.trail),
        };
        let scope = if win.options.indent_scope {
            self.indent_scope(win, buf)
                .map(|(start_row, end_row, end_col)| Scope {
                    start_row,
                    end_row,
                    end_col,
                    start_line: line_text(rope, start_row),
                    end_line: line_text(rope, end_row),
                })
        } else {
            None
        };
        for (i, drawn) in compute(&refs, start, opts, chars, scope.as_ref())
            .into_iter()
            .enumerate()
        {
            let row = start + i;
            if row < rows.start || row > last_visible {
                continue;
            }
            if !drawn.cells.is_empty() || !drawn.underlines.is_empty() {
                guides.insert(BufferRow(row), drawn);
            }
        }
        guides
    }

    /// Todo comment highlights for the rows `win` shows. Like
    /// todo-comments.nvim, keywords count only inside tree-sitter comments;
    /// scanning starts 10 rows above the view so multiline todos that begin
    /// above it still color their visible lines.
    #[cfg(feature = "treesitter")]
    pub(super) fn window_todo_comments(
        &self,
        win: &WindowState,
        buf: &Buffer,
        height: u16,
        visible: &BTreeMap<BufferRow, crate::highlight::RowHighlights>,
        above: &BTreeMap<BufferRow, crate::highlight::RowHighlights>,
    ) -> BTreeMap<BufferRow, crate::todo_comments::TodoRow> {
        use crate::highlight::{HighlightGroup, RowHighlights};
        let mut out = BTreeMap::new();
        if !win.options.todo_comments || self.syntax_map.language(win.buffer_id).is_none() {
            return out;
        }
        let rope = buf.rope();
        let lines = buf.len_lines();
        let ranges = visible_highlight_row_ranges(win, height);
        let Some(first_visible) = ranges.first().map(|r| r.start) else {
            return out;
        };
        let spans = |row: usize| -> Option<&RowHighlights> {
            let key = BufferRow(row);
            if row < first_visible {
                above.get(&key)
            } else {
                visible.get(&key)
            }
        };
        for (idx, range) in ranges.into_iter().enumerate() {
            let start = if idx == 0 {
                range.start.saturating_sub(TODO_CONTEXT_ROWS)
            } else {
                range.start
            };
            let end = range.end.min(lines);
            if start >= end {
                continue;
            }
            let texts: Vec<String> = (start..end).map(|r| line_text(rope, r)).collect();
            let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
            let todos = crate::todo_comments::compute(&refs, |i, col| {
                spans(start + i).is_some_and(|s| {
                    s.iter()
                        .any(|&(a, b, g)| g == HighlightGroup::Comment && a <= col && col < b)
                })
            });
            for (i, todo) in todos.into_iter().enumerate() {
                if let Some(todo) = todo
                    && start + i >= range.start
                {
                    out.insert(BufferRow(start + i), todo);
                }
            }
        }
        out
    }

    #[cfg(not(feature = "treesitter"))]
    #[expect(clippy::unused_self, reason = "the tree-sitter build uses `self`")]
    pub(super) fn window_todo_comments(
        &self,
        win: &WindowState,
        buf: &Buffer,
        height: u16,
        visible: &BTreeMap<BufferRow, crate::highlight::RowHighlights>,
        above: &BTreeMap<BufferRow, crate::highlight::RowHighlights>,
    ) -> BTreeMap<BufferRow, crate::todo_comments::TodoRow> {
        let _ = (win, buf, height, visible, above);
        BTreeMap::new()
    }

    /// The tree-sitter scope around `win`'s cursor (indent-blankline).
    #[cfg(feature = "treesitter")]
    pub(super) fn indent_scope(
        &self,
        win: &WindowState,
        buf: &Buffer,
    ) -> Option<(usize, usize, usize)> {
        let (row, byte_col) = cursor_row_byte_col_for(win.cursor, buf);
        self.syntax_map.indent_scope(win.buffer_id, row.0, byte_col)
    }

    #[cfg(not(feature = "treesitter"))]
    #[expect(
        clippy::unused_self,
        reason = "method signature stays consistent when treesitter feature is disabled"
    )]
    pub(super) const fn indent_scope(
        &self,
        _win: &WindowState,
        _buf: &Buffer,
    ) -> Option<(usize, usize, usize)> {
        None
    }

    /// The buffer rows the active window shows, without those hidden in a
    /// closed fold.
    #[must_use]
    pub fn active_visible_rows(&self) -> Vec<std::ops::Range<usize>> {
        self.windows
            .get(&self.active_window)
            .map_or_else(Vec::new, |win| {
                visible_highlight_row_ranges(win, win.viewport.1)
            })
    }

    /// Sets search match highlights and the focused match projected into [`RenderSnapshot`].
    pub fn set_search_highlights(
        &mut self,
        highlights: SearchRows,
        current_match: Option<(BufferRow, usize, usize)>,
    ) {
        let mut starts: Vec<(BufferRow, usize)> = highlights
            .iter()
            .flat_map(|(&row, ranges)| ranges.iter().map(move |&(start, _)| (row, start)))
            .collect();
        if !starts.is_sorted() {
            starts.sort_unstable();
        }
        self.note_search_text();
        self.search_highlights = Arc::new(highlights);
        self.search_match_starts = Arc::new(starts);
        self.current_search_match = current_match;
    }

    /// Sets precomputed shared search highlights and sorted match starts in `O(1)`.
    pub fn set_search_highlights_shared(
        &mut self,
        highlights: Arc<SearchRows>,
        match_starts: Arc<Vec<(BufferRow, usize)>>,
        current_match: Option<(BufferRow, usize, usize)>,
    ) {
        self.note_search_text();
        self.search_highlights = highlights;
        self.search_match_starts = match_starts;
        self.current_search_match = current_match;
    }

    /// Notes the text that the search highlights are for.
    fn note_search_text(&mut self) {
        self.search_buffer = self.active_buffer_id();
        self.search_version = self.active_buffer().version();
    }

    /// Whether the search highlights were set for the active buffer as its
    /// text is now.
    #[must_use]
    pub fn search_is_current(&self) -> bool {
        self.search_buffer == self.active_buffer_id()
            && self.search_version == self.active_buffer().version()
    }

    /// Clears all search match highlights from [`RenderSnapshot`].
    pub fn clear_search_highlights(&mut self) {
        self.note_search_text();
        if !self.search_highlights.is_empty() {
            self.search_highlights = Arc::new(BTreeMap::new());
        }
        if !self.search_match_starts.is_empty() {
            self.search_match_starts = Arc::new(Vec::new());
        }
        self.current_search_match = None;
    }

    /// The match a search is on: the one at the cursor's row and byte, so none
    /// between matches. What marks matches without their positions, such as
    /// the questions of `:s///c`, names the current one itself.
    pub(super) fn search_match_at(&self, row: BufferRow, byte_col: usize) -> CurrentMatch {
        if self.search_match_starts.is_empty() {
            return self.current_search_match;
        }
        let found = self.search_highlights.get(&row)?;
        let holds = |&&(start, end): &&(usize, usize)| (start..end).contains(&byte_col);
        found
            .iter()
            .find(holds)
            .map(|&(start, end)| (row, start, end))
    }

    /// Search highlights intersecting the rows `win` currently shows.
    pub(super) fn window_search_highlights(&self, win: &WindowState, height: u16) -> SearchRows {
        if self.search_highlights.is_empty() {
            return BTreeMap::new();
        }
        let rows = visible_buffer_rows(win, height);
        self.search_highlights
            .range(BufferRow(rows.start)..BufferRow(rows.end))
            .map(|(&row, ranges)| (row, ranges.clone()))
            .collect()
    }

    /// Global `(current, total)` search match count at cursor `(row, byte_col)` in `O(log M)`.
    pub(super) fn window_search_match_count(
        &self,
        row: BufferRow,
        byte_col: usize,
    ) -> Option<(usize, usize)> {
        let total = self.search_match_starts.len();
        (total > 0).then(|| {
            let current = self
                .search_match_starts
                .partition_point(|&(r, start)| (r, start) <= (row, byte_col));
            (current, total)
        })
    }
}
