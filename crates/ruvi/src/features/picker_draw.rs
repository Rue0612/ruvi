//! Terminal drawing of the picker: the search field, the list, the text of the
//! selected file when there is room for it, and the keys, all in the box every
//! list uses. [`super::layout`] says where each goes.

use ruvi_core::layout::Rect;
use ruvi_tui::ui::{
    BlockRow, CellGrid, CellModifiers, Color, CursorShape, PluginRole, Span as Cells, UiTheme,
    diagnostic_fg, diagnostic_sign, draw_block, put_spans, select_block_row,
};

use super::super::file_tree::display_width;
use super::Picker;
use super::choose;
use super::layout::{Places, places};
use super::source::{DisplayState, PickerSource, Role, Row};
use crate::config::PickerLayout;

/// Columns of a row's label, as wide as the longest one and a gap.
const LABEL_COLS: usize = 14;
/// Blank columns between a row's text and what sits at its right.
const RIGHT_GAP: usize = 2;
/// The fewest columns worth giving to what follows a row's name.
const MIN_ABOUT_COLS: usize = 6;
/// Blank columns between the list's name and its count.
const COUNT_GAP: &str = "  ";
/// Leading ellipsis shown when the input query scrolls off the left edge.
const SCROLL_ELLIPSIS: &str = "…";
/// Blank columns at each end of the search field.
const FIELD_PAD: usize = 1;
/// The pieces of a row's text, cut at `room` columns with an ellipsis.
struct Text {
    cells: Vec<Cells>,
    width: usize,
}

impl Text {
    fn new() -> Self {
        Self {
            cells: Vec::new(),
            width: 0,
        }
    }

    fn push(&mut self, text: &str, fg: Color, modifiers: CellModifiers) {
        self.width += display_width(text);
        self.cells.push((text.to_owned(), fg, modifiers));
    }

    /// Leaves out what comes after the last gap when `room` would cut it to
    /// almost nothing, such as a lone ellipsis.
    fn drop_squeezed(&mut self, room: usize) {
        let [.., (gap, ..), (about, ..)] = self.cells.as_slice() else {
            return;
        };
        let start = self.width - display_width(about);
        let is_gap = !gap.is_empty() && gap.chars().all(|c| c == ' ');
        if is_gap && self.width > room && start + MIN_ABOUT_COLS > room {
            self.width = start - display_width(gap);
            self.cells.truncate(self.cells.len() - 2);
        }
    }
}

