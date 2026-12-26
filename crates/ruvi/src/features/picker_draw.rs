//! Terminal drawing of the picker.

use ruvi_tui::ui::{
    CellGrid, CellModifiers, Color, CursorShape, UiTheme, draw_rounded_box, draw_selection_marker,
};

use super::super::file_tree::{display_width, write_sanitized_graphemes};
use super::Picker;
use super::choose;
use super::source::{DisplayState, PickerSource, Role, Row};

/// Columns of a row's label, as wide as the longest one and a gap.
const LABEL_COLS: usize = 14;
/// Blank columns between a row's text and what sits at its right.
const RIGHT_GAP: usize = 2;
/// Leading ellipsis shown when the input query scrolls off the left edge.
const SCROLL_ELLIPSIS: &str = "…";
/// Left indentation for empty/loading state messages in the list area.
const EMPTY_STATE_INDENT: usize = 2;

/// One line of the float that is being written.
struct Line<'g> {
    grid: &'g mut CellGrid,
    row: u16,
    base_col: u16,
    bg: Color,
}

impl Line<'_> {
    /// Writes `text` from the column `from`, cut at `to`; returns the column
    /// after it.
    fn put(&mut self, from: usize, to: usize, text: &str, fg: Color, bold: bool) -> usize {
        let modifiers = if bold {
            CellModifiers::BOLD
        } else {
            CellModifiers::NONE
        };
        write_sanitized_graphemes(
            self.grid,
            self.row,
            self.base_col,
            from,
            to,
            text,
            fg,
            self.bg,
            modifiers,
        )
    }

    fn row(&mut self, row: &Row<'_>, theme: &UiTheme, cols: usize, selected: bool) {
        let style = |role: Role| match role {
            Role::Text => (theme.float_fg, selected),
            Role::Muted => (theme.gutter_fg, false),
            Role::Match => (theme.statusline_mode_bg, true),
            Role::Icon(kind) => (theme.file_icons.get(kind), false),
        };
        let right_at = row
            .right
            .as_ref()
            .map(|s| cols.saturating_sub(display_width(&s.text)));
        let limit = right_at.map_or(cols, |at| at.saturating_sub(RIGHT_GAP));
        let mut off = 0;
        if let Some(label) = &row.label {
            let (fg, bold) = style(label.role);
            self.put(0, cols, &label.text, fg, bold);
            off = LABEL_COLS;
        }
        for span in &row.spans {
            let (fg, bold) = style(span.role);
            let next = self.put(off, limit, &span.text, fg, bold);
            // Nothing of it fit: what follows must not fill the gap.
            if next == off && display_width(&span.text) > 0 {
                break;
            }
            off = next;
        }
        if let (Some(right), Some(at)) = (&row.right, right_at) {
            let (fg, bold) = style(right.role);
            self.put(at, cols, &right.text, fg, bold);
        }
    }
}

/// Rows of a fitted float besides its list: borders, input and footer.
const FITTED_CHROME: u16 = 4;
/// Rows left under a fitted float, for the statusline and command line.
const FITTED_BOTTOM: u16 = 2;
/// Columns of a fitted float, enough for its footer.
const FITTED_COLS: (u16, u16) = (64, 80);

/// A float along the bottom, no taller than `entries` need and two fifths of
/// the screen.
fn fitted_geometry(cols: u16, rows: u16, entries: usize) -> (u16, u16, u16, u16) {
    let width = (cols / 5 * 3).clamp(FITTED_COLS.0, FITTED_COLS.1).min(cols);
    let most = (rows / 5 * 2).max(FITTED_CHROME + 2);
    let height = u16::try_from(entries)
        .unwrap_or(u16::MAX)
        .saturating_add(FITTED_CHROME)
        .min(most)
        .min(rows);
    let top = rows.saturating_sub(height + FITTED_BOTTOM);
    (top, (cols - width) / 2, width, height)
}

fn geometry(cols: u16, rows: u16) -> (u16, u16, u16, u16) {
    let width = (u32::from(cols) * 80 / 100)
        .clamp(20, 120)
        .min(u32::from(cols)) as u16;
    let height = (u32::from(rows) * 80 / 100)
        .clamp(6, 40)
        .min(u32::from(rows)) as u16;
    (
        rows.saturating_sub(height) / 2,
        cols.saturating_sub(width) / 2,
        width,
        height,
    )
}

/// Returns `(scrolled, visible_tail)` fitting within `max_cols` display columns.
/// When `scrolled` is `true`, one column is reserved for the leading `…`.
fn visible_query_tail(query: &str, max_cols: usize) -> (bool, &str) {
    if display_width(query) <= max_cols {
        return (false, query);
    }
    if max_cols == 0 {
        return (false, "");
    }
    if max_cols == 1 {
        return (true, "");
    }
    let budget = max_cols - 1;
    let mut start = query.len();
    for (idx, ch) in query.char_indices().rev() {
        if display_width(&query[idx..]) > budget {
            break;
        }
        if display_width(&query[idx..idx + ch.len_utf8()]) > 0 {
            start = idx;
        }
    }
    (true, &query[start..])
}

fn empty_state_message(state: DisplayState, query: &str) -> String {
    match state {
        DisplayState::Indexing => "Indexing files...".to_owned(),
        DisplayState::Searching => "Searching...".to_owned(),
        DisplayState::IdlePrompt => "Type to search project files".to_owned(),
        DisplayState::Empty(msg) => msg.to_owned(),
        DisplayState::Ready => {
            if query.is_empty() {
                "No items".to_owned()
            } else {
                format!("No matches for \"{query}\"")
            }
        }
    }
}

