//! Drawing of one window (pane): text with syntax and search highlights, the gutter,
//! folds, diff filler rows, the substitute preview and diagnostics.

use ruvi_core::display_map::grapheme_display_width;
use ruvi_core::file_lines::{line_count, text_end};
use ruvi_core::visible_text::visible_grapheme;

use super::debug_draw::draw_debug_badge;
pub(super) use super::diagnostic_draw::diagnostic_fg;
use super::diagnostic_draw::{DiagnosticLayout, RowNotes, render_row_notes};
use super::gutter::{
    RightColumn, draw_right_column, git_line_bg, gutter_bg, number_fg, row_signs, stops_at,
};
use super::inlay_draw::RowHints;
use super::line_blame;
use super::list_draw::render_list;
use super::pane_ranges::RowHighlightCache;
use super::text_list::render_list_row;
use super::virtual_rows::{RowCols, VirtualView, render_diff_filler_row, render_virtual_line};
use super::word_draw::draw_word_uses;
use super::*;
use crate::ui::draw_pending_badge;

/// Finds the syntax style covering `byte` in a row's sorted, disjoint spans.
pub(super) fn syntax_style_at(
    spans: &[(usize, usize, HighlightGroup)],
    byte: usize,
    palette: &SyntaxPalette,
) -> Option<SyntaxStyle> {
    let idx = spans.partition_point(|&(_, end, _)| end <= byte);
    let &(start, end, group) = spans.get(idx)?;
    if start <= byte && byte < end {
        palette.get(group)
    } else {
        None
    }
}

/// The keyword color of a todo comment group.
pub(super) const fn todo_color(kind: TodoKind, theme: &UiTheme) -> Color {
    match kind {
        TodoKind::Fix => theme.todo_fix_fg,
        TodoKind::Todo => theme.todo_todo_fg,
        TodoKind::Hack => theme.todo_hack_fg,
        TodoKind::Warn => theme.todo_warn_fg,
        TodoKind::Perf => theme.todo_perf_fg,
        TodoKind::Note => theme.todo_note_fg,
        TodoKind::Test => theme.todo_test_fg,
    }
}

/// Layers todo-comments.nvim's highlights over the syntax style of the
/// cell at `byte`: the badge (`TodoBg`: bold `todo_keyword_fg` on the
/// keyword color), then the text (`TodoFg`: keyword color, keeping the
/// badge background, so the colon cell shows the keyword color on itself).
pub(super) fn apply_todo_style(
    todo: &TodoRow,
    byte: usize,
    theme: &UiTheme,
    (fg, bg, mods): (&mut Color, &mut Color, &mut CellModifiers),
) {
    let color = todo_color(todo.kind, theme);
    if todo.badge.is_some_and(|(s, e)| s <= byte && byte < e) {
        *fg = theme.todo_keyword_fg;
        *bg = color;
        *mods = CellModifiers::BOLD;
    }
    if todo.text.0 <= byte && byte < todo.text.1 {
        *fg = color;
    }
}

/// Draws a closed fold's line: its first line in syntax colors (others in
/// `folded_fg`), the summary in the comment color, then blanks to the edge.
pub(super) fn render_fold_row(
    grid: &mut CellGrid,
    row: u16,
    (start_col, end_col): (u16, u16),
    text: &ruvi_core::foldtext::FoldText,
    spans: &[(usize, usize, HighlightGroup)],
    bg: Color,
    theme: &UiTheme,
) {
    let comment = theme.syntax.get(HighlightGroup::Comment);
    let summary_fg = comment.and_then(|st| st.fg).unwrap_or(theme.folded_fg);
    let summary_mods = comment.map_or(CellModifiers::NONE, |st| st.modifiers);
    let head = text.head.grapheme_indices(true).map(|(byte, g)| {
        let style = syntax_style_at(spans, byte, &theme.syntax);
        let fg = style.and_then(|st| st.fg).unwrap_or(theme.folded_fg);
        (g, fg, style.map_or(CellModifiers::NONE, |st| st.modifiers))
    });
    let summary = text
        .summary
        .graphemes(true)
        .map(|g| (g, summary_fg, summary_mods));
    let mut col = start_col;
    'text: for (g, fg, mods) in head.chain(summary) {
        for piece in visible_grapheme(g).graphemes(true) {
            let width = u16::try_from(piece.width()).unwrap_or(1);
            if col + width > end_col {
                break 'text;
            }
            grid.set_cell(row, col, piece, fg, bg, None, mods);
            if width == 2 {
                grid.set_continuation(row, col + 1, fg, bg, None, mods);
            }
            col += width;
        }
    }
    for c in col..end_col {
        grid.set_cell_with_char(row, c, ' ', theme.folded_fg, bg, None, CellModifiers::NONE);
    }
}

pub(super) enum VisualBounds {
    Char {
        min_row: usize,
        max_row: usize,
        start_byte_in_min_row: usize,
        end_byte_in_max_row: usize,
    },
    Line {
        min_row: usize,
        max_row: usize,
    },
    Block {
        min_row: usize,
        max_row: usize,
        min_dcol: usize,
        max_dcol: usize,
        block_want_eol: bool,
    },
}

