//! Theme-only TUI renderer for [`ruvi_core::review::ReviewSnapshot`].
//!
//! Renders both [`ReviewLayout::SideBySide`] and [`ReviewLayout::Inline`] views
//! into a [`CellGrid`] using exclusively [`UiTheme`] colors (Rule 4).

use ruvi_core::diff::{DiffRowKind, diff_inline_bytes};
use ruvi_core::layout::Rect;
use ruvi_core::review::{HunkDecision, ReviewLayout, ReviewRow, ReviewSnapshot, RowHunkInfo};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::render::{UiTheme, draw_rounded_box};
use crate::ui::sanitize::sanitize_text;

const BORDER_CELLS: u16 = 2;
const MIN_BOX_WIDTH: u16 = 24;
const MIN_BOX_HEIGHT: u16 = 7;
const RESERVED_BOTTOM_ROWS: u16 = 2;
const FRAME_MARGIN_COLS: u16 = 2;
const FRAME_MARGIN_ROWS: u16 = 1;
const MIN_MARGIN_WIDTH: u16 = 40;
const MIN_MARGIN_HEIGHT: u16 = 12;
const LINE_NO_WIDTH: usize = 4;
const SEPARATOR_WIDTH: u16 = 1;
const HEADER_ROWS_BASE: u16 = 2;
const FOOTER_ROWS: u16 = 1;

const MARKER_ACCEPTED: &str = "[✓]";
const MARKER_REJECTED: &str = "[✗]";
const MARKER_PENDING: &str = "[ ]";
const MARKER_BLANK: &str = "   ";
const ACTIVE_GLYPH: &str = "▸";
const INACTIVE_GLYPH: &str = " ";
const TAB_SEPARATOR: &str = " │ ";
const PANE_DIVIDER: char = '│';
const HORIZONTAL_RULE: char = '─';
const FILLER_GLYPH: char = '~';
const NOTE_PREFIX: &str = " ℹ ";
const ELLIPSIS: &str = "…";

const FOOTER_HINTS: &[(&str, &str)] = &[
    ("]c/[c", " hunk  "),
    ("a/r", " accept/reject  "),
    ("A/R", " file  "),
    ("v", " layout  "),
    ("Enter", " apply  "),
    ("q", " cancel"),
];

/// Screen geometry returned by [`render_review`] for mouse hit-testing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReviewRenderMetrics {
    pub outer: Rect,
    pub tab_row: u16,
    pub body_top: u16,
    pub body_rows: u16,
    pub scroll_row: usize,
}

impl ReviewRenderMetrics {
    #[must_use]
    pub fn row_to_visual_index(&self, screen_row: u16) -> Option<usize> {
        let end = self.body_top.saturating_add(self.body_rows);
        (screen_row >= self.body_top && screen_row < end)
            .then(|| self.scroll_row + usize::from(screen_row - self.body_top))
    }
}

/// Renders `snapshot` inside an inset frame covering most of `grid`.
pub fn render_review(
    snapshot: &ReviewSnapshot,
    grid: &mut CellGrid,
    theme: &UiTheme,
) -> Option<ReviewRenderMetrics> {
    let (cols, avail) = (
        grid.width(),
        grid.height().saturating_sub(RESERVED_BOTTOM_ROWS),
    );
    if cols < MIN_BOX_WIDTH || avail < MIN_BOX_HEIGHT {
        return None;
    }
    let (mx, my) = if cols >= MIN_MARGIN_WIDTH && avail >= MIN_MARGIN_HEIGHT {
        (FRAME_MARGIN_COLS, FRAME_MARGIN_ROWS)
    } else {
        (0, 0)
    };
    let rect = Rect {
        row: my,
        col: mx,
        width: cols - mx * 2,
        height: avail - my * 2,
    };
    render_review_in_rect(snapshot, rect, grid, theme)
}

