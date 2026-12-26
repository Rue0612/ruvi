//! Terminal drawing of a [`ContextMenu`] and the hit test of its items: one
//! filled block without border, a bar on its left, each key before its label
//! and a thin line between groups.

use ruvi_core::overlays::{ContextMenu, MenuItem};
use unicode_width::UnicodeWidthStr;

use super::{CellGrid, CellModifiers, Color, UiTheme, sanitize_text};

/// The bar on the left, accented on the highlighted item.
const BAR: &str = "\u{258e}";
/// The line between groups.
const LINE: &str = "\u{2500}";
/// What `<CR>` shows as.
const ENTER_GLYPH: &str = "\u{23ce}";
/// Columns before a key: the bar and a blank.
const KEY_AT: u16 = 2;
/// Columns between a key and its label.
const KEY_GAP: usize = 2;
/// Blank columns at the right.
const RIGHT_PAD: usize = 2;
/// Columns of blank and line left after a group's name.
const AFTER_NAME: usize = 3;

fn key_text(item: &MenuItem) -> &str {
    if item.key == "<CR>" {
        ENTER_GLYPH
    } else {
        &item.key
    }
}

/// Where a menu is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuArea {
    pub top: u16,
    pub left: u16,
    pub width: u16,
    pub height: u16,
}

/// Columns of the widest key.
fn key_cols(menu: &ContextMenu) -> usize {
    let widths = menu.items.iter().map(|item| key_text(item).width());
    widths.max().unwrap_or(0)
}

/// The row of item `index`, counted from the menu's top.
fn row_of(menu: &ContextMenu, index: usize) -> usize {
    index + menu.lines.iter().filter(|line| line.above <= index).count()
}

/// Below and at the pointer, moved as needed to stay on a `cols` x `rows`
/// screen. `None` when the screen is too small for it.
#[must_use]
pub fn context_menu_area(menu: &ContextMenu, cols: u16, rows: u16) -> Option<MenuArea> {
    let label = menu.items.iter().map(|item| item.label.width()).max()?;
    let items = key_cols(menu) + KEY_GAP + label;
    let names = menu.lines.iter().filter_map(|line| line.name.as_deref());
    // A name starts its line, which goes on after it.
    let named = names.map(|name| name.width() + AFTER_NAME).max();
    let wide = usize::from(KEY_AT) + items.max(named.unwrap_or(0)) + RIGHT_PAD;
    let width = u16::try_from(wide).ok()?;
    let height = u16::try_from(menu.items.len() + menu.lines.len()).ok()?;
    (width <= cols && height <= rows).then(|| MenuArea {
        top: menu.at.0.saturating_add(1).min(rows - height),
        left: menu.at.1.min(cols - width),
        width,
        height,
    })
}

/// The item at screen position `(row, col)`.
#[must_use]
pub fn context_menu_item_at(
    menu: &ContextMenu,
    (cols, rows): (u16, u16),
    (row, col): (u16, u16),
) -> Option<usize> {
    let area = context_menu_area(menu, cols, rows)?;
    let line = usize::from(row.checked_sub(area.top)?);
    let inside = col >= area.left && col < area.left + area.width;
    (0..menu.items.len()).find(|&index| inside && row_of(menu, index) == line)
}

/// Writes `text` from `col`, stopping before `end`.
fn put(grid: &mut CellGrid, row: u16, col: u16, end: u16, text: &str, fg: Color, bg: Color) {
    let mut col = col;
    let mut buf = [0; 4];
    for ch in sanitize_text(text).chars() {
        let width = u16::try_from(ch.encode_utf8(&mut buf).width()).unwrap_or(0);
        if col + width > end {
            break;
        }
        grid.set_cell_with_char(row, col, ch, fg, bg, None, CellModifiers::NONE);
        col += width;
    }
}

/// Draws `menu` on top of what is in `grid`.
pub fn draw_context_menu(grid: &mut CellGrid, theme: &UiTheme, menu: &ContextMenu) {
    let Some(area) = context_menu_area(menu, grid.width(), grid.height()) else {
        return;
    };
    let end = area.left + area.width;
    let fill = |grid: &mut CellGrid, row: u16, bg: Color| {
        for col in area.left..end {
            put(grid, row, col, end, " ", theme.float_fg, bg);
        }
    };
    let key_at = area.left + KEY_AT;
    let label_at = key_at + u16::try_from(key_cols(menu) + KEY_GAP).unwrap_or(0);
    for (row, _) in (area.top..).zip(0..area.height) {
        fill(grid, row, theme.cursorline_bg);
        put(
            grid,
            row,
            area.left,
            end,
            BAR,
            theme.gutter_fg,
            theme.cursorline_bg,
        );
        for col in key_at..end.saturating_sub(KEY_AT) {
            put(
                grid,
                row,
                col,
                end,
                LINE,
                theme.gutter_fg,
                theme.cursorline_bg,
            );
        }
    }
    for (before, line) in menu.lines.iter().enumerate() {
        if let Some(name) = &line.name {
            let row = area.top + u16::try_from(line.above + before).unwrap_or(0);
            let text = format!("{name} ");
            put(
                grid,
                row,
                key_at,
                end,
                &text,
                theme.gutter_fg,
                theme.cursorline_bg,
            );
        }
    }
    for (index, item) in menu.items.iter().enumerate() {
        let row = area.top + u16::try_from(row_of(menu, index)).unwrap_or(0);
        let (bg, bar) = if index == menu.selected {
            (theme.dialog_selected_bg, theme.statusline_mode_bg)
        } else {
            (theme.cursorline_bg, theme.gutter_fg)
        };
        fill(grid, row, bg);
        put(grid, row, area.left, end, BAR, bar, bg);
        put(
            grid,
            row,
            key_at,
            end,
            key_text(item),
            theme.dialog_key_fg,
            bg,
        );
        put(grid, row, label_at, end, &item.label, theme.float_fg, bg);
    }
}