impl VisualBounds {
    fn from_snapshot(sel: &VisualSelectionSnapshot, rope: &ropey::Rope, tabstop: usize) -> Self {
        let len_chars = text_end(rope).0;
        let a_char = sel.anchor.0.min(len_chars);
        let c_char = sel.cursor.0.min(len_chars);
        let (start_char, end_char) = if a_char <= c_char {
            (a_char, c_char)
        } else {
            (c_char, a_char)
        };
        let min_row = rope.char_to_line(start_char);
        let max_row = rope.char_to_line(end_char);

        match sel.kind {
            VisualSelectionKind::Char => {
                let start_byte_in_min_row = rope
                    .char_to_byte(start_char)
                    .saturating_sub(rope.line_to_byte(min_row));
                let end_byte_in_max_row = rope
                    .char_to_byte(end_char)
                    .saturating_sub(rope.line_to_byte(max_row));
                Self::Char {
                    min_row,
                    max_row,
                    start_byte_in_min_row,
                    end_byte_in_max_row,
                }
            }
            VisualSelectionKind::Line => Self::Line { min_row, max_row },
            VisualSelectionKind::Block => {
                let a_row = rope.char_to_line(a_char);
                let a_byte = rope
                    .char_to_byte(a_char)
                    .saturating_sub(rope.line_to_byte(a_row));
                let a_line = line_content_str(rope.line(a_row));
                let a_dcol = display_width_prefix(a_line.as_ref(), a_byte, tabstop);

                let c_row = rope.char_to_line(c_char);
                let c_byte = rope
                    .char_to_byte(c_char)
                    .saturating_sub(rope.line_to_byte(c_row));
                let c_line = line_content_str(rope.line(c_row));
                let c_dcol = display_width_prefix(c_line.as_ref(), c_byte, tabstop);

                Self::Block {
                    min_row,
                    max_row,
                    min_dcol: a_dcol.min(c_dcol),
                    max_dcol: a_dcol.max(c_dcol),
                    block_want_eol: sel.block_want_eol,
                }
            }
        }
    }

    fn row_in_range(&self, buf_row: usize) -> bool {
        match *self {
            Self::Char {
                min_row, max_row, ..
            }
            | Self::Line { min_row, max_row }
            | Self::Block {
                min_row, max_row, ..
            } => buf_row >= min_row && buf_row <= max_row,
        }
    }

    fn is_line_mode(&self, buf_row: usize) -> bool {
        matches!(*self, Self::Line { min_row, max_row } if buf_row >= min_row && buf_row <= max_row)
    }

    fn char_byte_bounds(&self, buf_row: usize) -> Option<(usize, usize)> {
        if let Self::Char {
            min_row,
            max_row,
            start_byte_in_min_row,
            end_byte_in_max_row,
        } = *self
        {
            if buf_row < min_row || buf_row > max_row {
                return None;
            }
            let s = if buf_row == min_row {
                start_byte_in_min_row
            } else {
                0
            };
            let e = if buf_row == max_row {
                end_byte_in_max_row
            } else {
                usize::MAX
            };
            Some((s, e))
        } else {
            None
        }
    }

    fn cell_selected(
        &self,
        buf_row: usize,
        abs_byte: usize,
        byte_len: usize,
        dcol_start: usize,
        dcol_width: usize,
    ) -> bool {
        if !self.row_in_range(buf_row) {
            return false;
        }
        match *self {
            Self::Line { .. } => true,
            Self::Char { .. } => {
                if let Some((s, e)) = self.char_byte_bounds(buf_row) {
                    abs_byte.saturating_add(byte_len) > s && abs_byte <= e
                } else {
                    false
                }
            }
            Self::Block {
                min_dcol,
                max_dcol,
                block_want_eol,
                ..
            } => {
                let dcol_end = dcol_start.saturating_add(dcol_width.max(1));
                dcol_end > min_dcol && (block_want_eol || dcol_start <= max_dcol)
            }
        }
    }

    fn eol_cell_selected(&self, buf_row: usize, line_len: usize) -> bool {
        if !self.row_in_range(buf_row) {
            return false;
        }
        match *self {
            Self::Line { .. } => true,
            Self::Char { .. } => {
                if let Some((s, e)) = self.char_byte_bounds(buf_row) {
                    line_len == 0 || (e >= line_len && s <= line_len)
                } else {
                    false
                }
            }
            Self::Block { min_dcol, .. } => line_len == 0 && min_dcol == 0,
        }
    }
}

