//! Draws the `:packages` window: the title, the list of installed languages
//! and plugins, and the keys or message under them.

use std::fmt::Write as _;

use ruvi_core::layout::Rect;
use ruvi_core::packages::status::{Entry, State};
use ruvi_tui::ui::{
    Block, CellGrid, CellModifiers, Color, CursorShape, UiTheme, draw_block, put_keys,
    render_compact_fallback, sanitize_text,
};

use super::super::file_tree::{display_width, write_sanitized_graphemes};
use super::details::{self, Panel};
use super::layout::{Content, Layout, MIN_COLS, MIN_ROWS, Mode, block, layout, side_width, wrap};
use super::list::{EMPTY, lines, list_width};
use super::rows::{Row, key};
use super::{Packages, Shared, lock};

/// Columns between the keys of the key line.
const KEY_GAP: usize = 3;
/// Most lines a message at the bottom may take.
const MESSAGE_LINES: usize = 4;

/// Writes `text` from `col`, cut at `end`.
pub(super) fn put(
    grid: &mut CellGrid,
    row: u16,
    col: u16,
    end: u16,
    text: &str,
    (fg, bg, mods): (Color, Color, CellModifiers),
) {
    if col < end && row < grid.height() {
        write_sanitized_graphemes(
            grid,
            row,
            col,
            0,
            usize::from(end - col),
            text,
            fg,
            bg,
            mods,
        );
    }
}

pub(super) fn fill(grid: &mut CellGrid, area: Rect, fg: Color, bg: Color) {
    for row in area.row..area.row.saturating_add(area.height).min(grid.height()) {
        for col in area.col..area.col.saturating_add(area.width).min(grid.width()) {
            grid.set_cell_with_char(row, col, ' ', fg, bg, None, CellModifiers::NONE);
        }
    }
}

/// The mark of a package and its color.
pub(super) fn mark(e: &Entry, failed: bool, theme: &UiTheme) -> (&'static str, Color) {
    match e.state {
        _ if failed => ("✗", theme.packages_failed_fg),
        State::Installed | State::InPath(_) => ("✓", theme.packages_ok_fg),
        State::Outdated => ("↑", theme.packages_outdated_fg),
        State::Unlisted => ("?", theme.packages_outdated_fg),
        State::Available | State::Unsupported => ("·", theme.block_muted_fg()),
    }
}

/// Everything one frame needs, computed once from the state.
pub(super) struct Frame {
    pub(super) rows: Vec<Row>,
    pub(super) selected: usize,
    panel: Option<Panel>,
    footer: Footer,
    pub(super) layout: Layout,
}

enum Footer {
    Message(Vec<String>, Color),
    Keys(Vec<Vec<(&'static str, &'static str)>>),
}

impl Footer {
    fn rows(&self) -> u16 {
        let lines = match self {
            Self::Message(lines, _) => lines.len(),
            Self::Keys(lines) => lines.len(),
        };
        u16::try_from(lines.max(1)).unwrap_or(u16::MAX)
    }
}

/// The key line, on as many lines as it needs.
fn key_lines(
    keys: &[(&'static str, &'static str)],
    width: usize,
) -> Vec<Vec<(&'static str, &'static str)>> {
    let mut lines: Vec<Vec<(&'static str, &'static str)>> = Vec::new();
    let mut used = 0usize;
    for &(k, label) in keys {
        let len = display_width(k) + 1 + display_width(label);
        match lines.last_mut() {
            Some(line) if used + KEY_GAP + len <= width => {
                line.push((k, label));
                used += KEY_GAP + len;
            }
            _ => {
                lines.push(vec![(k, label)]);
                used = len;
            }
        }
    }
    lines
}

