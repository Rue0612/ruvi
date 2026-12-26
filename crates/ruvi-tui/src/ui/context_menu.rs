//! Terminal drawing of a [`ContextMenu`] and the hit test of its items: one
//! filled block without border, a bar on its left, each key before its label
//! and, between groups, a blank row and a thin line with the group's name.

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
    /// Rows a line between groups takes: a blank one above it, when the
    /// screen has room.
    line_rows: usize,
}

impl MenuArea {
    /// The row of item `index`, counted from the menu's top.
    fn row_of(&self, menu: &ContextMenu, index: usize) -> usize {
        let lines = menu.lines.iter().filter(|line| line.above <= index);
        index + lines.count() * self.line_rows
    }
}

/// Columns of the widest key.
fn key_cols(menu: &ContextMenu) -> usize {
    let widths = menu.items.iter().map(|item| key_text(item).width());
    widths.max().unwrap_or(0)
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
    let tall = |line_rows: usize| {
        let height = menu.items.len() + menu.lines.len() * line_rows;
        u16::try_from(height).ok().filter(|&height| height <= rows)
    };
    let (line_rows, height) = tall(2)
        .map(|height| (2, height))
        .or_else(|| tall(1).map(|height| (1, height)))?;
    (width <= cols).then(|| MenuArea {
        top: menu.at.0.saturating_add(1).min(rows - height),
        left: menu.at.1.min(cols - width),
        width,
        height,
        line_rows,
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
    (0..menu.items.len()).find(|&index| inside && area.row_of(menu, index) == line)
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
    let (gray, bg) = (theme.gutter_fg, theme.cursorline_bg);
    for (row, _) in (area.top..).zip(0..area.height) {
        fill(grid, row, bg);
        put(grid, row, area.left, end, BAR, gray, bg);
    }
    for (before, line) in menu.lines.iter().enumerate() {
        // The last of the rows the line takes, below the blank one.
        let offset = line.above + (before + 1) * area.line_rows - 1;
        let row = area.top + u16::try_from(offset).unwrap_or(0);
        for col in key_at..end.saturating_sub(KEY_AT) {
            put(grid, row, col, end, LINE, gray, bg);
        }
        if let Some(name) = &line.name {
            put(grid, row, key_at, end, &format!("{name} "), gray, bg);
        }
    }
    for (index, item) in menu.items.iter().enumerate() {
        let row = area.top + u16::try_from(area.row_of(menu, index)).unwrap_or(0);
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

#[cfg(test)]
mod tests {
    use ruvi_core::overlays::MenuGroup;

    use super::*;

    fn menu() -> ContextMenu {
        let group = |name, label| MenuGroup::new(name, vec![MenuItem::new(label, "a")]);
        ContextMenu::new(
            vec![group(None, "Open"), group(Some("File"), "New")],
            (0, 0),
        )
    }

    #[test]
    fn a_blank_row_goes_above_a_line_and_takes_no_click() {
        let area = context_menu_area(&menu(), 40, 20).unwrap();
        assert_eq!(area.height, 4);
        let at = |row| context_menu_item_at(&menu(), (40, 20), (area.top + row, area.left));
        assert_eq!([at(0), at(1), at(2), at(3)], [Some(0), None, None, Some(1)]);
    }

    #[test]
    fn a_short_screen_drops_the_blank_rows_first() {
        let area = context_menu_area(&menu(), 40, 3).unwrap();
        assert_eq!(area.height, 3);
        let second = context_menu_item_at(&menu(), (40, 3), (area.top + 2, area.left));
        assert_eq!(second, Some(1));
        assert!(context_menu_area(&menu(), 40, 2).is_none());
    }
}