#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
pub(super) fn render_pane(
    pane: &PaneView<'_>,
    snapshot: &RenderSnapshot,
    grid: &mut CellGrid,
    theme: &UiTheme,
) -> Option<(u16, u16)> {
    let term_cols = grid.width();
    let term_rows = grid.height();
    let col_start = pane.rect.col;
    let col_end = pane.rect.col.saturating_add(pane.rect.width).min(term_cols);
    let row_start = pane.rect.row;
    let row_end = pane
        .rect
        .row
        .saturating_add(pane.rect.height)
        .min(term_rows);

    if col_start >= col_end || row_start >= row_end {
        return None;
    }

    let pane_width = col_end - col_start;
    let pane_height = row_end - row_start;
    if let Some(list) = pane.list {
        return render_list(pane, list, (pane_width, pane_height), grid, theme);
    }
    let own_statusline =
        pane.statusline_below.is_none() && pane.rect.height >= 2 && pane_height >= 2;
    let has_statusline = own_statusline || pane.statusline_below.is_some();
    let text_rows = if own_statusline {
        pane_height - 1
    } else {
        pane_height
    };

    let lines = line_count(pane.rope);
    let gutter = gutter_width(lines, pane.options).min(pane_width.saturating_sub(1));
    let text_cols = pane_width.saturating_sub(gutter).max(1);
    let text_start_col = col_start + gutter;

    let (want_sign, _, want_fold) = gutter_parts(lines, pane.options);
    let sign_cols = want_sign.min(gutter);
    let fold_cols = want_fold.min(gutter - sign_cols);
    let num_cols: u16 = gutter.saturating_sub(fold_cols + sign_cols);

    let tab_chars = TabListGlyphs::from_options(pane.options);
    let trail_char = sanitize_char(pane.options.listchars.trail).unwrap_or(' ');
    let nbsp_char = sanitize_char(pane.options.listchars.nbsp).unwrap_or(' ');
    let tabstop = usize::from(pane.options.tabstop.max(1));

    let left_col = if pane.options.wrap {
        0usize
    } else {
        pane.left_col.0
    };
    let text_cols_usize = usize::from(text_cols);
    let right_col = left_col.saturating_add(text_cols_usize);

    let visual_bounds = if pane.active {
        snapshot
            .visual_selection
            .as_ref()
            .map(|sel| VisualBounds::from_snapshot(sel, pane.rope, tabstop))
    } else {
        None
    };

    let mut vrow_idx = pane.top_visual_row.0;
    let mut screen_offset: u16 = 0;
    let mut filler_checked_row: Option<BufferRow> = None;
    let mut pending_fillers: u16 = 0;
    let mut eof_fillers_remaining: u16 = pane.between.filler_eof;
    let mut pending_virtual: &[VirtualLine] = &[];
    let mut eof_virtual = pane
        .between
        .virtual_before(BufferRow(line_count(pane.rope)));
    let row_cols = RowCols {
        start: col_start,
        text: text_start_col,
        end: col_end,
    };
    let virtual_view = VirtualView::of(pane.options, left_col);
    let mut cursor_rendered_row: Option<u16> = None;
    let mut highlight_cache = RowHighlightCache::default();
    let mut wrap_prefix: Option<(BufferRow, usize, usize)> = None;
    let mut cached_line: Option<(BufferRow, Cow<'_, str>)> = None;

    while screen_offset < text_rows {
        let abs_row = row_start + screen_offset;
        let Some(entry) = pane.display_map.visual_row(VisualRow(vrow_idx)) else {
            if eof_fillers_remaining > 0 {
                render_diff_filler_row(grid, abs_row, row_cols, theme);
                eof_fillers_remaining -= 1;
                screen_offset += 1;
                continue;
            }
            if let Some((line, rest)) = eof_virtual.split_first() {
                render_virtual_line(grid, abs_row, row_cols, line, virtual_view, theme);
                eof_virtual = rest;
                screen_offset += 1;
                continue;
            }
            // Post-EOF tilde row
            if text_start_col < col_end {
                grid.set_cell_with_char(
                    abs_row,
                    text_start_col,
                    '~',
                    theme.tilde_fg,
                    theme.bg,
                    None,
                    CellModifiers::NONE,
                );
            }
            screen_offset += 1;
            continue;
        };

        if !entry.is_continuation && filler_checked_row != Some(entry.buffer_row) {
            filler_checked_row = Some(entry.buffer_row);
            pending_fillers = pane.between.fillers_before(entry.buffer_row);
            pending_virtual = pane.between.virtual_before(entry.buffer_row);
        }

        if pending_fillers > 0 {
            render_diff_filler_row(grid, abs_row, row_cols, theme);
            pending_fillers -= 1;
            screen_offset += 1;
            continue;
        }
        if let Some((line, rest)) = pending_virtual.split_first() {
            render_virtual_line(grid, abs_row, row_cols, line, virtual_view, theme);
            pending_virtual = rest;
            screen_offset += 1;
            continue;
        }

        if vrow_idx == pane.cursor.2.row.0 {
            cursor_rendered_row = Some(abs_row);
        }

        let is_cursorline =
            pane.active && pane.options.cursorline && vrow_idx == pane.cursor.2.row.0;
        let is_stop = stops_at(pane, entry.buffer_row);
        let row_bg = if is_stop {
            theme.debug.stopped_bg
        } else if is_cursorline {
            theme.cursorline_bg
        } else {
            theme.bg
        };

        let diff_row_kind = pane
            .diff_highlights
            .and_then(|m| m.get(&entry.buffer_row))
            .copied();
        let diff_row_bg = diff_row_kind.and_then(|kind| match kind {
            DiffRowKind::Equal => None,
            DiffRowKind::Added => Some(theme.diff.add_bg),
            DiffRowKind::Deleted => Some(theme.diff.delete_bg),
            DiffRowKind::Filler => Some(theme.diff.filler_bg),
            DiffRowKind::Modified => Some(theme.diff.change_bg),
        });
        let diff_row_bg = diff_row_bg
            .or_else(|| git_line_bg(pane, entry.buffer_row, theme))
            .filter(|_| !is_stop);

        if is_cursorline || is_stop {
            for c in col_start..col_end {
                grid.set_cell_with_char(
                    abs_row,
                    c,
                    ' ',
                    theme.fg,
                    row_bg,
                    None,
                    CellModifiers::NONE,
                );
            }
        }

        if let Some(dbg) = diff_row_bg {
            for c in text_start_col..col_end {
                grid.set_cell_with_char(abs_row, c, ' ', theme.fg, dbg, None, CellModifiers::NONE);
            }
        }

        let cells = col_start..text_start_col;
        let back = gutter_bg(
            grid,
            pane,
            theme,
            (entry.buffer_row, abs_row),
            cells,
            row_bg,
        );

        // Render gutter like snacks.nvim's statuscolumn: signs/marks, line number, fold marker
        if sign_cols > 0 {
            let mut signs = row_signs(pane, entry.buffer_row, theme)
                .into_iter()
                .flatten()
                .filter(|_| !entry.is_continuation);
            for c in col_start..(col_start + sign_cols) {
                let (ch, fg) = signs.next().unwrap_or((' ', theme.sign_fg));
                grid.set_cell_with_char(abs_row, c, ch, fg, back, None, CellModifiers::NONE);
            }
        }
        if num_cols > 0 && !entry.is_continuation {
            let line_num =
                compute_display_line_number(entry.buffer_row.0, pane.cursor.0.0, pane.options);
            write_gutter_number(
                grid,
                abs_row,
                col_start + sign_cols,
                num_cols,
                line_num,
                number_fg(pane, entry.buffer_row, theme),
                back,
            );
        }
        let right = RightColumn {
            row: entry.buffer_row,
            continuation: entry.is_continuation,
            screen_row: abs_row,
            col_start,
            bg: back,
        };
        draw_right_column(grid, pane, theme, &right, (sign_cols, num_cols, fold_cols));

        if !entry.is_continuation
            && col_start < text_start_col
            && let Some(marker) = diff_row_kind.and_then(diff_gutter_marker)
        {
            let marker_col = text_start_col - 1;
            let occupied = grid
                .get(abs_row, marker_col)
                .is_some_and(|cell| grid.resolve_grapheme(&cell.grapheme) != " ");
            if !occupied {
                grid.set_cell_with_char(
                    abs_row,
                    marker_col,
                    marker,
                    theme.fg,
                    row_bg,
                    None,
                    CellModifiers::NONE,
                );
            }
        }

        let base_text_bg = diff_row_bg.unwrap_or(row_bg);
        let mut row_seg_dcol: Option<usize> = None;
        let hints = RowHints::new(pane, entry);

        if entry.fold_end.is_some() {
            let empty = ruvi_core::foldtext::FoldText::default();
            let text = pane
                .display_map
                .folds()
                .iter()
                .find(|f| f.start_row == entry.buffer_row)
                .map_or(&empty, |f| &f.text);
            let spans = pane
                .syntax_highlights
                .and_then(|m| m.get(&entry.buffer_row))
                .map_or(&[][..], Vec::as_slice);
            let bg = if theme.folded_bg == Color::Reset {
                row_bg
            } else {
                theme.folded_bg
            };
            render_fold_row(
                grid,
                abs_row,
                (text_start_col, col_end),
                text,
                spans,
                bg,
                theme,
            );
        } else if entry.buffer_row.0 < line_count(pane.rope) {
            // Render text content
            if cached_line
                .as_ref()
                .is_none_or(|(row, _)| *row != entry.buffer_row)
            {
                cached_line = Some((
                    entry.buffer_row,
                    line_content_str(pane.rope.line(entry.buffer_row.0)),
                ));
            }
            let line = cached_line.as_ref().map_or("", |(_, s)| s.as_ref());

            let seg_start = entry.byte_range.start.min(line.len());
            let seg_end = entry.byte_range.end.min(line.len());
            if seg_start <= seg_end
                && line.is_char_boundary(seg_start)
                && line.is_char_boundary(seg_end)
            {
                let inline_ranges = pane
                    .diff_inline
                    .and_then(|m| m.get(&entry.buffer_row))
                    .map_or(&[][..], Vec::as_slice);
                let search_ranges = pane
                    .search_highlights
                    .and_then(|m| m.get(&entry.buffer_row))
                    .map_or(&[][..], Vec::as_slice);
                let yank_ranges = pane
                    .yank_highlights
                    .and_then(|m| m.get(&entry.buffer_row))
                    .map_or(&[][..], Vec::as_slice);
                let cur_search_range = pane
                    .current_search_match
                    .and_then(|(r, s, e)| (r == entry.buffer_row).then_some((s, e)));
                let syntax_spans = pane
                    .syntax_highlights
                    .and_then(|m| m.get(&entry.buffer_row))
                    .map_or(&[][..], Vec::as_slice);
                let todo_row = pane.todo_comments.and_then(|m| m.get(&entry.buffer_row));

                let trailing_space_start = if pane.options.list {
                    line.len() - line.bytes().rev().take_while(|&b| b == b' ').count()
                } else {
                    usize::MAX
                };

                let mut vis_col = 0usize;
                let line_mode_row = visual_bounds
                    .as_ref()
                    .is_some_and(|vb| vb.is_line_mode(entry.buffer_row.0));
                let (breakindent_bg, breakindent_mods) = if line_mode_row {
                    (theme.visual_bg, CellModifiers::MARKED)
                } else {
                    (base_text_bg, CellModifiers::NONE)
                };

                // Breakindent spaces
                for _ in 0..entry.breakindent_cols {
                    if vis_col >= right_col {
                        vis_col = entry.breakindent_cols;
                        break;
                    }
                    if vis_col >= left_col {
                        let sc = text_start_col + u16::try_from(vis_col - left_col).unwrap_or(0);
                        grid.set_cell_with_char(
                            abs_row,
                            sc,
                            ' ',
                            theme.fg,
                            breakindent_bg,
                            None,
                            breakindent_mods,
                        );
                    }
                    vis_col += 1;
                }

                let seg_dcol = match wrap_prefix {
                    _ if seg_start == 0 => 0,
                    Some((prev_row, prev_byte, prev_dcol))
                        if prev_row == entry.buffer_row
                            && prev_byte <= seg_start
                            && line.is_char_boundary(prev_byte) =>
                    {
                        display_width_advance(line, prev_byte, prev_dcol, seg_start, tabstop)
                    }
                    _ => display_width_prefix(line, seg_start, tabstop),
                };
                row_seg_dcol = Some(seg_dcol);
                let mut logical_col = seg_dcol;
                let mut consumed_byte = seg_start;
                let segment = &line[seg_start..seg_end];

                highlight_cache.prepare(
                    entry.buffer_row,
                    line,
                    inline_ranges,
                    search_ranges,
                    yank_ranges,
                    cur_search_range,
                );
                let (mut inline_cur, mut search_cur, mut yank_cur, cur_search) =
                    highlight_cache.cursors(seg_start);

                for (rel_byte, g) in segment.grapheme_indices(true) {
                    if vis_col >= right_col {
                        break;
                    }
                    let abs_byte = seg_start + rel_byte;
                    let g_end = abs_byte.saturating_add(g.len());
                    let cols = (left_col, right_col, text_start_col);
                    vis_col = hints.draw(grid, abs_row, cols, abs_byte..g_end, vis_col, theme);

                    if g == "\t" {
                        let tab_w = tabstop - (logical_col % tabstop);
                        if vis_col + tab_w <= left_col {
                            vis_col += tab_w;
                            logical_col += tab_w;
                            consumed_byte = g_end;
                            continue;
                        }
                        let is_inline = inline_cur.contains(abs_byte, g.len());
                        let is_search = search_cur.contains(abs_byte, g.len());
                        let is_yank = yank_cur.contains(abs_byte, g.len());
                        let is_cur_search =
                            cur_search.is_some_and(|(s, e)| g_end > s && abs_byte < e);
                        let base_fg = if pane.options.list {
                            theme.whitespace_fg
                        } else {
                            theme.fg
                        };
                        for step in 0..tab_w {
                            if vis_col >= left_col && vis_col < right_col {
                                let step_dcol = logical_col + step;
                                let is_vis = visual_bounds.as_ref().is_some_and(|vb| {
                                    vb.cell_selected(
                                        entry.buffer_row.0,
                                        abs_byte,
                                        g.len(),
                                        step_dcol,
                                        1,
                                    )
                                });
                                let (cell_fg, cell_bg, hl_mods) = resolve_highlight_colors(
                                    is_vis,
                                    is_yank,
                                    is_cur_search,
                                    is_search,
                                    is_inline,
                                    base_fg,
                                    base_text_bg,
                                    theme,
                                );
                                let sc =
                                    text_start_col + u16::try_from(vis_col - left_col).unwrap_or(0);
                                let ch = if pane.options.list {
                                    if step == 0 {
                                        tab_chars.first
                                    } else {
                                        tab_chars.rest
                                    }
                                } else {
                                    ' '
                                };
                                grid.set_cell_with_char(
                                    abs_row, sc, ch, cell_fg, cell_bg, None, hl_mods,
                                );
                            }
                            vis_col += 1;
                        }
                        logical_col += tab_w;
                        consumed_byte = g_end;
                        continue;
                    }

                    if pane.options.list && g == "\u{00A0}" {
                        if vis_col < left_col {
                            vis_col += 1;
                            logical_col += 1;
                            consumed_byte = g_end;
                            continue;
                        }
                        let is_inline = inline_cur.contains(abs_byte, g.len());
                        let is_search = search_cur.contains(abs_byte, g.len());
                        let is_yank = yank_cur.contains(abs_byte, g.len());
                        let is_cur_search =
                            cur_search.is_some_and(|(s, e)| g_end > s && abs_byte < e);
                        let is_vis = visual_bounds.as_ref().is_some_and(|vb| {
                            vb.cell_selected(entry.buffer_row.0, abs_byte, g.len(), logical_col, 1)
                        });
                        let (cell_fg, cell_bg, hl_mods) = resolve_highlight_colors(
                            is_vis,
                            is_yank,
                            is_cur_search,
                            is_search,
                            is_inline,
                            theme.whitespace_fg,
                            base_text_bg,
                            theme,
                        );
                        let sc = text_start_col + u16::try_from(vis_col - left_col).unwrap_or(0);
                        grid.set_cell_with_char(
                            abs_row, sc, nbsp_char, cell_fg, cell_bg, None, hl_mods,
                        );
                        vis_col += 1;
                        logical_col += 1;
                        consumed_byte = g_end;
                        continue;
                    }

                    if pane.options.list && g == " " && abs_byte >= trailing_space_start {
                        if vis_col < left_col {
                            vis_col += 1;
                            logical_col += 1;
                            consumed_byte = g_end;
                            continue;
                        }
                        let is_inline = inline_cur.contains(abs_byte, g.len());
                        let is_search = search_cur.contains(abs_byte, g.len());
                        let is_yank = yank_cur.contains(abs_byte, g.len());
                        let is_cur_search =
                            cur_search.is_some_and(|(s, e)| g_end > s && abs_byte < e);
                        let is_vis = visual_bounds.as_ref().is_some_and(|vb| {
                            vb.cell_selected(entry.buffer_row.0, abs_byte, g.len(), logical_col, 1)
                        });
                        let (cell_fg, cell_bg, hl_mods) = resolve_highlight_colors(
                            is_vis,
                            is_yank,
                            is_cur_search,
                            is_search,
                            is_inline,
                            theme.whitespace_fg,
                            base_text_bg,
                            theme,
                        );
                        let sc = text_start_col + u16::try_from(vis_col - left_col).unwrap_or(0);
                        grid.set_cell_with_char(
                            abs_row, sc, trail_char, cell_fg, cell_bg, None, hl_mods,
                        );
                        vis_col += 1;
                        logical_col += 1;
                        consumed_byte = g_end;
                        continue;
                    }

                    let shown = visible_grapheme(g);
                    let gw = UnicodeWidthStr::width(shown.as_ref());
                    if gw > 0 && vis_col + gw <= left_col {
                        vis_col += gw;
                        logical_col += gw;
                        consumed_byte = g_end;
                        continue;
                    }

                    let is_inline = inline_cur.contains(abs_byte, g.len());
                    let is_search = search_cur.contains(abs_byte, g.len());
                    let is_yank = yank_cur.contains(abs_byte, g.len());
                    let is_cur_search = cur_search.is_some_and(|(s, e)| g_end > s && abs_byte < e);
                    let is_code = matches!(shown, Cow::Owned(_));

                    let is_vis = visual_bounds.as_ref().is_some_and(|vb| {
                        vb.cell_selected(entry.buffer_row.0, abs_byte, g.len(), logical_col, gw)
                    });
                    let syntax = syntax_style_at(syntax_spans, abs_byte, &theme.syntax);
                    let mut text_fg = syntax.and_then(|st| st.fg).unwrap_or(theme.fg);
                    let mut text_mods = syntax.map_or(CellModifiers::NONE, |st| st.modifiers);
                    let mut text_bg = base_text_bg;
                    if let Some(todo) = todo_row {
                        apply_todo_style(
                            todo,
                            abs_byte,
                            theme,
                            (&mut text_fg, &mut text_bg, &mut text_mods),
                        );
                    }
                    if is_code {
                        (text_fg, text_bg) = invisible_colors(theme);
                        text_mods = CellModifiers::NONE;
                    }
                    let (cell_fg, cell_bg, hl_mods) = resolve_highlight_colors(
                        is_vis,
                        is_yank,
                        is_cur_search,
                        is_search,
                        is_inline && !is_code,
                        text_fg,
                        text_bg,
                        theme,
                    );
                    let cell_mods = text_mods | hl_mods;

                    for piece in shown.graphemes(true) {
                        let piece_w = UnicodeWidthStr::width(piece);
                        if piece_w == 1 {
                            if vis_col >= left_col && vis_col < right_col {
                                let sc =
                                    text_start_col + u16::try_from(vis_col - left_col).unwrap_or(0);
                                grid.set_cell(
                                    abs_row, sc, piece, cell_fg, cell_bg, None, cell_mods,
                                );
                            }
                        } else {
                            // Wide (2-column) grapheme
                            if vis_col + 1 == left_col {
                                grid.set_cell_with_char(
                                    abs_row,
                                    text_start_col,
                                    ' ',
                                    cell_fg,
                                    cell_bg,
                                    None,
                                    hl_mods,
                                );
                            } else if vis_col >= left_col && vis_col < right_col {
                                let rel_col = vis_col - left_col;
                                let sc = text_start_col + u16::try_from(rel_col).unwrap_or(0);
                                if rel_col + 1 < text_cols_usize && sc + 1 < col_end {
                                    grid.set_cell(
                                        abs_row, sc, piece, cell_fg, cell_bg, None, cell_mods,
                                    );
                                    grid.set_continuation(
                                        abs_row,
                                        sc + 1,
                                        cell_fg,
                                        cell_bg,
                                        None,
                                        cell_mods,
                                    );
                                } else if text_cols_usize == 1 {
                                    grid.set_cell(
                                        abs_row, sc, piece, cell_fg, cell_bg, None, cell_mods,
                                    );
                                } else {
                                    grid.set_cell_with_char(
                                        abs_row, sc, ' ', cell_fg, cell_bg, None, hl_mods,
                                    );
                                }
                            }
                        }

                        vis_col += piece_w;
                    }
                    logical_col += gw;
                    consumed_byte = g_end;
                }
                wrap_prefix = Some((entry.buffer_row, consumed_byte, logical_col));

                // Highlight EOL / empty-line cell when covered by Visual selection
                if seg_end == line.len()
                    && let Some(ref vb) = visual_bounds
                    && vb.eol_cell_selected(entry.buffer_row.0, line.len())
                    && vis_col >= left_col
                    && vis_col < right_col
                {
                    let sc = text_start_col + u16::try_from(vis_col - left_col).unwrap_or(0);
                    grid.set_cell_with_char(
                        abs_row,
                        sc,
                        ' ',
                        theme.fg,
                        theme.visual_bg,
                        None,
                        CellModifiers::MARKED,
                    );
                    vis_col += 1;
                }
                if seg_end == line.len() {
                    let cols = (left_col, right_col, text_start_col);
                    hints.draw(grid, abs_row, cols, seg_end..seg_end + 1, vis_col, theme);
                }
            }
        }

        // Indent guides (indent-blankline.nvim): an overlay from display
        // column 0 that keeps each cell's background. Wrapped rows repeat it
        // over their breakindent, like `virt_text_repeat_linebreak`.
        if let Some(guide) = pane.indent_guides.and_then(|m| m.get(&entry.buffer_row)) {
            // Scope start / end lines: their text is underlined in the scope color.
            if entry.fold_end.is_none()
                && !guide.underlines.is_empty()
                && entry.buffer_row.0 < line_count(pane.rope)
            {
                let line = cached_line.as_ref().map_or("", |(_, s)| s.as_ref());
                let seg_start = entry.byte_range.start.min(line.len());
                let seg_end = entry.byte_range.end.min(line.len());
                let seg_dcol =
                    row_seg_dcol.unwrap_or_else(|| display_width_prefix(line, seg_start, tabstop));
                for &(from, to) in &guide.underlines {
                    let (from, to) = (from.max(seg_start), to.min(seg_end));
                    if from >= to || !line.is_char_boundary(from) || !line.is_char_boundary(to) {
                        continue;
                    }
                    let d0_abs = display_width_advance(line, seg_start, seg_dcol, from, tabstop);
                    let d1_abs = display_width_advance(line, from, d0_abs, to, tabstop);
                    let d0 = d0_abs - seg_dcol;
                    let d1 = d1_abs - seg_dcol;
                    for d in d0..d1 {
                        let vcol = entry.breakindent_cols + d + hints.width_before(from + 1);
                        if vcol < left_col || vcol - left_col >= text_cols_usize {
                            continue;
                        }
                        let sc = text_start_col + u16::try_from(vcol - left_col).unwrap_or(0);
                        underline_cell(grid, abs_row, sc, theme.indent_scope_fg);
                    }
                }
            }
            let guide_cells = &guide.cells;
            let limit = if entry.is_continuation {
                entry.breakindent_cols.min(guide_cells.len())
            } else {
                guide_cells.len()
            };
            let shift = if entry.is_continuation { 0 } else { left_col };
            for (dcol, cell) in guide_cells.iter().enumerate().take(limit).skip(shift) {
                let rel = dcol - shift;
                if rel >= text_cols_usize {
                    break;
                }
                let sc = text_start_col + u16::try_from(rel).unwrap_or(0);
                let Some(existing) = grid.get(abs_row, sc) else {
                    continue;
                };
                let (bg, mut mods, mut ul) =
                    (existing.bg, existing.modifiers, existing.underline_color);
                let fg = match cell.color {
                    GuideColor::Indent => theme.indent_guide_fg,
                    GuideColor::Scope => theme.indent_scope_fg,
                    GuideColor::Whitespace => theme.whitespace_fg,
                };
                if cell.underline {
                    mods |= CellModifiers::UNDERLINE;
                    ul = Some(theme.indent_scope_fg);
                }
                grid.set_cell_with_char(abs_row, sc, cell.ch, fg, bg, ul, mods);
            }
        }

        let notes = RowNotes {
            blocks: pane.options.diagnostic_blocks,
            diagnostics: pane.diagnostics.and_then(|m| m.get(&entry.buffer_row)),
            values: pane
                .stop
                .and_then(|stop| stop.values.get(&entry.buffer_row))
                .map_or(&[], Vec::as_slice),
        };
        let has_notes = notes.diagnostics.is_some() || !notes.values.is_empty();
        let uses = pane.word_uses.and_then(|m| m.get(&entry.buffer_row));
        if (has_notes || uses.is_some())
            && entry.fold_end.is_none()
            && entry.buffer_row.0 < line_count(pane.rope)
        {
            let line = cached_line.as_ref().map_or("", |(_, s)| s.as_ref());
            let seg_dcol = row_seg_dcol.unwrap_or_else(|| {
                display_width_prefix(line, entry.byte_range.start.min(line.len()), tabstop)
            });
            let layout = DiagnosticLayout {
                text_start_col,
                col_end,
                left_col,
                text_cols: text_cols_usize,
                tabstop,
                seg_dcol,
                hints: &hints,
            };
            if let Some(uses) = uses {
                let colors = (base_text_bg, theme.word_bg);
                draw_word_uses(grid, abs_row, entry, (line, uses), layout, colors);
            }
            if has_notes {
                render_row_notes(grid, abs_row, entry, &notes, line, layout, theme);
            }
        }
        if let Some((row, message)) = pane.line_blame
            && *row == entry.buffer_row
            && entry.fold_end.is_none()
            && entry.buffer_row.0 < pane.rope.len_lines()
            && entry.byte_range.end >= line_end_byte(pane.rope, entry.buffer_row.0)
        {
            let room = line_blame::Room {
                row: abs_row,
                start: text_start_col,
                end: col_end,
            };
            line_blame::render(grid, room, message, theme);
        }

        if let Some(row) = pane.between.list_row(entry.buffer_row) {
            render_list_row(grid, abs_row, row_cols, row, entry.is_continuation, theme);
        }

        vrow_idx += 1;
        screen_offset += 1;
    }

    if has_statusline {
        let mut status_row = pane.statusline_below.unwrap_or(row_start + pane_height - 1);
        // Under a panel it is the screen's statusline, whatever has the focus.
        let shown_active = pane.active || pane.statusline_below.is_some();
        let pending = if shown_active {
            snapshot.statusline.pending
        } else {
            0
        };
        // Beside a panel, a single window's statusline still spans the screen.
        let alone =
            snapshot.side_panel && (snapshot.windows.len() == 1 || pane.statusline_below.is_some());
        let mut span = (if alone { 0 } else { col_start }, col_end);
        if let Some((_, areas)) = &snapshot.debug
            && let Some(area) = areas.statusline
        {
            (status_row, span) = (area.row, (area.col, area.col + area.width));
        }
        span.1 = draw_pending_badge(pending, grid, status_row, span, theme);
        if shown_active && snapshot.debug.is_some() {
            span.1 = draw_debug_badge(grid, status_row, span, theme);
        }
        let footer = PaneView {
            active: shown_active,
            ..*pane
        };
        let _ = render_statusline(&footer, snapshot, grid, status_row, span.0, span.1, theme);
    }

    if pane.active
        && let Some(sr) = cursor_rendered_row
    {
        let vis_col = pane.cursor.2.col.0;
        if vis_col >= left_col {
            let mut rel_col = vis_col - left_col;
            if pane.options.wrap && rel_col >= text_cols_usize {
                rel_col = text_cols_usize.saturating_sub(1);
            }
            if rel_col < text_cols_usize {
                let sc = text_start_col + u16::try_from(rel_col).unwrap_or(0);
                if sc < col_end {
                    return Some((sr, sc));
                }
            }
        }
    }

    None
}

/// Textual gutter marker for a diff row so diff states do not rely on color alone.
const fn diff_gutter_marker(kind: DiffRowKind) -> Option<char> {
    match kind {
        DiffRowKind::Equal | DiffRowKind::Filler => None,
        DiffRowKind::Added => Some('+'),
        DiffRowKind::Deleted => Some('-'),
        DiffRowKind::Modified => Some('~'),
    }
}

#[expect(
    clippy::fn_params_excessive_bools,
    clippy::too_many_arguments,
    reason = "priority cascade over independent per-cell highlight flags"
)]
pub(super) fn resolve_highlight_colors(
    is_vis: bool,
    is_yank: bool,
    is_cur_search: bool,
    is_search: bool,
    is_inline_diff: bool,
    base_fg: Color,
    base_bg: Color,
    theme: &UiTheme,
) -> (Color, Color, CellModifiers) {
    if is_vis {
        (base_fg, theme.visual_bg, CellModifiers::MARKED)
    } else if is_yank {
        (theme.yank_fg, theme.yank_bg, CellModifiers::MARKED)
    } else if is_cur_search {
        (
            theme.cursearch_fg,
            theme.cursearch_bg,
            CellModifiers::MARKED | CellModifiers::MARKED_SUBTLE,
        )
    } else if is_search {
        (
            theme.search_fg,
            theme.search_bg,
            CellModifiers::MARKED_SUBTLE,
        )
    } else if is_inline_diff {
        (base_fg, theme.diff.text_bg, CellModifiers::UNDERLINE)
    } else {
        (base_fg, base_bg, CellModifiers::NONE)
    }
}

