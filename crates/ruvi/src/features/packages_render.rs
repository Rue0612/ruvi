//! Rendering and width-aware column layout for the `:Packages` screen.

use std::fmt::Write as _;

use ruvi_core::packages::manager::Kind;
use ruvi_core::packages::status::{Entry, State};
use ruvi_tui::ui::{
    CellGrid, CellModifiers, Color, UiTheme, draw_rounded_box, draw_selection_marker,
};

use super::super::file_tree::{display_width, write_sanitized_graphemes};
use super::{Packages, Shared, lock};

/// Minimum width reserved for version text on narrow terminals.
const MIN_VERSION_W: usize = 12;
const MIN_NAME_W: usize = 8;
const MAX_NAME_W: usize = 28;
const FULL_KIND_W: usize = 7;
const FULL_STATE_W: usize = 26;
const COMPACT_KIND_W: usize = 4;
const COMPACT_STATE_W: usize = 11;
/// Name width a narrow window keeps before it shows the kind or the version:
/// names cut shorter look alike (`markdown`, `markdown_inline`).
const COMPACT_NAME_W: usize = 12;

pub(super) const HINTS: &str =
    "i install  u update  U update all  X remove  r rollback  / filter  q close";

struct RowText {
    label: &'static str,
    version: String,
    color: Color,
}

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

/// Width-aware column positions and bounds inside the `:Packages` float.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ColumnLayout {
    pub(super) compact: bool,
    pub(super) name_col: usize,
    pub(super) name_w: usize,
    pub(super) kind_col: usize,
    pub(super) kind_w: usize,
    pub(super) state_col: usize,
    pub(super) state_w: usize,
    pub(super) version_col: usize,
    pub(super) version_w: usize,
}

/// The kind and version widths and the gap of a window `avail` columns wide.
/// The version goes first, then the kind (both 0), so the name stays readable.
fn compact_columns(avail: usize, max_name_w: usize) -> (usize, usize, usize) {
    let name = max_name_w.min(COMPACT_NAME_W);
    let gap = if avail >= 40 { 2 } else { 1 };
    let without_version = name + COMPACT_KIND_W + COMPACT_STATE_W + 2 * gap;
    if avail >= without_version + gap + MIN_VERSION_W {
        (COMPACT_KIND_W, MIN_VERSION_W, gap)
    } else if avail >= without_version {
        (COMPACT_KIND_W, 0, gap)
    } else {
        (0, 0, gap)
    }
}

impl ColumnLayout {
    pub(super) fn compute(inner_cols: usize, marker_w: usize, max_name_w: usize) -> Self {
        let avail = inner_cols.saturating_sub(marker_w);
        let full_name_w = max_name_w.clamp(MIN_NAME_W, MAX_NAME_W);
        let full_gap = 2;
        let full_needed = full_name_w
            + full_gap
            + FULL_KIND_W
            + full_gap
            + FULL_STATE_W
            + full_gap
            + MIN_VERSION_W;
        let (compact, name_w, kind_w, state_w, gap) = if avail >= full_needed {
            (false, full_name_w, FULL_KIND_W, FULL_STATE_W, full_gap)
        } else {
            let (kind_w, version_w, gap) = compact_columns(avail, max_name_w);
            let others = [kind_w, COMPACT_STATE_W, version_w];
            let used: usize = others.iter().filter(|w| **w > 0).map(|w| w + gap).sum();
            let name_w = full_name_w.min(avail.saturating_sub(used));
            (true, name_w, kind_w, COMPACT_STATE_W, gap)
        };
        let shows_version = !compact || compact_columns(avail, max_name_w).1 > 0;
        let name_col = marker_w;
        let kind_col = name_col + name_w + gap;
        let state_col = kind_col + if kind_w > 0 { kind_w + gap } else { 0 };
        let version_col = if shows_version {
            state_col + state_w + gap
        } else {
            inner_cols
        };
        Self {
            compact,
            name_col,
            name_w,
            kind_col,
            kind_w,
            state_col,
            state_w,
            version_col,
            version_w: inner_cols.saturating_sub(version_col),
        }
    }
}

pub(super) const fn kind_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Grammar => "grammar",
        Kind::Server => "server",
        Kind::Plugin => "plugin",
    }
}

const fn compact_kind_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Grammar => "gram",
        Kind::Server => "srv",
        Kind::Plugin => "plug",
    }
}

const fn compact_status_label(state: &State) -> &'static str {
    match state {
        State::Installed => "installed",
        State::Outdated => "outdated",
        State::Available => "available",
        State::InPath(_) => "in PATH",
        State::Unsupported => "unsupported",
        State::Unlisted => "unlisted",
    }
}

fn row_text(e: &Entry, failed: bool, compact: bool, theme: &UiTheme) -> RowText {
    let version = |v: &Option<String>| v.clone().unwrap_or_default();
    let label = if failed {
        "failed"
    } else if compact {
        compact_status_label(&e.state)
    } else {
        e.status_label()
    };
    let (version, color) = match &e.state {
        _ if failed => (version(&e.installed), theme.packages_failed_fg),
        State::Installed => (version(&e.installed), theme.packages_ok_fg),
        // A plugin's entry asks for a release range, not one version.
        State::Outdated if e.kind == Kind::Plugin => (
            format!(
                "{} (wants {})",
                version(&e.installed),
                version(&e.available)
            ),
            theme.packages_outdated_fg,
        ),
        State::Outdated => (
            format!("{} -> {}", version(&e.installed), version(&e.available)),
            theme.packages_outdated_fg,
        ),
        State::Available => (version(&e.available), theme.gutter_fg),
        State::InPath(path) => (path.display().to_string(), theme.packages_ok_fg),
        State::Unsupported => (String::new(), theme.gutter_fg),
        State::Unlisted => (version(&e.installed), theme.gutter_fg),
    };
    RowText {
        label,
        version,
        color,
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
        self.render_footer(grid, top + height - 2, ctx, &shared, &visible, selected);
        self.render_list(grid, (top + 2, list_rows), ctx, &shared, &visible, selected);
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

    fn render_footer(
        &self,
        grid: &mut CellGrid,
        row: u16,
        ctx: FrameCtx<'_>,
        shared: &Shared,
        visible: &[usize],
        selected: usize,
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
    }

    fn render_list(
        &self,
        grid: &mut CellGrid,
        area: (u16, usize),
        ctx: FrameCtx<'_>,
        shared: &Shared,
        visible: &[usize],
        selected: usize,
    ) {
        let (start_row, list_rows) = area;
        if list_rows == 0 {
            return;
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
            return;
        }
        let max_name_w = visible
            .iter()
            .filter_map(|&idx| shared.entries.get(idx))
            .map(|e| display_width(&e.name))
            .max()
            .unwrap_or(0);
        let scroll = list_scroll(self.scroll, selected, visible.len(), list_rows);
        for (vis, &idx) in visible.iter().skip(scroll).take(list_rows).enumerate() {
            let Some(entry) = shared.entries.get(idx) else {
                continue;
            };
            let row = start_row.saturating_add(u16::try_from(vis).unwrap_or(0));
            let failed = shared
                .failures
                .contains_key(&(entry.kind, entry.name.clone()));
            render_row(
                grid,
                row,
                ctx,
                max_name_w,
                entry,
                failed,
                scroll + vis == selected,
            );
        }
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
