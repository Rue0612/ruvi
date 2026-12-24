//! Responsive rendering for the `:Packages` overlay.

use ruvi_core::packages::status::{Entry, State};
use ruvi_tui::ui::responsive::{ScrollWindow, WidthTier, wrap_text};
use ruvi_tui::ui::{
    CellGrid, CellModifiers, Color, SELECTION_MARKER_WIDTH, UiTheme, draw_rounded_box,
    draw_selection_marker,
};

use super::{HINTS, Packages, Shared, display_width, kind_label, lock, row_text};
use crate::features::file_tree::write_sanitized_graphemes;

/// Minimum terminal dimensions required to draw the bordered packages frame.
const MIN_FRAME_COLS: u16 = 4;
const MIN_FRAME_ROWS: u16 = 4;

struct CardSpan(String, Color, CellModifiers);

struct CardRow {
    selected: bool,
    first_in_card: bool,
    spans: Vec<CardSpan>,
}

struct ListArea {
    top: u16,
    base_col: u16,
    inner_cols: usize,
    rows: usize,
}

struct TabularCols {
    kind: usize,
    state: usize,
    version: usize,
}

fn tabular_metrics(shared: &Shared, theme: &UiTheme) -> (TabularCols, usize) {
    let name_w = shared
        .entries
        .iter()
        .map(|e| display_width(&e.name))
        .max()
        .unwrap_or(0)
        .clamp(8, 28);
    let cols = TabularCols {
        kind: SELECTION_MARKER_WIDTH + name_w + 2,
        state: SELECTION_MARKER_WIDTH + name_w + 11,
        version: SELECTION_MARKER_WIDTH + name_w + 38,
    };
    let max_ver_w = shared
        .entries
        .iter()
        .map(|e| {
            let failed = shared.failures.contains_key(&(e.kind, e.name.clone()));
            display_width(&row_text(e, failed, theme).version)
        })
        .max()
        .unwrap_or(0)
        .max(8);
    (cols, max_ver_w)
}

impl Packages {
    fn geometry(cols: u16, rows: u16) -> (u16, u16, u16, u16) {
        if WidthTier::for_cols(cols).is_compact() || rows < 12 {
            return (0, 0, cols, rows);
        }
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
        if cols < MIN_FRAME_COLS || rows < MIN_FRAME_ROWS {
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
        let inner_cols = usize::from(width.saturating_sub(2));
        let inner_rows = usize::from(height.saturating_sub(2));
        let base_col = left + 1;
        let shared = lock(&self.shared);

        let (header, header_fg) = header_text(&shared, inner_cols, theme);
        write_sanitized_graphemes(
            grid,
            top + 1,
            base_col,
            0,
            inner_cols,
            &header,
            header_fg,
            theme.float_bg,
            CellModifiers::BOLD,
        );

        let (footer, footer_fg) = footer_text(&shared, self.selected, theme);
        let (tab_cols, max_ver_w) = tabular_metrics(&shared, theme);
        let use_tabular = !WidthTier::for_cols(cols).is_compact()
            && inner_cols >= tab_cols.version + max_ver_w
            && inner_rows >= 4;

        if use_tabular {
            let footer_row = top + height - 2;
            write_sanitized_graphemes(
                grid,
                footer_row,
                base_col,
                0,
                inner_cols,
                &footer,
                footer_fg,
                theme.float_bg,
                CellModifiers::NONE,
            );
            let area = ListArea {
                top: top + 2,
                base_col,
                inner_cols,
                rows: inner_rows.saturating_sub(3),
            };
            render_tabular(
                grid,
                &shared,
                self.scroll,
                self.selected,
                &area,
                &tab_cols,
                theme,
            );
        } else {
            let area = ListArea {
                top: top + 2,
                base_col,
                inner_cols,
                rows: inner_rows.saturating_sub(1),
            };
            render_cards(
                grid,
                &shared,
                self.selected,
                &area,
                &footer,
                footer_fg,
                theme,
            );
        }
    }
}

fn header_text(shared: &Shared, inner_cols: usize, theme: &UiTheme) -> (String, Color) {
    let installed = shared.entries.iter().filter(|e| e.is_installed()).count();
    let outdated = shared
        .entries
        .iter()
        .filter(|e| e.state == State::Outdated)
        .count();
    match &shared.busy {
        Some(busy) => (format!("Working: {busy}"), theme.packages_busy_fg),
        None if shared.entries.is_empty() => ("Reading packages...".to_owned(), theme.gutter_fg),
        None => {
            let full = format!(
                "{installed} installed, {outdated} with updates, {} known",
                shared.entries.len()
            );
            let text = if display_width(&full) <= inner_cols {
                full
            } else {
                let compact = format!(
                    "{installed} inst, {outdated} upd, {} total",
                    shared.entries.len()
                );
                if display_width(&compact) <= inner_cols {
                    compact
                } else {
                    format!("{installed}/{} ({outdated} upd)", shared.entries.len())
                }
            };
            (text, theme.float_title_fg)
        }
    }
}

fn footer_text(shared: &Shared, selected: usize, theme: &UiTheme) -> (String, Color) {
    let failure = shared
        .entries
        .get(selected)
        .and_then(|e| shared.failures.get(&(e.kind, e.name.clone())));
    match (&shared.notice, failure) {
        (Some(n), _) if n.error => (n.text.clone(), theme.packages_failed_fg),
        (Some(n), _) => (n.text.clone(), theme.float_fg),
        (None, Some(f)) => (f.clone(), theme.packages_failed_fg),
        (None, None) => (HINTS.to_owned(), theme.gutter_fg),
    }
}

impl ListArea {
    fn put_limit(
        &self,
        grid: &mut CellGrid,
        row: u16,
        off: usize,
        limit: usize,
        text: &str,
        style: (Color, Color, CellModifiers),
    ) {
        write_sanitized_graphemes(
            grid,
            row,
            self.base_col,
            off,
            limit,
            text,
            style.0,
            style.1,
            style.2,
        );
    }