/// Renders `snapshot` inside an explicit screen rectangle `rect`.
pub fn render_review_in_rect(
    snapshot: &ReviewSnapshot,
    rect: Rect,
    grid: &mut CellGrid,
    theme: &UiTheme,
) -> Option<ReviewRenderMetrics> {
    if rect.width < MIN_BOX_WIDTH || rect.height < MIN_BOX_HEIGHT {
        return None;
    }
    let tag = match snapshot.layout {
        ReviewLayout::SideBySide => "side-by-side",
        ReviewLayout::Inline => "inline",
    };
    let total = snapshot.hunk_spans.len();
    let pos = if total == 0 {
        "0/0".to_owned()
    } else {
        format!("{}/{total}", snapshot.active_hunk + 1)
    };
    let title = format!(" {} [{tag}] ({pos}) ", snapshot.title);
    let (bfg, bg) = (theme.float_border_fg, theme.float_bg);
    draw_rounded_box(
        grid,
        rect.row,
        rect.col,
        rect.width,
        rect.height,
        Some(&title),
        bfg,
        bg,
    );

    let (col, w, tab_row) = (rect.col + 1, rect.width - BORDER_CELLS, rect.row + 1);
    render_file_tabs(snapshot, grid, theme, tab_row, col, w);

    let mut next_row = tab_row + 1;
    if let Some(note) = &snapshot.note {
        let mut pen = RowPen::new(grid, theme, next_row, col, w, theme.diagnostic_info_bg);
        pen.put(NOTE_PREFIX, theme.plugin_info_fg, CellModifiers::BOLD);
        pen.put(note, theme.float_fg, CellModifiers::NONE);
        next_row += 1;
    }
    RowPen::new(grid, theme, next_row, col, w, theme.float_bg)
        .fill_char(HORIZONTAL_RULE, theme.divider_fg);

    let body_top = next_row + 1;
    let footer_row = rect.row + rect.height - BORDER_CELLS;
    let header_used = HEADER_ROWS_BASE + u16::from(snapshot.note.is_some());
    let body_rows = rect
        .height
        .saturating_sub(BORDER_CELLS + header_used + FOOTER_ROWS);
    for off in 0..body_rows {
        if let Some(row) = snapshot.rows.get(snapshot.scroll_row + usize::from(off)) {
            render_row(snapshot.layout, row, grid, theme, body_top + off, col, w);
        }
    }

    let mut foot = RowPen::new(grid, theme, footer_row, col, w, theme.float_bg);
    foot.put(" ", theme.plugin_muted_fg, CellModifiers::NONE);
    for &(key, desc) in FOOTER_HINTS {
        foot.put(key, theme.plugin_key_fg, CellModifiers::BOLD);
        foot.put(desc, theme.plugin_muted_fg, CellModifiers::NONE);
    }
    Some(ReviewRenderMetrics {
        outer: rect,
        tab_row,
        body_top,
        body_rows,
        scroll_row: snapshot.scroll_row,
    })
}

fn render_file_tabs(
    snap: &ReviewSnapshot,
    grid: &mut CellGrid,
    theme: &UiTheme,
    row: u16,
    col: u16,
    w: u16,
) {
    let mut pen = RowPen::new(grid, theme, row, col, w, theme.float_bg);
    for (i, f) in snap.files.iter().enumerate() {
        if i > 0 {
            pen.bg = theme.float_bg;
            pen.put(TAB_SEPARATOR, theme.divider_fg, CellModifiers::NONE);
        }
        let (fg, bg, mods) = if f.active {
            (
                theme.tabline_active_fg,
                theme.dialog_selected_bg,
                CellModifiers::BOLD,
            )
        } else {
            (theme.plugin_muted_fg, theme.float_bg, CellModifiers::NONE)
        };
        let (acc, rej, pend) = f.counts;
        let name = f.path.file_name().map_or_else(
            || f.path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let glyph = if f.active { ACTIVE_GLYPH } else { "" };
        let label = format!(" {glyph}{name} ({acc}/{}) ", acc + rej + pend);
        pen.bg = bg;
        pen.put(&label, fg, mods);
    }
}

fn render_row(
    layout: ReviewLayout,
    row: &ReviewRow,
    grid: &mut CellGrid,
    theme: &UiTheme,
    r: u16,
    col: u16,
    w: u16,
) {
    let lno = row.left.as_ref().map(|x| x.0);
    let rno = row.right.as_ref().map(|x| x.0);
    let ltxt = row.left.as_ref().map_or("", |x| x.1.as_str());
    let rtxt = row.right.as_ref().map_or("", |x| x.1.as_str());
    match layout {
        ReviewLayout::SideBySide => {
            let lw = w.saturating_sub(SEPARATOR_WIDTH) / 2;
            let (rc, rw) = (
                col + lw + SEPARATOR_WIDTH,
                w.saturating_sub(lw + SEPARATOR_WIDTH),
            );
            let (lbg, rbg) = match row.kind {
                DiffRowKind::Added => (theme.float_bg, theme.diff_add_bg),
                DiffRowKind::Deleted => (theme.diff_delete_bg, theme.float_bg),
                DiffRowKind::Modified => (theme.diff_change_bg, theme.diff_change_bg),
                DiffRowKind::Equal | DiffRowKind::Filler => (theme.float_bg, theme.float_bg),
            };
            let (or, nr) = if row.kind == DiffRowKind::Modified {
                diff_inline_bytes(ltxt, rtxt)
            } else {
                (Vec::new(), Vec::new())
            };
            let mut lp = RowPen::new(grid, theme, r, col, lw, lbg);
            lp.hunk_prefix(row.hunk);
            lp.line_no(lno, row.hunk);
            lp.pane_text(lno, ltxt, &or);

            let (dfg, dbg) = (theme.divider_fg, theme.float_bg);
            grid.set_cell_with_char(
                r,
                col + lw,
                PANE_DIVIDER,
                dfg,
                dbg,
                None,
                CellModifiers::NONE,
            );

            let mut rp = RowPen::new(grid, theme, r, rc, rw, rbg);
            rp.line_no(rno, row.hunk);
            rp.pane_text(rno, rtxt, &nr);
        }
        ReviewLayout::Inline => {
            let (sign, sfg, bg) = match row.kind {
                DiffRowKind::Added => ("+", theme.plugin_ok_fg, theme.diff_add_bg),
                DiffRowKind::Deleted => ("-", theme.plugin_error_fg, theme.diff_delete_bg),
                _ => (" ", theme.plugin_muted_fg, theme.float_bg),
            };
            let text = if row.kind == DiffRowKind::Added {
                rtxt
            } else {
                ltxt
            };
            let mut pen = RowPen::new(grid, theme, r, col, w, bg);
            pen.hunk_prefix(row.hunk);
            pen.line_no(lno, row.hunk);
            pen.line_no(rno, row.hunk);
            pen.put(sign, sfg, CellModifiers::BOLD);
            pen.put(" ", theme.float_fg, CellModifiers::NONE);
            pen.put(text, theme.float_fg, CellModifiers::NONE);
        }
    }
}

struct RowPen<'a> {
    grid: &'a mut CellGrid,
    theme: &'a UiTheme,
    row: u16,
    col: u16,
    lim: u16,
    bg: Color,
}