impl Picker {
    /// Draws the picker into `grid`.
    pub fn render_into_grid(&self, grid: &mut CellGrid, theme: &UiTheme) {
        let Some(source) = self.source.as_deref() else {
            return;
        };
        let (cols, rows) = (grid.width(), grid.height());
        if cols < 8 || rows < 4 {
            return;
        }
        let (top, left, width, height) = match source.fitted_rows() {
            Some(entries) => fitted_geometry(cols, rows, entries),
            None => geometry(cols, rows),
        };
        draw_rounded_box(
            grid,
            top,
            left,
            width,
            height,
            Some(source.title()),
            theme.float_border_fg,
            theme.float_bg,
        );
        let inner_cols = usize::from(width.saturating_sub(2));
        let inner_rows = usize::from(height.saturating_sub(2));
        if inner_cols == 0 || inner_rows < 2 {
            return;
        }
        let input = Line {
            grid: &mut *grid,
            row: top + 1,
            base_col: left + 1,
            bg: theme.float_bg,
        };
        self.draw_input(input, source, theme, inner_cols);
        let show_footer = inner_rows >= 3;
        let list_rows = if show_footer {
            inner_rows - 2
        } else {
            inner_rows - 1
        };
        self.draw_list(
            grid,
            source,
            theme,
            (top + 2, left + 1),
            (inner_cols, list_rows),
        );
        if show_footer {
            let footer_row = top + height - 2;
            let footer = Line {
                grid: &mut *grid,
                row: footer_row,
                base_col: left + 1,
                bg: theme.float_bg,
            };
            self.draw_footer(footer, source, theme, inner_cols);
        }
        self.draw_menu(grid, theme);
    }

    /// `> query` with horizontal scrolling, the match count on the right, and the cursor.
    fn draw_input(
        &self,
        mut line: Line<'_>,
        source: &dyn PickerSource,
        theme: &UiTheme,
        cols: usize,
    ) {
        // A list ready to choose has no input line until `/`.
        let typing = !self.chooses() || self.choosing.searching || !self.query.is_empty();
        let prompt = if typing { "> " } else { "  " };
        let after_prompt = line.put(0, cols, prompt, theme.float_title_fg, true);
        let count = source.count();
        let count_w = display_width(&count);
        let show_count = count_w > 0 && cols >= after_prompt + count_w + 4;
        let query_limit = if show_count {
            cols - count_w - 1
        } else {
            cols.saturating_sub(1).max(after_prompt)
        };
        let avail = query_limit.saturating_sub(after_prompt);
        let (scrolled, tail) = visible_query_tail(&self.query, avail);
        let text_start = if scrolled {
            line.put(
                after_prompt,
                query_limit,
                SCROLL_ELLIPSIS,
                theme.gutter_fg,
                false,
            )
        } else {
            after_prompt
        };
        let query_end = line.put(text_start, query_limit, tail, theme.float_fg, false);
        if show_count {
            line.put(cols - count_w, cols, &count, theme.gutter_fg, false);
        }
        let cursor = u16::try_from(query_end.min(cols.saturating_sub(1))).unwrap_or(0);
        let shown = (!self.chooses() || self.choosing.searching)
            .then_some((line.row, line.base_col + cursor));
        line.grid.set_cursor(shown, CursorShape::Bar);
    }

    fn draw_list(
        &self,
        grid: &mut CellGrid,
        source: &dyn PickerSource,
        theme: &UiTheme,
        (top, base_col): (u16, u16),
        (cols, rows): (usize, usize),
    ) {
        let scroll = self.scroll_for(rows, source.len());
        self.choosing.list.set((top, base_col, cols, rows));
        let visible = source.rows(scroll..scroll + rows, &self.query);
        if visible.is_empty() {
            if rows > 0 {
                let message = empty_state_message(source.display_state(&self.query), &self.query);
                let mut line = Line {
                    grid,
                    row: top,
                    base_col,
                    bg: theme.float_bg,
                };
                let indent = EMPTY_STATE_INDENT.min(cols.saturating_sub(1));
                line.put(indent, cols, &message, theme.gutter_fg, false);
            }
            return;
        }
        let selected_idx = self.selected;
        for (vis, row) in visible.iter().enumerate() {
            let y = top.saturating_add(u16::try_from(vis).unwrap_or(0));
            let selected = scroll + vis == selected_idx;
            let bg = if selected {
                theme.cursorline_bg
            } else {
                theme.float_bg
            };
            for off in 0..cols {
                let c = base_col.saturating_add(u16::try_from(off).unwrap_or(u16::MAX));
                grid.set_cell_with_char(y, c, ' ', theme.float_fg, bg, None, CellModifiers::NONE);
            }
            let marker_w = draw_selection_marker(grid, y, base_col, cols, selected, bg, theme);
            let mut line = Line {
                grid: &mut *grid,
                row: y,
                base_col: base_col.saturating_add(u16::try_from(marker_w).unwrap_or(0)),
                bg,
            };
            line.row(row, theme, cols.saturating_sub(marker_w), selected);
        }
    }

    fn draw_footer(
        &self,
        mut line: Line<'_>,
        source: &dyn PickerSource,
        theme: &UiTheme,
        cols: usize,
    ) {
        let text = if self.choosing.searching {
            choose::SEARCH_FOOTER
        } else {
            source.footer()
        };
        line.put(0, cols, text, theme.gutter_fg, false);
    }
}