/// Text and background of an invisible character's code.
pub(crate) const fn invisible_colors(theme: &UiTheme) -> (Color, Color) {
    (theme.diagnostic_error_fg, theme.diagnostic_error_bg)
}

pub(super) struct TabListGlyphs {
    first: char,
    rest: char,
}

impl TabListGlyphs {
    fn from_options(options: &WindowOptions) -> Self {
        let mut chars = options.listchars.tab.chars().filter_map(sanitize_char);
        let first = chars.next().unwrap_or(' ');
        let rest = chars.next().unwrap_or(' ');
        Self { first, rest }
    }
}

pub(super) fn compute_display_line_number(
    buffer_row: usize,
    cursor_row: usize,
    options: &WindowOptions,
) -> usize {
    if options.relativenumber {
        if buffer_row == cursor_row {
            if options.number { buffer_row + 1 } else { 0 }
        } else {
            buffer_row.abs_diff(cursor_row)
        }
    } else {
        buffer_row + 1
    }
}

pub(super) fn write_gutter_number(
    grid: &mut CellGrid,
    row: u16,
    start_col: u16,
    num_cols: u16,
    value: usize,
    fg: Color,
    bg: Color,
) {
    let digit_cols = usize::from(num_cols.saturating_sub(1));
    let mut digits = [b' '; 24];
    let len = format_usize_to_buf(&mut digits, value);

    for i in 0..digit_cols {
        let ch = if i + len >= digit_cols {
            char::from(digits[i + len - digit_cols])
        } else {
            ' '
        };
        let col = start_col + u16::try_from(i).unwrap_or(0);
        grid.set_cell_with_char(row, col, ch, fg, bg, None, CellModifiers::NONE);
    }

    if num_cols > 0 {
        let sep_col = start_col + num_cols - 1;
        grid.set_cell_with_char(row, sep_col, ' ', fg, bg, None, CellModifiers::NONE);
    }
}

