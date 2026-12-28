//! Terminal drawing of a [`ContextMenu`] and the hit test of its items: one
//! filled block without border, a bar on its left, a selection marker on the
//! active row, each key before its label and, between groups, a blank row and
//! a thin line with the group's name.

use ruvi_core::overlays::{ContextMenu, MenuItem};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::{
    CellGrid, CellModifiers, Color, CursorShape, SELECTION_GLYPH, SELECTION_MARKER_WIDTH, UiTheme,
    draw_selection_marker, sanitize_text,
};

/// The bar on the left of the menu panel.
const BAR: &str = "\u{258e}";
/// The line between groups.
const LINE: &str = "\u{2500}";
/// What `<CR>` shows as.
const ENTER_GLYPH: &str = "\u{23ce}";
/// Marks truncated labels or group names.
const ELLIPSIS: &str = "\u{2026}";
/// Indicates additional rows scrolled above the visible window.
const ARROW_UP: &str = "\u{25b2}";
/// Indicates additional rows scrolled below the visible window.
const ARROW_DOWN: &str = "\u{25bc}";
/// Minimum viewport width required to render a context menu.
const MIN_WIDTH: u16 = 6;
/// Minimum viewport height required to render a context menu.
const MIN_HEIGHT: u16 = 1;
/// Columns before the selection marker: the bar and a blank.
const MARKER_AT: u16 = 2;
/// Columns before a key: bar, blank, and selection marker (`❯ `).
const KEY_AT: u16 = 4;
/// Columns between a key and its label.
const KEY_GAP: usize = 2;
/// Blank columns at the right.
const RIGHT_PAD: usize = 2;
/// Columns of blank and line left after a group's name.
const AFTER_NAME: usize = 3;

#[derive(Clone, Copy)]
struct CellStyle {
    fg: Color,
    bg: Color,
    modifiers: CellModifiers,
}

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
    /// First virtual row visible at `top`.
    first_row: usize,
    /// Total virtual rows across all items and group dividers.
    total_rows: usize,
}

impl MenuArea {
    /// Number of visible rows in the menu viewport.
    #[must_use]
    pub const fn visible_items(&self) -> usize {
        self.height as usize
    }

    /// The virtual row of item `index`, counted from the top of the full menu.
    fn row_of(&self, menu: &ContextMenu, index: usize) -> usize {
        let lines = menu.lines.iter().filter(|line| line.above <= index);
        index + lines.count() * self.line_rows
    }

    /// Screen row for a virtual row `vrow`, if visible inside the viewport.
    fn screen_row(&self, vrow: usize) -> Option<u16> {
        let offset = vrow.checked_sub(self.first_row)?;
        let offset = u16::try_from(offset).ok()?;
        (offset < self.height).then_some(self.top + offset)
    }

    const fn has_above(&self) -> bool {
        self.first_row > 0
    }

    fn has_below(&self) -> bool {
        self.first_row + usize::from(self.height) < self.total_rows
    }
}

/// Columns of the widest key.
fn key_cols(menu: &ContextMenu) -> usize {
    let widths = menu.items.iter().map(|item| key_text(item).width());
    widths.max().unwrap_or(0)
}

/// Gap between key column and label column (`0` when all keys are blank).
const fn key_gap(kcols: usize) -> usize {
    if kcols > 0 { KEY_GAP } else { 0 }
}

