//! Terminal drawing of the picker: a palette near the top of the screen, only
//! as tall as its results. The search field comes first, then the list and the
//! keys, all in the box every list uses.

use ruvi_core::layout::Rect;
use ruvi_tui::ui::{
    Block, CellGrid, CellModifiers, Color, CursorShape, KeyHint, PluginRole, Span as Cells,
    UiTheme, draw_block, put_spans, select_block_row,
};

use super::super::file_tree::display_width;
use super::Picker;
use super::choose;
use super::source::{DisplayState, PickerSource, Role, Row};

/// Columns of a row's label, as wide as the longest one and a gap.
const LABEL_COLS: usize = 14;
/// Blank columns between a row's text and what sits at its right.
const RIGHT_GAP: usize = 2;
/// Blank columns between the list's name and its count.
const COUNT_GAP: &str = "  ";
/// Leading ellipsis shown when the input query scrolls off the left edge.
const SCROLL_ELLIPSIS: &str = "…";
/// Blank columns at each end of the search field.
const FIELD_PAD: usize = 1;
/// Columns of the palette: three fifths of the screen, within these.
const PALETTE_COLS: (u16, u16) = (64, 100);
/// The screen's rows above the palette are one in this many.
const TOP_SHARE: u16 = 10;
/// The palette never ends lower than these fifths of the screen.
const BOTTOM_FIFTHS: u16 = 4;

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
}

fn row_texts(row: &Row<'_>, theme: &UiTheme, selected: bool) -> (Text, Option<Text>) {
    let mark = if selected {
        CellModifiers::MARKED
    } else {
        CellModifiers::NONE
    };
    let style = |role: Role| {
        let (fg, bold) = match role {
            Role::Text => (theme.float_fg, selected),
            Role::Muted => (theme.plugin_fg(PluginRole::Muted), false),
            Role::Match => (theme.statusline_mode_bg, true),
            Role::Icon(kind) => (theme.file_icons.get(kind), false),
        };
        let bold = if bold {
            CellModifiers::BOLD
        } else {
            CellModifiers::NONE
        };
        (fg, bold | mark)
    };
    let mut text = Text::new();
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

/// Where the palette goes and what fits in it.
struct Palette {
    area: Rect,
    block: Block<'static>,
    /// Rows of the list itself.
    list_rows: usize,
    /// Whether a row says which part of a longer list is shown.
    more: bool,
}

/// The palette on a `cols` x `rows` screen for a list of `len` entries.
fn palette(cols: u16, rows: u16, len: usize, keys: &'static [KeyHint<'static>]) -> Palette {
    let width = (cols / 5 * 3)
        .clamp(PALETTE_COLS.0, PALETTE_COLS.1)
        .min(cols);
    let top = rows / TOP_SHARE;
    let most = (rows / 5 * BOTTOM_FIFTHS).saturating_sub(top);
    // An empty list still has a row, for why it is empty.
    let wanted = len.max(1);
    let mut block = Block {
        keys,
        airy: true,
        ..Block::default()
    };
    // On a small screen the empty rows go first, then the keys.
    let gap = |block: &Block| usize::from(block.airy);
    let around = |block: &Block| usize::from(block.size(0, 0).1) + 1 + gap(block);
    if usize::from(most) <= around(&block) {
        block.airy = false;
    }
    let room = if usize::from(most) <= around(&block) {
        block.keys = &[];
        usize::from(rows - top)
            .saturating_sub(around(&block))
            .max(1)
    } else {
        usize::from(most) - around(&block)
    };
    let more = wanted > room && room > 1;
    let list_rows = wanted.min(room - usize::from(more));
    let content = 1 + gap(&block) + list_rows + usize::from(more);
    let height = block.size(0, content).1.min(rows - top);
    let area = Rect {
        row: top,
        col: (cols - width) / 2,
        width,
        height,
    };
    Palette {
        area,
        block,
        list_rows,
        more,
    }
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
        let palette = palette(cols, rows, source.len(), keys);
        grid.dim();
        let inner = draw_block(grid, palette.area, &palette.block, theme);
        if inner.width == 0 || inner.height == 0 {
            return;
        }
        let gap = u16::from(palette.block.airy);
        let list = Rect {
            row: inner.row + 1 + gap,
            height: inner.height.saturating_sub(1 + gap),
            ..inner
        };
        self.draw_list(grid, source, theme, &palette, list);
        // Last: it places the cursor, which the list may have to leave alone.
        self.draw_field(grid, source, theme, Rect { height: 1, ..inner });
        self.draw_menu(grid, theme);
    }

    /// The search field: the query with horizontal scrolling, then the list's
    /// name and count at its right.
    fn draw_field(
        &self,
        grid: &mut CellGrid,
        source: &dyn PickerSource,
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
        let count = source.count();
        let name = source.title();
        let label = if count.is_empty() {
            name.to_owned()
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
        palette: &Palette,
        list: Rect,
    ) {
        let rows = palette.list_rows.min(usize::from(list.height));
        let len = source.len();
        let scroll = self.scroll_for(rows, len);
        // A click anywhere across the box counts for its row.
        let area = palette.area;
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
            let bg = if selected {
                select_block_row(grid, y, area, theme)
            } else {
                theme.block_bg()
            };
            let (text, right) = row_texts(row, theme, selected);
            let right_at = right.as_ref().map(|r| cols.saturating_sub(r.width));
            let limit = right_at.map_or(cols, |at| at.saturating_sub(RIGHT_GAP));
            put_spans(grid, y, list.col, &text.cells, limit, bg);
            if let (Some(right), Some(at)) = (right, right_at) {
                let col = list.col + u16::try_from(at).unwrap_or(0);
                put_spans(grid, y, col, &right.cells, right.width.min(cols), bg);
            }
            if selected && self.chooses() && !self.choosing.searching {
                grid.set_cursor(Some((y, list.col)), CursorShape::Bar);
            }
        }
        if palette.more {
            let shown = format!("{}–{} of {len}", scroll + 1, scroll + visible.len());
            let shown = [(shown, muted, CellModifiers::NONE)];
            let y = list.row + u16::try_from(rows).unwrap_or(0);
            put_spans(grid, y, list.col, &shown, cols, theme.block_bg());
        }
    }
}