pub(super) fn line_content_str(slice: RopeSlice<'_>) -> Cow<'_, str> {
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

pub(super) fn trim_line_ending(s: &str) -> &str {
    let s = s.strip_suffix('\n').unwrap_or(s);
    s.strip_suffix('\r').unwrap_or(s)
}

/// The length in bytes of line `row` without its line break.
fn line_end_byte(rope: &ropey::Rope, row: usize) -> usize {
    let line = rope.line(row);
    let breaks = line.chars_at(line.len_chars()).reversed();
    let breaks = breaks.take_while(|&c| c == '\n' || c == '\r').count();
    line.len_bytes() - breaks
}

/// Gives the cell an undercurl in `color`, keeping its text and colors.
pub(super) fn curl_cell(grid: &mut CellGrid, row: u16, col: u16, color: Color) {
    let Some(cell) = grid.get(row, col).cloned() else {
        return;
    };
    let mods = cell.modifiers | CellModifiers::UNDERCURL;
    if cell.is_continuation {
        grid.set_continuation(row, col, cell.fg, cell.bg, Some(color), mods);
    } else {
        let text = grid.resolve_grapheme(&cell.grapheme).to_owned();
        grid.set_cell(row, col, &text, cell.fg, cell.bg, Some(color), mods);
    }
}

/// Adds an underline in `color` to the cell at (`row`, `col`), keeping the rest.
pub(super) fn underline_cell(grid: &mut CellGrid, row: u16, col: u16, color: Color) {
    let Some(cell) = grid.get(row, col).cloned() else {
        return;
    };
    let mods = cell.modifiers | CellModifiers::UNDERLINE;
    if cell.is_continuation {
        grid.set_continuation(row, col, cell.fg, cell.bg, Some(color), mods);
    } else {
        let text = grid.resolve_grapheme(&cell.grapheme).to_owned();
        grid.set_cell(row, col, &text, cell.fg, cell.bg, Some(color), mods);
    }
}

pub(super) fn display_width_advance(
    line: &str,
    byte_start: usize,
    start_col: usize,
    byte_end: usize,
    tabstop: usize,
) -> usize {
    let clamped_start = byte_start.min(line.len());
    let clamped_end = byte_end.min(line.len());
    if clamped_end <= clamped_start
        || !line.is_char_boundary(clamped_start)
        || !line.is_char_boundary(clamped_end)
    {
        return start_col;
    }
    let mut col = start_col;
    for g in line[clamped_start..clamped_end].graphemes(true) {
        col += grapheme_display_width(g, col, tabstop);
    }
    col
}

pub(super) fn display_width_prefix(line: &str, byte_end: usize, tabstop: usize) -> usize {
    display_width_advance(line, 0, 0, byte_end, tabstop)
}