impl Packages {
    fn footer(
        &self,
        shared: &Shared,
        row: Option<&Row>,
        width: usize,
        mode: Mode,
        theme: &UiTheme,
    ) -> Footer {
        let message = |text: &str, color| {
            let mut lines = wrap(text, width);
            lines.truncate(MESSAGE_LINES);
            Footer::Message(lines, color)
        };
        if let Some(confirm) = &self.confirm {
            let text = format!("{} [y] confirm, [n/Enter/Esc] cancel", confirm.question);
            return message(&text, theme.packages_outdated_fg);
        }
        if self.filtering {
            return message(
                &format!("/{}  (Enter keep, Esc clear)", self.filter),
                theme.float_fg,
            );
        }
        if let Some(busy) = &shared.busy
            && shared.notice.is_none()
        {
            return message(&format!("Working: {busy}"), theme.packages_busy_fg);
        }
        if let Some(n) = &shared.notice {
            let color = if n.error {
                theme.packages_failed_fg
            } else {
                theme.float_fg
            };
            return message(&n.text, color);
        }
        let failure = row
            .into_iter()
            .flat_map(Row::parts)
            .find_map(|e| shared.failures.get(&key(e)));
        if let Some(failure) = failure {
            return message(failure, theme.packages_failed_fg);
        }
        let tab = match mode {
            Mode::SideBySide | Mode::Stacked => "hide details",
            Mode::FullDetails => "back to list",
            Mode::ListOnly => "show details",
        };
        let mut keys = vec![("Tab", tab), ("u", "update"), ("U", "update all")];
        let installable =
            row.is_some_and(|r| r.parts().iter().any(|e| e.state == State::Available));
        if installable {
            keys.insert(0, ("i", "install"));
        }
        // The panel has its own line for these two.
        if mode == Mode::ListOnly {
            keys.extend([("X", "remove"), ("r", "go back")]);
        }
        keys.extend([("/", "filter"), ("q", "close")]);
        Footer::Keys(key_lines(&keys, width))
    }

    fn frame(&self, shared: &Shared, cols: u16, rows: u16, theme: &UiTheme) -> Frame {
        let visible = self.visible_rows(shared);
        if visible.is_empty() {
            self.details_full.set(false);
        }
        let selected = self.selected.min(visible.len().saturating_sub(1));
        let current = visible.get(selected);
        let width = list_width(&visible);
        let list_rows = if visible.is_empty() {
            let room = usize::from(super::layout::inner_width(cols, width));
            wrap(EMPTY, room).len()
        } else {
            lines(&visible).len()
        };
        let inner_list_w = super::layout::inner_width(cols, width);
        let details_width = side_width(cols, inner_list_w).unwrap_or(inner_list_w);
        let panel = |row| details::panel(row, shared, usize::from(details_width));
        let want_details = self.details || self.details_full.get();
        // The window keeps the height of the longest details, so it does not
        // jump as the selection moves.
        let details_rows = visible.iter().map(|row| panel(row).rows()).max();
        let details_rows = details_rows.filter(|_| want_details);
        let panel = current.filter(|_| want_details).map(panel);
        let mut content = Content {
            list_width: width,
            list_rows: u16::try_from(list_rows).unwrap_or(u16::MAX),
            details_rows,
            details_full: self.details_full.get(),
            footer_rows: 1,
        };
        // The keys that fit depend on the width, and whether the panel is
        // there to show some of them depends on the keys' height.
        let first = layout(cols, rows, content);
        let inner = usize::from(block().content(first.window).width);
        let mut footer = self.footer(shared, current, inner, first.mode, theme);
        content.footer_rows = footer.rows();
        let mut final_layout = layout(cols, rows, content);
        if final_layout.details.is_some() != first.details.is_some()
            || final_layout.mode != first.mode
        {
            let second_inner = usize::from(block().content(final_layout.window).width);
            footer = self.footer(shared, current, second_inner, final_layout.mode, theme);
            if footer.rows() != content.footer_rows {
                content.footer_rows = footer.rows();
                final_layout = layout(cols, rows, content);
            }
        }
        self.can_split.set(final_layout.can_split);
        if final_layout.can_split && self.details_full.get() {
            self.details_full.set(false);
        }
        Frame {
            layout: final_layout,
            rows: visible,
            selected,
            panel,
            footer,
        }
    }