impl<'a> RowPen<'a> {
    fn new(
        grid: &'a mut CellGrid,
        theme: &'a UiTheme,
        row: u16,
        col: u16,
        w: u16,
        bg: Color,
    ) -> Self {
        let fg = theme.float_fg;
        for off in 0..w {
            grid.set_cell_with_char(row, col + off, ' ', fg, bg, None, CellModifiers::NONE);
        }
        Self {
            grid,
            theme,
            row,
            col,
            lim: col + w,
            bg,
        }
    }
    fn fill_char(&mut self, ch: char, fg: Color) {
        let (r, bg) = (self.row, self.bg);
        for c in self.col..self.lim {
            self.grid
                .set_cell_with_char(r, c, ch, fg, bg, None, CellModifiers::NONE);
        }
    }
    fn hunk_prefix(&mut self, hunk: Option<RowHunkInfo>) {
        let active = hunk.is_some_and(|h| h.is_active);
        let (g, gfg) = if active {
            (ACTIVE_GLYPH, self.theme.plugin_accent_fg)
        } else {
            (INACTIVE_GLYPH, self.theme.gutter_fg)
        };
        self.put(g, gfg, CellModifiers::BOLD);
        let (m, mfg, mods) = match hunk {
            Some(h) if h.is_header => match h.decision {
                HunkDecision::Accepted => (
                    MARKER_ACCEPTED,
                    self.theme.plugin_ok_fg,
                    CellModifiers::BOLD,
                ),
                HunkDecision::Rejected => (
                    MARKER_REJECTED,
                    self.theme.plugin_error_fg,
                    CellModifiers::BOLD,
                ),
                HunkDecision::Pending => (
                    MARKER_PENDING,
                    self.theme.plugin_warn_fg,
                    CellModifiers::BOLD,
                ),
            },
            _ => (MARKER_BLANK, self.theme.gutter_fg, CellModifiers::NONE),
        };
        self.put(m, mfg, mods);
        self.put(" ", self.theme.gutter_fg, CellModifiers::NONE);
    }
    fn line_no(&mut self, no: Option<usize>, hunk: Option<RowHunkInfo>) {
        let text = no.map_or_else(
            || " ".repeat(LINE_NO_WIDTH + 1),
            |n| format!("{n:>LINE_NO_WIDTH$} "),
        );
        let fg = if hunk.is_some_and(|h| h.is_active) {
            self.theme.gutter_active_fg
        } else {
            self.theme.gutter_fg
        };
        self.put(&text, fg, CellModifiers::NONE);
    }
    fn pane_text(&mut self, line_no: Option<usize>, text: &str, changed: &[(usize, usize)]) {
        if line_no.is_some() {
            self.put_styled(
                text,
                self.theme.float_fg,
                CellModifiers::NONE,
                Some(changed),
            );
        } else if self.col < self.lim {
            let (r, c, fg, bg) = (self.row, self.col, self.theme.tilde_fg, self.bg);
            self.grid
                .set_cell_with_char(r, c, FILLER_GLYPH, fg, bg, None, CellModifiers::NONE);
        }
    }
    fn put(&mut self, text: &str, fg: Color, mods: CellModifiers) {
        self.put_styled(text, fg, mods, None);
    }
    fn put_styled(
        &mut self,
        text: &str,
        fg: Color,
        mods: CellModifiers,
        changed: Option<&[(usize, usize)]>,
    ) {
        let clean = sanitize_text(text);
        for (byte_idx, g) in clean.grapheme_indices(true) {
            let gw = u16::try_from(UnicodeWidthStr::width(g)).unwrap_or(0);
            if gw == 0 {
                continue;
            }
            if self.col + gw > self.lim {
                if changed.is_some() && self.col < self.lim {
                    let efg = self.theme.plugin_muted_fg;
                    self.grid.set_cell(
                        self.row,
                        self.col,
                        ELLIPSIS,
                        efg,
                        self.bg,
                        None,
                        CellModifiers::NONE,
                    );
                }
                break;
            }
            let hi =
                changed.is_some_and(|rs| rs.iter().any(|&(s, e)| byte_idx >= s && byte_idx < e));
            let bg = if hi { self.theme.diff_text_bg } else { self.bg };
            self.grid
                .set_cell(self.row, self.col, g, fg, bg, None, mods);
            if gw == 2 {
                self.grid
                    .set_continuation(self.row, self.col + 1, fg, bg, None, mods);
            }
            self.col += gw;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use ruvi_core::review::{ReviewFile, ReviewLayout, ReviewSession};

    use super::*;

    fn row_text(grid: &CellGrid, row: u16) -> String {
        (0..grid.width())
            .filter_map(|c| {
                grid.get(row, c)
                    .filter(|x| !x.is_continuation)
                    .map(|x| grid.resolve_grapheme(&x.grapheme))
            })
            .collect()
    }

    fn sample(layout: ReviewLayout) -> ReviewSession {
        let f1 = ReviewFile::from_texts(
            PathBuf::from("src/lib.rs"),
            None,
            None,
            "one\ntwo\nthree\nfour\n",
            "one\nTWO\nthree\nFOUR\nfive\n",
        );
        let f2 = ReviewFile::from_texts(PathBuf::from("src/main.rs"), None, None, "a\n", "b\n");
        let mut s = ReviewSession {
            id: 1,
            plugin: "agent".into(),
            title: "Fix bug".into(),
            layout,
            files: vec![f1, f2],
            ..ReviewSession::default()
        };
        s.accept_hunk();
        s.next_hunk();
        s.reject_hunk();
        s.note = Some("Review this logic".into());
        s
    }

    #[test]
    fn renders_side_by_side_and_inline_layouts_with_theme_colors() {
        let theme = UiTheme::default();
        let snap = sample(ReviewLayout::SideBySide).snapshot();
        let mut grid = CellGrid::new(90, 18);
        let m = render_review(&snap, &mut grid, &theme).unwrap();
        let r0 = m.outer.row;
        let all: Vec<String> = (0..grid.height()).map(|r| row_text(&grid, r)).collect();
        assert!(all[usize::from(r0)].contains("Fix bug [side-by-side] (2/2)"));
        assert!(all[usize::from(m.tab_row)].contains("lib.rs"));
        assert!(all[usize::from(m.tab_row)].contains("main.rs"));
        assert!(all[usize::from(m.tab_row + 1)].contains("Review this logic"));
        let foot = usize::from(m.outer.row + m.outer.height - BORDER_CELLS);
        assert!(all[foot].contains("v layout"));
        let body = all[usize::from(m.body_top)..usize::from(m.body_top + m.body_rows)].join("\n");
        assert!(body.contains("[✗]") && body.contains("FOUR") && body.contains('│'));
        assert_eq!(
            grid.get(m.body_top, m.outer.col + 2).unwrap().bg,
            theme.diff_change_bg
        );
        assert_eq!(m.row_to_visual_index(m.body_top), Some(snap.scroll_row));

        let mut session = sample(ReviewLayout::Inline);
        session.scroll_row = 0;
        let mut ig = CellGrid::new(80, 20);
        let im = render_review(&session.snapshot(), &mut ig, &theme).unwrap();
        let iall: Vec<String> = (0..ig.height()).map(|r| row_text(&ig, r)).collect();
        assert!(iall[usize::from(im.outer.row)].contains("Fix bug [inline] (2/2)"));
        let ibody =
            iall[usize::from(im.body_top)..usize::from(im.body_top + im.body_rows)].join("\n");
        assert!(ibody.contains("[✓]") && ibody.contains("[✗]"));
        assert!(ibody.contains("- two") && ibody.contains("+ TWO"));
        let col = im.outer.col + 2;
        assert_eq!(
            ig.get(im.body_top + 1, col).unwrap().bg,
            theme.diff_delete_bg
        );
        assert_eq!(ig.get(im.body_top + 2, col).unwrap().bg, theme.diff_add_bg);
    }
}
