//! Rendering and width-aware column layout for the `:Packages` screen.

#[path = "packages_columns.rs"]
mod columns;

use std::fmt::Write as _;

use ruvi_core::packages::status::{Entry, State};
use ruvi_tui::ui::{
    CellGrid, CellModifiers, Color, CursorShape, UiTheme, draw_rounded_box, draw_selection_marker,
    render_compact_fallback, sanitize_text,
};

pub(super) use self::columns::kind_label;
use self::columns::{ColumnLayout, compact_kind_label, row_text};

use super::super::file_tree::{display_width, write_sanitized_graphemes};
use super::{Packages, Shared, lock};

pub(super) const HINTS: &str =
    "i install  u update  U update all  X remove  r rollback  / filter  q close";

#[derive(Clone, Copy)]
struct FrameCtx<'a> {
    base_col: u16,
    inner_cols: usize,
    theme: &'a UiTheme,
}

impl FrameCtx<'_> {
    fn put(
        self,
        grid: &mut CellGrid,
        row: u16,
        span: (usize, usize),
        text: &str,
        style: (Color, Color, CellModifiers),
    ) {
        let (col, end) = span;
        let (fg, bg, mods) = style;
        if col < self.inner_cols {
            write_sanitized_graphemes(
                grid,
                row,
                self.base_col,
                col,
                end.min(self.inner_cols),
                text,
                fg,
                bg,
                mods,
            );
        }
    }
}

impl Packages {
    fn geometry(cols: u16, rows: u16) -> (u16, u16, u16, u16) {
        let width = (u32::from(cols) * 85 / 100)
            .clamp(20, 130)
            .min(u32::from(cols)) as u16;
        let height = (u32::from(rows) * 80 / 100)
            .clamp(8, 40)
            .min(u32::from(rows)) as u16;
        (
            rows.saturating_sub(height) / 2,
            cols.saturating_sub(width) / 2,
            width,
            height,
        )
    }

    /// Draws the screen on top of the editor.
    pub fn render_into_grid(&self, grid: &mut CellGrid, theme: &UiTheme) {
        if !self.open {
            return;
        }
        let (cols, rows) = (grid.width(), grid.height());
        if cols < 20 || rows < 8 {
            render_compact_fallback(grid, "Packages", "Esc/q", theme);
            return;
        }
        let (top, left, width, height) = Self::geometry(cols, rows);
        draw_rounded_box(
            grid,
            top,
            left,
            width,
            height,
            Some("Packages"),
            theme.float_border_fg,
            theme.float_bg,
        );
        let ctx = FrameCtx {
            base_col: left + 1,
            inner_cols: usize::from(width.saturating_sub(2)),
            theme,
        };
        let list_rows = usize::from(height.saturating_sub(2)).saturating_sub(3);
        let shared = lock(&self.shared);
        let visible = self.visible_indices(&shared);
        let selected = self.selected.min(visible.len().saturating_sub(1));

        self.render_header(grid, top + 1, ctx, &shared, visible.len());
        let selected_row =
            self.render_list(grid, (top + 2, list_rows), ctx, &shared, &visible, selected);
        self.render_footer(
            grid,
            top + height - 2,
            ctx,
            &shared,
            &visible,
            selected,
            selected_row.unwrap_or(top + 1),
        );
    }

