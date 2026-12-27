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
/// Minimum terminal rows required to display a usable context menu.
const MIN_MENU_ROWS: u16 = 3;
/// Minimum columns reserved for item labels before refusing to draw.
const MIN_LABEL_COLS: usize = 4;
/// Ellipsis shown when a label or group heading is truncated to fit.
const ELLIPSIS: &str = "\u{2026}";
/// Scroll indicator drawn at the top-right when items are scrolled above.
const SCROLL_UP: &str = "\u{25b2}";
/// Scroll indicator drawn at the bottom-right when more items lie below.
const SCROLL_DOWN: &str = "\u{25bc}";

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
    /// screen has room, or `0` when separators are dropped on tight screens.
    line_rows: usize,
}

impl MenuArea {
    /// Whether the menu is scrolling vertically (separators dropped and fewer
    /// rows than items).
    #[must_use]
    pub const fn is_scrolled(&self, item_count: usize) -> bool {
        self.line_rows == 0 && (self.height as usize) < item_count
    }

    /// Number of visible item rows when scrolling, or all items when unclipped.
    #[must_use]
    pub const fn visible_items(&self) -> usize {
        self.height as usize
    }

    /// The row of item `index`, counted from the menu's top, or `None` when
    /// scrolled out of view.
    fn row_of(&self, menu: &ContextMenu, index: usize) -> Option<usize> {
        if self.line_rows == 0 {
            let visible = usize::from(self.height);
            let scroll = menu.scroll_for(visible);
            if index < scroll || index >= scroll + visible {
                return None;
            }
            return Some(index - scroll);
        }
        let lines = menu.lines.iter().filter(|line| line.above <= index);
        Some(index + lines.count() * self.line_rows)
    }
}

/// Columns of the widest key.
fn key_cols(menu: &ContextMenu) -> usize {
    let widths = menu.items.iter().map(|item| key_text(item).width());
    widths.max().unwrap_or(0)
}

/// Gap between key column and label column (`0` when all keys are blank).
fn key_gap(kcols: usize) -> usize {
    if kcols > 0 { KEY_GAP } else { 0 }
}