fn row_texts(row: &Row<'_>, theme: &UiTheme, look: BlockRow) -> (Text, Option<Text>) {
    let selected = look.is_selected();
    let mark = if selected {
        CellModifiers::MARKED
    } else {
        CellModifiers::NONE
    };
    let style = |role: Role| {
        let (fg, bold) = match role {
            Role::Text => (theme.float_fg, selected),
            Role::Muted => (theme.plugin_fg(PluginRole::Muted), false),
            Role::Match => (theme.found_fg(theme.statusline_mode_bg), true),
            Role::Icon(kind) => (theme.file_icons.get(kind), false),
        };
        let bold = if bold {
            CellModifiers::BOLD
        } else {
            CellModifiers::NONE
        };
        let fg = match role {
            Role::Match => look.found_fg(fg),
            _ => look.fg(fg),
        };
        (fg, look.weight(bold | mark))
    };
    let mut text = Text::new();
    if let Some(severity) = row.severity {
        let sign = diagnostic_sign(severity, theme);
        let fg = look.fg(diagnostic_fg(severity, theme));
        text.push(&format!("{sign}  "), fg, look.weight(mark));
    }
    if let Some(label) = &row.label {
        let (fg, modifiers) = style(label.role);
        let pad = LABEL_COLS.saturating_sub(display_width(&label.text));
        text.push(&label.text, fg, modifiers);
        text.push(&" ".repeat(pad), fg, modifiers);
    }
    for span in &row.spans {
        let (fg, modifiers) = style(span.role);
        text.push(&span.text, fg, modifiers);
    }
    let right = row.right.as_ref().map(|span| {
        let (fg, modifiers) = style(span.role);
        let mut right = Text::new();
        right.push(&span.text, fg, modifiers);
        right
    });
    (text, right)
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
        let keys = if self.choosing.searching {
            choose::SEARCH_KEYS
        } else {
            source.keys()
        };
        let layout = if source.previews() {
            self.layout
        } else {
            PickerLayout::Palette
        };
        let places = places(layout, (cols, rows), source.len(), (source.title(), keys));
        grid.dim(theme);
        let inner = draw_block(grid, places.area, &places.block, theme);
        if inner.width == 0 || inner.height == 0 {
            return;
        }
        self.draw_list(grid, source, theme, &places);
        if let Some(area) = places.preview {
            self.preview.draw(grid, area, theme);
        } else {
            self.preview.not_drawn();
        }
        // Last: it places the cursor, which the list may have to leave alone.
        let name = if places.block.title.is_empty() {
            source.title()
        } else {
            ""
        };
        self.draw_field(grid, (name, source.count()), theme, places.field);
        self.draw_menu(grid, theme);
    }

    /// The search field: the query with horizontal scrolling, then the list's
    /// name, unless it is the box's title, and its count at the right.
    fn draw_field(
        &self,
        grid: &mut CellGrid,
        (name, count): (&str, String),
        theme: &UiTheme,
        field: Rect,
    ) {
        let bg = theme.float_bg;
        for col in field.col..field.col + field.width {
            grid.set_cell_with_char(
                field.row,
                col,
                ' ',
                theme.float_fg,
                bg,
                None,
                CellModifiers::NONE,
            );
        }
        let room = usize::from(field.width).saturating_sub(2 * FIELD_PAD);
        let label = if name.is_empty() || count.is_empty() {
            format!("{name}{count}")
        } else {
            format!("{name}{COUNT_GAP}{count}")
        };
        let label_width = display_width(&label);
        // The query keeps at least a few columns before the name gives way.
        let show_label = room >= label_width + 4;
        let query_room = if show_label {
            room - label_width - 1
        } else {
            room
        };
        // The cursor needs a column after the text.
        let (scrolled, tail) = visible_query_tail(&self.query, query_room.saturating_sub(1));
        let muted = theme.plugin_fg(PluginRole::Muted);
        let mut text = Vec::new();
        if scrolled {
            text.push((SCROLL_ELLIPSIS.to_owned(), muted, CellModifiers::NONE));
        }
        text.push((tail.to_owned(), theme.float_fg, CellModifiers::NONE));
        let start = field
            .col
            .saturating_add(u16::try_from(FIELD_PAD).unwrap_or(0));
        put_spans(grid, field.row, start, &text, query_room, bg);
        if show_label {
            let at = u16::try_from(room - label_width).unwrap_or(0);
            let label = [(label, muted, CellModifiers::NONE)];
            put_spans(grid, field.row, start + at, &label, label_width, bg);
        }
        // A list ready to choose has the cursor on its row until `/`.
        if !self.chooses() || self.choosing.searching {
            let used = usize::from(scrolled) + display_width(tail);
            let cursor = u16::try_from(used.min(query_room)).unwrap_or(0);
            grid.set_cursor(Some((field.row, start + cursor)), CursorShape::Bar);
        }
    }

    fn draw_list(
        &self,
        grid: &mut CellGrid,
        source: &dyn PickerSource,
        theme: &UiTheme,
        places: &Places<'_>,
    ) {
        let list = places.list;
        let rows = usize::from(list.height);
        let len = source.len();
        let scroll = self.scroll_for(rows, len);
        // A click anywhere across the row counts for it.
        let area = places.row;
        self.choosing
            .list
            .set((list.row, area.col, usize::from(area.width), rows));
        let cols = usize::from(list.width);
        let muted = theme.plugin_fg(PluginRole::Muted);
        let visible = source.rows(scroll..scroll + rows, &self.query);
        if visible.is_empty() {
            let message = empty_state_message(source.display_state(&self.query), &self.query);
            let message = [(message, muted, CellModifiers::NONE)];
            if rows > 0 {
                put_spans(grid, list.row, list.col, &message, cols, theme.block_bg());
            }
            return;
        }
        for (vis, row) in visible.iter().enumerate() {
            let y = list.row + u16::try_from(vis).unwrap_or(0);
            let selected = scroll + vis == self.selected;
            let look = if selected {
                select_block_row(grid, y, area, theme)
            } else {
                BlockRow::plain(theme.block_bg())
            };
            let (mut text, right) = row_texts(row, theme, look);
            let right_at = right.as_ref().map(|r| cols.saturating_sub(r.width));
            let limit = right_at.map_or(cols, |at| at.saturating_sub(RIGHT_GAP));
            text.drop_squeezed(limit);
            put_spans(grid, y, list.col, &text.cells, limit, look.bg);
            if let (Some(right), Some(at)) = (right, right_at) {
                let col = list.col + u16::try_from(at).unwrap_or(0);
                put_spans(grid, y, col, &right.cells, right.width.min(cols), look.bg);
            }
            if selected && self.chooses() && !self.choosing.searching {
                grid.set_cursor(Some((y, list.col)), CursorShape::Bar);
            }
        }
        if places.more {
            let shown = format!("{}–{} of {len}", scroll + 1, scroll + visible.len());
            let shown = [(shown, muted, CellModifiers::NONE)];
            let y = list.row + u16::try_from(rows).unwrap_or(0);
            put_spans(grid, y, list.col, &shown, cols, theme.block_bg());
        }
    }
}