    fn render_header(
        &self,
        grid: &mut CellGrid,
        row: u16,
        ctx: FrameCtx<'_>,
        shared: &Shared,
        visible_count: usize,
    ) {
        let installed = shared.entries.iter().filter(|e| e.is_installed()).count();
        let outdated = shared
            .entries
            .iter()
            .filter(|e| e.state == State::Outdated)
            .count();
        let (mut header, fg) = match &shared.busy {
            Some(busy) => (format!("Working: {busy}"), ctx.theme.packages_busy_fg),
            None if !shared.loaded => ("Reading packages...".to_owned(), ctx.theme.gutter_fg),
            None if shared.entries.is_empty() => {
                ("No packages found.".to_owned(), ctx.theme.gutter_fg)
            }
            None => (
                format!(
                    "{installed} installed, {outdated} with updates, {} known",
                    shared.entries.len()
                ),
                ctx.theme.float_title_fg,
            ),
        };
        if !self.filter.is_empty() && shared.loaded {
            let _ = write!(
                header,
                "  [/{}: {visible_count}/{}]",
                self.filter,
                shared.entries.len()
            );
        }
        ctx.put(
            grid,
            row,
            (0, ctx.inner_cols),
            &header,
            (fg, ctx.theme.float_bg, CellModifiers::BOLD),
        );
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "footer renderer with cursor handoff"
    )]
    fn render_footer(
        &self,
        grid: &mut CellGrid,
        row: u16,
        ctx: FrameCtx<'_>,
        shared: &Shared,
        visible: &[usize],
        selected: usize,
        fallback_row: u16,
    ) {
        let (footer, fg) = if let Some((kind, name)) = &self.confirm_remove {
            (
                format!(
                    "Remove {} {name}? [y/Enter] confirm, [n/Esc] cancel",
                    kind_label(*kind)
                ),
                ctx.theme.packages_outdated_fg,
            )
        } else if self.filtering {
            (
                format!("/{}  (Enter keep, Esc clear)", self.filter),
                ctx.theme.float_fg,
            )
        } else {
            let failure = visible
                .get(selected)
                .and_then(|&idx| shared.entries.get(idx))
                .and_then(|e| shared.failures.get(&(e.kind, e.name.clone())));
            match (&shared.notice, failure) {
                (Some(n), _) if n.error => (n.text.clone(), ctx.theme.packages_failed_fg),
                (Some(n), _) => (n.text.clone(), ctx.theme.float_fg),
                (None, Some(f)) => (f.clone(), ctx.theme.packages_failed_fg),
                (None, None) => (HINTS.to_owned(), ctx.theme.gutter_fg),
            }
        };
        ctx.put(
            grid,
            row,
            (0, ctx.inner_cols),
            &footer,
            (fg, ctx.theme.float_bg, CellModifiers::NONE),
        );
        if self.filtering {
            let clean_filter = sanitize_text(&self.filter);
            let cursor_off = 1usize
                .saturating_add(display_width(clean_filter.as_ref()))
                .min(ctx.inner_cols.saturating_sub(1));
            let cursor_col = ctx
                .base_col
                .saturating_add(u16::try_from(cursor_off).unwrap_or(0))
                .min(grid.width().saturating_sub(1));
            grid.set_cursor(Some((row, cursor_col)), CursorShape::Bar);
        } else if self.confirm_remove.is_some() {
            grid.set_cursor(Some((row, ctx.base_col)), CursorShape::Block);
        } else {
            grid.set_cursor(Some((fallback_row, ctx.base_col)), CursorShape::Block);
        }
    }

    fn render_list(
        &self,
        grid: &mut CellGrid,
        area: (u16, usize),
        ctx: FrameCtx<'_>,
        shared: &Shared,
        visible: &[usize],
        selected: usize,
    ) -> Option<u16> {
        let (start_row, list_rows) = area;
        if list_rows == 0 {
            return None;
        }
        if visible.is_empty() {
            if shared.loaded && !shared.entries.is_empty() && !self.filter.is_empty() {
                ctx.put(
                    grid,
                    start_row,
                    (0, ctx.inner_cols),
                    "No matching packages.",
                    (ctx.theme.gutter_fg, ctx.theme.float_bg, CellModifiers::NONE),
                );
            }
            return Some(start_row);
        }
        let max_name_w = visible
            .iter()
            .filter_map(|&idx| shared.entries.get(idx))
            .map(|e| display_width(&e.name))
            .max()
            .unwrap_or(0);
        let scroll = list_scroll(self.scroll, selected, visible.len(), list_rows);
        let mut selected_row = None;
        for (vis, &idx) in visible.iter().skip(scroll).take(list_rows).enumerate() {
            let Some(entry) = shared.entries.get(idx) else {
                continue;
            };
            let row = start_row.saturating_add(u16::try_from(vis).unwrap_or(0));
            let failed = shared
                .failures
                .contains_key(&(entry.kind, entry.name.clone()));
            let is_selected = scroll + vis == selected;
            if is_selected {
                selected_row = Some(row);
            }
            render_row(grid, row, ctx, max_name_w, entry, failed, is_selected);
        }
        selected_row.or(Some(start_row))
    }
}

fn render_row(
    grid: &mut CellGrid,
    row: u16,
    ctx: FrameCtx<'_>,
    max_name_w: usize,
    entry: &Entry,
    failed: bool,
    selected: bool,
) {
    let bg = if selected {
        ctx.theme.cursorline_bg
    } else {
        ctx.theme.float_bg
    };
    for off in 0..ctx.inner_cols {
        let c = ctx
            .base_col
            .saturating_add(u16::try_from(off).unwrap_or(u16::MAX));
        grid.set_cell_with_char(
            row,
            c,
            ' ',
            ctx.theme.float_fg,
            bg,
            None,
            CellModifiers::NONE,
        );
    }
    let marker_w = draw_selection_marker(
        grid,
        row,
        ctx.base_col,
        ctx.inner_cols,
        selected,
        bg,
        ctx.theme,
    );
    let layout = ColumnLayout::compute(ctx.inner_cols, marker_w, max_name_w);
    let text = row_text(entry, failed, layout.compact, ctx.theme);
    let kind_text = if layout.compact {
        compact_kind_label(entry.kind)
    } else {
        kind_label(entry.kind)
    };
    let name_mods = if selected {
        CellModifiers::BOLD
    } else {
        CellModifiers::NONE
    };
    ctx.put(
        grid,
        row,
        (layout.name_col, layout.name_col + layout.name_w),
        &entry.name,
        (ctx.theme.float_fg, bg, name_mods),
    );
    ctx.put(
        grid,
        row,
        (layout.kind_col, layout.kind_col + layout.kind_w),
        kind_text,
        (ctx.theme.gutter_fg, bg, CellModifiers::NONE),
    );
    ctx.put(
        grid,
        row,
        (layout.state_col, layout.state_col + layout.state_w),
        text.label,
        (text.color, bg, CellModifiers::NONE),
    );
    if !text.version.is_empty() {
        ctx.put(
            grid,
            row,
            (layout.version_col, ctx.inner_cols),
            &text.version,
            (ctx.theme.float_fg, bg, CellModifiers::NONE),
        );
    }
}

const fn list_scroll(stored: usize, selected: usize, total: usize, rows: usize) -> usize {
    if rows == 0 || total <= rows {
        return 0;
    }
    let mut scroll = if stored > total - rows {
        total - rows
    } else {
        stored
    };
    if selected < scroll {
        scroll = selected;
    } else if selected >= scroll + rows {
        scroll = selected + 1 - rows;
    }
    scroll
}