    /// Draws the screen on top of the editor.
    pub fn render_into_grid(&self, grid: &mut CellGrid, theme: &UiTheme) {
        if !self.open {
            return;
        }
        let (cols, rows) = (grid.width(), grid.height());
        if cols < MIN_COLS || rows < MIN_ROWS {
            render_compact_fallback(grid, "Packages", "Esc/q", theme);
            return;
        }
        let shared = lock(&self.shared);
        let frame = self.frame(&shared, cols, rows, theme);
        grid.dim(theme);
        let beside = self.beside(&frame, &shared);
        let title = Block {
            beside: &beside,
            ..block()
        };
        draw_block(grid, frame.layout.window, &title, theme);
        let selected_row = if frame.layout.mode == Mode::FullDetails {
            self.list.clear(0, 0, 0);
            None
        } else {
            self.render_list(grid, &frame, &shared, theme)
        };
        if let (Some(area), Some(panel)) = (frame.layout.details, &frame.panel) {
            let (clamped, visible_rows) =
                panel.render(grid, area, self.details_scroll.get(), theme);
            self.details_scroll.set(clamped);
            self.details_page.set(visible_rows);
        } else {
            self.details_page.set(0);
        }
        self.render_footer(grid, &frame, theme, selected_row);
    }

    /// What stands at the right of the title: the counts, the filter and how
    /// much of a long list shows.
    fn beside(&self, frame: &Frame, shared: &Shared) -> String {
        if !shared.loaded {
            return "Reading packages...".to_owned();
        }
        // What the list counts is what it shows: languages and plugins.
        let installed = self
            .listed(shared)
            .filter(|r| r.parts().iter().any(|e| e.is_installed()))
            .count();
        let updates = shared
            .entries
            .iter()
            .filter(|e| e.state == State::Outdated)
            .count();
        let plural = if updates == 1 { "" } else { "s" };
        let mut text = format!("{installed} installed, {updates} update{plural}");
        if !self.filter.is_empty() {
            let total = self.listed_count(shared);
            let _ = write!(text, "  [/{}: {}/{total}]", self.filter, frame.rows.len());
        }
        if frame.layout.mode != Mode::FullDetails
            && let Some((first, last, of)) = self.list.shown()
        {
            let _ = write!(text, "  {first}–{last} of {of}");
        }
        text
    }

    fn render_footer(
        &self,
        grid: &mut CellGrid,
        frame: &Frame,
        theme: &UiTheme,
        selected_row: Option<u16>,
    ) {
        let bg = theme.block_bg();
        let inner = block().content(frame.layout.window);
        let (left, end) = (inner.col, inner.col + inner.width);
        let top = frame.layout.footer_row;
        let bottom = frame.layout.window.row + frame.layout.window.height;
        match &frame.footer {
            Footer::Message(lines, color) => {
                for (line, row) in lines.iter().zip(top..bottom) {
                    put(
                        grid,
                        row,
                        left,
                        end,
                        line,
                        (*color, bg, CellModifiers::NONE),
                    );
                }
            }
            Footer::Keys(lines) => {
                for (line, row) in lines.iter().zip(top..bottom) {
                    put_keys(grid, (row, left), line, usize::from(inner.width), theme);
                }
            }
        }
        let last = grid.width().saturating_sub(1);
        if self.filtering {
            let clean = sanitize_text(&self.filter);
            let offset = u16::try_from(1 + display_width(clean.as_ref())).unwrap_or(u16::MAX);
            let col = left
                .saturating_add(offset)
                .min(end.saturating_sub(1))
                .min(last);
            grid.set_cursor(Some((top, col)), CursorShape::Bar);
        } else if self.confirm.is_some() {
            grid.set_cursor(Some((top, left)), CursorShape::Block);
        } else if frame.layout.mode == Mode::FullDetails
            && let Some(details) = frame.layout.details
        {
            grid.set_cursor(Some((details.row, details.col)), CursorShape::Block);
        } else {
            let row = selected_row.unwrap_or(frame.layout.list.row);
            // On the first cell of the row's text, after its blank.
            let col = left.saturating_add(u16::from(selected_row.is_some()));
            grid.set_cursor(Some((row, col)), CursorShape::Block);
        }
    }
}