    fn put(
        &self,
        grid: &mut CellGrid,
        row: u16,
        off: usize,
        text: &str,
        style: (Color, Color, CellModifiers),
    ) {
        self.put_limit(grid, row, off, self.inner_cols, text, style);
    }

    fn fill_row(&self, grid: &mut CellGrid, row: u16, fg: Color, bg: Color) {
        for off in 0..self.inner_cols {
            let c = self.base_col + u16::try_from(off).unwrap_or(0);
            grid.set_cell_with_char(row, c, ' ', fg, bg, None, CellModifiers::NONE);
        }
    }

    fn marker(
        &self,
        grid: &mut CellGrid,
        row: u16,
        max_cols: usize,
        selected: bool,
        bg: Color,
        theme: &UiTheme,
    ) -> usize {
        draw_selection_marker(grid, row, self.base_col, max_cols, selected, bg, theme)
    }
}

fn render_tabular(
    grid: &mut CellGrid,
    shared: &Shared,
    stored_scroll: usize,
    selected_idx: usize,
    area: &ListArea,
    cols: &TabularCols,
    theme: &UiTheme,
) {
    let scroll =
        ScrollWindow::following_index(stored_scroll, selected_idx, shared.entries.len(), area.rows)
            .offset;
    for (vis, entry) in shared
        .entries
        .iter()
        .skip(scroll)
        .take(area.rows)
        .enumerate()
    {
        let row = area.top + u16::try_from(vis).unwrap_or(0);
        let selected = scroll + vis == selected_idx;
        let bg = if selected {
            theme.cursorline_bg
        } else {
            theme.float_bg
        };
        area.fill_row(grid, row, theme.float_fg, bg);
        let marker_w = area.marker(grid, row, area.inner_cols, selected, bg, theme);
        let failed = shared
            .failures
            .contains_key(&(entry.kind, entry.name.clone()));
        let text = row_text(entry, failed, theme);
        let none = CellModifiers::NONE;
        let name_mods = if selected { CellModifiers::BOLD } else { none };
        let name_limit = cols.kind.saturating_sub(1).min(area.inner_cols);
        area.put_limit(
            grid,
            row,
            marker_w,
            name_limit,
            &entry.name,
            (theme.float_fg, bg, name_mods),
        );
        area.put(
            grid,
            row,
            cols.kind,
            kind_label(entry.kind),
            (theme.gutter_fg, bg, none),
        );
        area.put(grid, row, cols.state, text.label, (text.color, bg, none));
        if !text.version.is_empty() {
            area.put(
                grid,
                row,
                cols.version,
                &text.version,
                (theme.float_fg, bg, none),
            );
        }
    }
}

fn push_wrapped(
    rows: &mut Vec<CardRow>,
    text: &str,
    card_w: usize,
    selected: bool,
    style: (Color, CellModifiers),
) {
    for line in wrap_text(text, card_w) {
        rows.push(CardRow {
            selected,
            first_in_card: false,
            spans: vec![CardSpan(line, style.0, style.1)],
        });
    }
}

fn build_card(
    entry: &Entry,
    failed: bool,
    selected: bool,
    card_w: usize,
    theme: &UiTheme,
) -> Vec<CardRow> {
    let mut rows = Vec::new();
    let kind = kind_label(entry.kind);
    let none = CellModifiers::NONE;
    let name_mods = if selected { CellModifiers::BOLD } else { none };
    if display_width(&entry.name) + 1 + display_width(kind) <= card_w {
        rows.push(CardRow {
            selected,
            first_in_card: true,
            spans: vec![
                CardSpan(entry.name.clone(), theme.float_fg, name_mods),
                CardSpan(format!(" {kind}"), theme.gutter_fg, none),
            ],
        });
    } else {
        push_wrapped(
            &mut rows,
            &entry.name,
            card_w,
            selected,
            (theme.float_fg, name_mods),
        );
        if let Some(first) = rows.first_mut() {
            first.first_in_card = true;
        }
        push_wrapped(&mut rows, kind, card_w, selected, (theme.gutter_fg, none));
    }

    let text = row_text(entry, failed, theme);
    if !text.version.is_empty()
        && display_width(text.label) + 3 + display_width(&text.version) <= card_w
    {
        rows.push(CardRow {
            selected,
            first_in_card: false,
            spans: vec![
                CardSpan(text.label.to_owned(), text.color, none),
                CardSpan(" · ".to_owned(), theme.gutter_fg, none),
                CardSpan(text.version, theme.float_fg, none),
            ],
        });
    } else {
        push_wrapped(&mut rows, text.label, card_w, selected, (text.color, none));
        if !text.version.is_empty() {
            push_wrapped(
                &mut rows,
                &text.version,
                card_w,
                selected,
                (theme.float_fg, none),
            );
        }
    }
    rows
}

fn render_cards(
    grid: &mut CellGrid,
    shared: &Shared,
    selected_idx: usize,
    area: &ListArea,
    footer: &str,
    footer_fg: Color,
    theme: &UiTheme,
) {
    if area.rows == 0 {
        return;
    }
    let indent = if area.inner_cols >= 20 {
        SELECTION_MARKER_WIDTH
    } else {
        usize::from(area.inner_cols >= 6)
    };
    let card_w = area.inner_cols.saturating_sub(indent).max(1);
    let mut all_rows: Vec<CardRow> = Vec::new();
    let mut ranges: Vec<(usize, usize)> = Vec::with_capacity(shared.entries.len());
    for (idx, entry) in shared.entries.iter().enumerate() {
        let start = all_rows.len();
        let failed = shared
            .failures
            .contains_key(&(entry.kind, entry.name.clone()));
        all_rows.extend(build_card(
            entry,
            failed,
            idx == selected_idx,
            card_w,
            theme,
        ));
        ranges.push((start, all_rows.len() - start));
    }

    let (focus_start, focus_len) = ranges.get(selected_idx).copied().unwrap_or((0, 0));
    let wrapped_footer = wrap_text(footer, area.inner_cols);
    let min_list = focus_len.min(area.rows.saturating_sub(1));
    let max_footer = area
        .rows
        .saturating_sub(min_list)
        .max(usize::from(area.rows >= 2));
    let footer_rows = wrapped_footer.len().min(max_footer);
    let list_rows = area.rows.saturating_sub(footer_rows);

    let window =
        ScrollWindow::following_range(0, focus_start, focus_len, all_rows.len(), list_rows);
    for (vis, card_row) in all_rows
        .iter()
        .skip(window.offset)
        .take(window.visible)
        .enumerate()
    {
        let row = area.top + u16::try_from(vis).unwrap_or(0);
        let bg = if card_row.selected {
            theme.cursorline_bg
        } else {
            theme.float_bg
        };
        area.fill_row(grid, row, theme.float_fg, bg);
        if indent > 0 && card_row.first_in_card {
            area.marker(grid, row, indent, card_row.selected, bg, theme);
        }
        let mut off = indent;
        for CardSpan(text, fg, mods) in &card_row.spans {
            if off >= area.inner_cols {
                break;
            }
            area.put(grid, row, off, text, (*fg, bg, *mods));
            off = off.saturating_add(display_width(text));
        }
    }

    let footer_start = area.top + u16::try_from(list_rows).unwrap_or(0);
    let style = (footer_fg, theme.float_bg, CellModifiers::NONE);
    for (i, line) in wrapped_footer.iter().take(footer_rows).enumerate() {
        area.put(
            grid,
            footer_start + u16::try_from(i).unwrap_or(0),
            0,
            line,
            style,
        );
    }
}