/// Below and at the pointer, clamped and scrolled as needed to stay on a
/// `cols` x `rows` screen. `None` when the menu is empty or the screen is below
/// the minimum renderable dimensions (`6` columns by `1` row).
#[must_use]
pub fn context_menu_area(menu: &ContextMenu, cols: u16, rows: u16) -> Option<MenuArea> {
    if menu.items.is_empty() || cols < MIN_WIDTH || rows < MIN_HEIGHT {
        return None;
    }
    let label = menu
        .items
        .iter()
        .map(|item| sanitize_text(&item.label).width())
        .max()?;
    let kcols = key_cols(menu);
    let items_wide = usize::from(KEY_AT) + kcols + key_gap(kcols) + label;
    let names = menu.lines.iter().filter_map(|line| line.name.as_deref());
    let named_wide = names
        .map(|name| usize::from(MARKER_AT) + sanitize_text(name).width() + AFTER_NAME)
        .max()
        .unwrap_or(0);
    let wide = items_wide.max(named_wide) + RIGHT_PAD;
    let width = u16::try_from(wide).unwrap_or(u16::MAX).min(cols);

    let full_two = menu.items.len() + menu.lines.len() * 2;
    let line_rows = if full_two <= usize::from(rows) { 2 } else { 1 };
    let total_rows = menu.items.len() + menu.lines.len() * line_rows;
    let visible = total_rows.min(usize::from(rows));
    let height = u16::try_from(visible).ok()?;

    let selected = menu.selected.min(menu.items.len() - 1);
    let selected_vrow = selected
        + menu
            .lines
            .iter()
            .filter(|line| line.above <= selected)
            .count()
            * line_rows;
    let first_row = (selected_vrow + 1).saturating_sub(visible);
    Some(MenuArea {
        top: menu.at.0.saturating_add(1).min(rows - height),
        left: menu.at.1.min(cols - width),
        width,
        height,
        line_rows,
        first_row,
        total_rows,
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
    let offset = row.checked_sub(area.top)?;
    if offset >= area.height || col < area.left || col >= area.left + area.width {
        return None;
    }
    let vrow = area.first_row + usize::from(offset);
    (0..menu.items.len()).find(|&index| area.row_of(menu, index) == vrow)
}

/// Writes `text` from `col`, stopping before `end` and appending `…` when
/// truncated. Honors grapheme clusters and double-width cells.
fn put_truncated(
    grid: &mut CellGrid,
    row: u16,
    col: u16,
    end: u16,
    text: &str,
    style: CellStyle,
) -> u16 {
    let max = usize::from(end.saturating_sub(col));
    if max == 0 {
        return col;
    }
    let clean = sanitize_text(text);
    let total: usize = clean.graphemes(true).map(UnicodeWidthStr::width).sum();
    let truncated = total > max;
    let limit = if truncated {
        max.saturating_sub(ELLIPSIS.width())
    } else {
        max
    };
    let mut used = 0usize;
    for g in clean.graphemes(true) {
        let gw = g.width();
        if gw == 0 {
            continue;
        }
        if used + gw > limit {
            break;
        }
        let c = col.saturating_add(u16::try_from(used).unwrap_or(u16::MAX));
        grid.set_cell(row, c, g, style.fg, style.bg, None, style.modifiers);
        if gw == 2 {
            grid.set_continuation(row, c + 1, style.fg, style.bg, None, style.modifiers);
        }
        used += gw;
    }
    if truncated {
        let c = col.saturating_add(u16::try_from(used).unwrap_or(u16::MAX));
        grid.set_cell(row, c, ELLIPSIS, style.fg, style.bg, None, style.modifiers);
        used += ELLIPSIS.width();
    }
    col.saturating_add(u16::try_from(used).unwrap_or(u16::MAX))
}

fn fill_row(grid: &mut CellGrid, row: u16, area: MenuArea, fg: Color, style: CellStyle) {
    let end = area.left + area.width;
    for col in area.left..end {
        grid.set_cell_with_char(row, col, ' ', style.fg, style.bg, None, style.modifiers);
    }
    grid.set_cell(row, area.left, BAR, fg, style.bg, None, style.modifiers);
}

fn row_text_end(area: MenuArea, row: u16) -> u16 {
    let end = area.left + area.width;
    let is_top = row == area.top;
    let is_bottom = row == area.top + area.height - 1;
    let reserve = u16::from(is_top && area.has_above()) + u16::from(is_bottom && area.has_below());
    end.saturating_sub(reserve)
}

fn draw_dividers(grid: &mut CellGrid, theme: &UiTheme, menu: &ContextMenu, area: MenuArea) {
    let marker_col = area.left + MARKER_AT;
    let end = area.left + area.width;
    let line_style = CellStyle {
        fg: theme.float_border_fg,
        bg: theme.float_bg,
        modifiers: CellModifiers::NONE,
    };
    let title_style = CellStyle {
        fg: theme.float_title_fg,
        bg: theme.float_bg,
        modifiers: CellModifiers::NONE,
    };
    for (before, line) in menu.lines.iter().enumerate() {
        let vrow = line.above + (before + 1) * area.line_rows - 1;
        let Some(row) = area.screen_row(vrow) else {
            continue;
        };
        let text_end = row_text_end(area, row);
        let rule_end = end.saturating_sub(MARKER_AT).min(text_end);
        for col in marker_col..rule_end {
            grid.set_cell(
                row,
                col,
                LINE,
                line_style.fg,
                line_style.bg,
                None,
                line_style.modifiers,
            );
        }
        if let Some(name) = &line.name {
            let after = put_truncated(grid, row, marker_col, text_end, name, title_style);
            if after < rule_end {
                grid.set_cell_with_char(
                    row,
                    after,
                    ' ',
                    title_style.fg,
                    title_style.bg,
                    None,
                    CellModifiers::NONE,
                );
            }
        }
    }
}

fn draw_overflow_indicators(
    grid: &mut CellGrid,
    theme: &UiTheme,
    area: MenuArea,
    selected_row: Option<u16>,
) {
    let end = area.left + area.width;
    let style_for = |row: u16| {
        if selected_row == Some(row) {
            (
                theme.dialog_selected_bg,
                CellModifiers::BOLD | CellModifiers::MARKED,
            )
        } else {
            (theme.float_bg, CellModifiers::NONE)
        }
    };
    if area.height == 1 && area.has_above() && area.has_below() {
        let (bg, mods) = style_for(area.top);
        grid.set_cell(
            area.top,
            end.saturating_sub(2),
            ARROW_UP,
            theme.float_border_fg,
            bg,
            None,
            mods,
        );
        grid.set_cell(
            area.top,
            end.saturating_sub(1),
            ARROW_DOWN,
            theme.float_border_fg,
            bg,
            None,
            mods,
        );
        return;
    }
    if area.has_above() {
        let (bg, mods) = style_for(area.top);
        grid.set_cell(
            area.top,
            end.saturating_sub(1),
            ARROW_UP,
            theme.float_border_fg,
            bg,
            None,
            mods,
        );
    }
    if area.has_below() {
        let bottom = area.top + area.height - 1;
        let (bg, mods) = style_for(bottom);
        grid.set_cell(
            bottom,
            end.saturating_sub(1),
            ARROW_DOWN,
            theme.float_border_fg,
            bg,
            None,
            mods,
        );
    }
}

/// Draws `menu` on top of what is in `grid`.
pub fn draw_context_menu(grid: &mut CellGrid, theme: &UiTheme, menu: &ContextMenu) {
    let Some(area) = context_menu_area(menu, grid.width(), grid.height()) else {
        return;
    };
    let marker_col = area.left + MARKER_AT;
    let key_at = area.left + KEY_AT;
    let kcols = key_cols(menu);
    let label_at = key_at.saturating_add(u16::try_from(kcols + key_gap(kcols)).unwrap_or(0));

    let base_fill = CellStyle {
        fg: theme.float_fg,
        bg: theme.float_bg,
        modifiers: CellModifiers::NONE,
    };
    for row in area.top..area.top + area.height {
        fill_row(grid, row, area, theme.float_border_fg, base_fill);
    }
    draw_dividers(grid, theme, menu, area);

    let mut selected_row = None;
    for (index, item) in menu.items.iter().enumerate() {
        let Some(row) = area.screen_row(area.row_of(menu, index)) else {
            continue;
        };
        let selected = index == menu.selected;
        let (bg, row_mods, text_mods) = if selected {
            selected_row = Some(row);
            (
                theme.dialog_selected_bg,
                CellModifiers::MARKED,
                CellModifiers::BOLD | CellModifiers::MARKED,
            )
        } else {
            (theme.float_bg, CellModifiers::NONE, CellModifiers::NONE)
        };
        fill_row(
            grid,
            row,
            area,
            theme.float_border_fg,
            CellStyle {
                fg: theme.float_fg,
                bg,
                modifiers: row_mods,
            },
        );
        let text_end = row_text_end(area, row);
        let marker_room = usize::from(text_end.saturating_sub(marker_col));
        let reserved =
            draw_selection_marker(grid, row, marker_col, marker_room, selected, bg, theme);
        if selected && reserved > 0 {
            grid.set_cell(
                row,
                marker_col,
                SELECTION_GLYPH,
                theme.dialog_key_fg,
                bg,
                None,
                text_mods,
            );
            if reserved >= SELECTION_MARKER_WIDTH {
                grid.set_cell_with_char(
                    row,
                    marker_col + 1,
                    ' ',
                    theme.dialog_key_fg,
                    bg,
                    None,
                    row_mods,
                );
            }
        }
        put_truncated(
            grid,
            row,
            key_at,
            text_end,
            key_text(item),
            CellStyle {
                fg: theme.dialog_key_fg,
                bg,
                modifiers: text_mods,
            },
        );
        if label_at < text_end {
            put_truncated(
                grid,
                row,
                label_at,
                text_end,
                &item.label,
                CellStyle {
                    fg: theme.float_fg,
                    bg,
                    modifiers: text_mods,
                },
            );
        }
    }

    draw_overflow_indicators(grid, theme, area, selected_row);
    if let Some(row) = selected_row {
        grid.set_cursor(Some((row, marker_col)), CursorShape::Block);
    }
}

#[cfg(test)]
#[path = "context_menu_tests.rs"]
mod tests;