/// Below and at the pointer, moved as needed to stay on a `cols` x `rows`
/// screen. Drops blank separator rows, then group separator lines, truncates
/// wide labels, and enables scrolling when tight. Returns `None` when the
/// screen is too small for a usable menu.
#[must_use]
pub fn context_menu_area(menu: &ContextMenu, cols: u16, rows: u16) -> Option<MenuArea> {
    if menu.items.is_empty() || rows < MIN_MENU_ROWS {
        return None;
    }
    let label = menu.items.iter().map(|item| item.label.width()).max()?;
    let kcols = key_cols(menu);
    let gap = key_gap(kcols);
    let items = kcols + gap + label;
    let names = menu.lines.iter().filter_map(|line| line.name.as_deref());
    // A name starts its line, which goes on after it.
    let named = names.map(|name| name.width() + AFTER_NAME).max();
    let desired_wide = usize::from(KEY_AT) + items.max(named.unwrap_or(0)) + RIGHT_PAD;
    let min_label = label.min(MIN_LABEL_COLS);
    let min_wide = usize::from(KEY_AT) + kcols + gap + min_label + RIGHT_PAD;
    if usize::from(cols) < min_wide {
        return None;
    }
    let width = u16::try_from(desired_wide)
        .ok()
        .map_or(cols, |w| w.min(cols));
    let tall = |line_rows: usize| {
        let height = menu.items.len() + menu.lines.len() * line_rows;
        u16::try_from(height).ok().filter(|&height| height <= rows)
    };
    let (line_rows, height) = tall(2)
        .map(|height| (2, height))
        .or_else(|| tall(1).map(|height| (1, height)))
        .or_else(|| {
            let compact = u16::try_from(menu.items.len()).unwrap_or(rows).min(rows);
            Some((0, compact))
        })?;
    Some(MenuArea {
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
    if line >= usize::from(area.height) {
        return None;
    }
    let inside = col >= area.left && col < area.left + area.width;
    if !inside {
        return None;
    }
    (0..menu.items.len()).find(|&index| area.row_of(menu, index) == Some(line))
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

/// Writes `text` from `col` up to `end`, truncating with an ellipsis when wider.
fn put_truncated(
    grid: &mut CellGrid,
    row: u16,
    col: u16,
    end: u16,
    text: &str,
    fg: Color,
    bg: Color,
) {
    let avail = usize::from(end.saturating_sub(col));
    if avail == 0 {
        return;
    }
    let clean = sanitize_text(text);
    if clean.width() <= avail {
        put(grid, row, col, end, &clean, fg, bg);
        return;
    }
    let ellipsis_w = ELLIPSIS.width();
    if avail <= ellipsis_w {
        put(grid, row, col, end, ELLIPSIS, fg, bg);
        return;
    }
    let limit = avail - ellipsis_w;
    let mut used = 0usize;
    let mut prefix = String::new();
    let mut buf = [0; 4];
    for ch in clean.chars() {
        let w = ch.encode_utf8(&mut buf).width();
        if used + w > limit {
            break;
        }
        prefix.push(ch);
        used += w;
    }
    prefix.push_str(ELLIPSIS);
    put(grid, row, col, end, &prefix, fg, bg);
}

/// Draws `menu` on top of what is in `grid`.
pub fn draw_context_menu(grid: &mut CellGrid, theme: &UiTheme, menu: &ContextMenu) {
    let Some(area) = context_menu_area(menu, grid.width(), grid.height()) else {
        return;
    };
    let end = area.left + area.width;
    let content_end = end.saturating_sub(u16::try_from(RIGHT_PAD).unwrap_or(0));
    let fill = |grid: &mut CellGrid, row: u16, bg: Color| {
        for col in area.left..end {
            put(grid, row, col, end, " ", theme.float_fg, bg);
        }
    };
    let key_at = area.left + KEY_AT;
    let kcols = key_cols(menu);
    let label_at = key_at + u16::try_from(kcols + key_gap(kcols)).unwrap_or(0);
    let (gray, bg) = (theme.gutter_fg, theme.cursorline_bg);
    for (row, _) in (area.top..).zip(0..area.height) {
        fill(grid, row, bg);
        put(grid, row, area.left, end, BAR, gray, bg);
    }
    if area.line_rows > 0 {
        for (before, line) in menu.lines.iter().enumerate() {
            // The last of the rows the line takes, below the blank one.
            let offset = line.above + (before + 1) * area.line_rows - 1;
            let row = area.top + u16::try_from(offset).unwrap_or(0);
            for col in key_at..end.saturating_sub(KEY_AT) {
                put(grid, row, col, end, LINE, gray, bg);
            }
            if let Some(name) = &line.name {
                put_truncated(
                    grid,
                    row,
                    key_at,
                    content_end,
                    &format!("{name} "),
                    gray,
                    bg,
                );
            }
        }
    }
    for (index, item) in menu.items.iter().enumerate() {
        let Some(rel_row) = area.row_of(menu, index) else {
            continue;
        };
        let row = area.top + u16::try_from(rel_row).unwrap_or(0);
        let (row_bg, bar) = if index == menu.selected {
            (theme.dialog_selected_bg, theme.statusline_mode_bg)
        } else {
            (theme.cursorline_bg, theme.gutter_fg)
        };
        fill(grid, row, row_bg);
        put(grid, row, area.left, end, BAR, bar, row_bg);
        put(
            grid,
            row,
            key_at,
            content_end,
            key_text(item),
            theme.dialog_key_fg,
            row_bg,
        );
        put_truncated(
            grid,
            row,
            label_at,
            content_end,
            &item.label,
            theme.float_fg,
            row_bg,
        );
    }
    if area.is_scrolled(menu.items.len()) {
        let visible = usize::from(area.height);
        let scroll = menu.scroll_for(visible);
        let ind_col = end.saturating_sub(1);
        if scroll > 0 {
            let top_bg = if menu.selected == scroll {
                theme.dialog_selected_bg
            } else {
                bg
            };
            put(grid, area.top, ind_col, end, SCROLL_UP, gray, top_bg);
        }
        if scroll + visible < menu.items.len() {
            let bot_row = area.top + area.height - 1;
            let bot_bg = if menu.selected == scroll + visible - 1 {
                theme.dialog_selected_bg
            } else {
                bg
            };
            put(grid, bot_row, ind_col, end, SCROLL_DOWN, gray, bot_bg);
        }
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

    #[test]
    fn compact_viewport_drops_separators_scrolls_and_truncates() {
        let mut long_menu = ContextMenu::new(
            vec![
                MenuGroup::new(None, vec![MenuItem::new("Open", "<CR>")]),
                MenuGroup::new(
                    Some("File"),
                    vec![
                        MenuItem::new("Create a very long file name here", "a"),
                        MenuItem::new("Rename", "r"),
                    ],
                ),
                MenuGroup::new(
                    Some("Clipboard"),
                    vec![
                        MenuItem::new("Copy", "c"),
                        MenuItem::new("Cut", "x"),
                        MenuItem::new("Paste", "p"),
                        MenuItem::new("Copy path", "y"),
                    ],
                ),
                MenuGroup::new(None, vec![MenuItem::new("Move to trash", "d")]),
            ],
            (0, 0),
        );

        let area = context_menu_area(&long_menu, 30, 6).expect("fits 30x6");
        assert_eq!(area.height, 6);
        assert!(area.width <= 30);
        assert!(area.is_scrolled(long_menu.items.len()));

        // Move selection to the last item and verify hit testing follows scroll.
        long_menu.selected = 7;
        long_menu.sync_scroll(area.visible_items());
        assert_eq!(
            context_menu_item_at(&long_menu, (30, 6), (area.top, area.left)),
            Some(2)
        );
        assert_eq!(
            context_menu_item_at(&long_menu, (30, 6), (area.top + 5, area.left)),
            Some(7)
        );

        let mut grid = CellGrid::new(30, 6);
        draw_context_menu(&mut grid, &UiTheme::default(), &long_menu);
        // Top row shows scroll-up indicator because scroll > 0.
        let top_last = grid
            .get(area.top, area.left + area.width - 1)
            .map(|c| grid.resolve_grapheme(&c.grapheme));
        assert_eq!(top_last, Some(SCROLL_UP));

        // Too narrow or too short refuses to open.
        assert!(context_menu_area(&long_menu, 6, 6).is_none());
        assert!(context_menu_area(&long_menu, 30, 2).is_none());
    }
}
