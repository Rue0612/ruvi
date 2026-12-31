//! Where the parts of a home tab go and how they are drawn (decision 0041):
//! the logo, the text box or the menu in the same place, a message, and the
//! keys. Everything is centered; what does not fit goes, the logo first.

use std::borrow::Cow;

use ruvi_core::display_map::char_display_width;
use ruvi_core::layout::Rect;
use ruvi_protocols::plugin::{HomeItem, HomeItemKind, Span, Style};
use ruvi_tui::ui::docked_input::{docked_input_rows, render_docked_input};
use ruvi_tui::ui::{
    BlockRow, CellGrid, CellModifiers, CellStyle, Color, CursorShape, UiTheme, sanitize_text,
    select_block_row,
};

use super::docked::DockedInput;
use super::home::{home_color, line_width};
use super::home_tab::HomeTab;
use super::key_name::key_name;
use super::view_style::span_cell;

/// Widest the text box and the menu get.
const BLOCK_WIDTH: u16 = 64;
/// Columns between the edges of the block and its text.
const PAD: u16 = 2;
/// Rows of the box around its text: a blank row above and below, a blank
/// row and the status under the text.
const BOX_FRAME_ROWS: u16 = 4;
/// Rows of the box with one row of text. The block starts where this one
/// would, so it stays put while the text grows or the menu shows.
const BASE_ROWS: u16 = BOX_FRAME_ROWS + 1;
/// Most rows a message takes.
const MESSAGE_ROWS: usize = 3;
/// Columns between the menu's keys and their names.
const KEY_COLUMN: usize = 4;
/// Columns between two hints.
const HINT_GAP: usize = 3;
/// The bar on the left of the box and of the selected line.
const BAR: &str = "▎";
/// How Ruvi names the key that leaves the box.
const LEAVE_HINT: (&str, &str) = ("Esc", "menu");

/// What a click in the home is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HomeHit {
    /// The text box.
    Box,
    /// A menu line.
    Line(usize),
}

/// Everything one frame of the home shows.
#[derive(Debug)]
pub(crate) struct Shown<'a> {
    pub(crate) home: &'a HomeTab,
    pub(crate) input: Option<&'a DockedInput>,
    /// The keys named under the menu.
    pub(crate) hints: &'a [(String, &'static str)],
    /// How many blocks wait for the user, in every chat.
    pub(crate) pending: usize,
}

/// Where the parts of a home go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HomeLayout {
    area: Rect,
    /// The first row of the logo, when it fits.
    logo: Option<u16>,
    /// The text box or the menu.
    block: Rect,
    /// Whether the menu shows instead of the box.
    menu: bool,
    /// The first menu line shown.
    first: usize,
    /// The message, wrapped, under the block.
    message: Vec<String>,
}

/// Columns the box's text may use in `block`.
const fn text_width(block_width: u16) -> u16 {
    block_width.saturating_sub(2 * PAD)
}

/// Rows from the block to the keys: the message, if any, and a blank row.
/// The box ends in a blank row and the menu doesn't, so it needs one more
/// before the message.
fn keys_offset(message: &[String], menu: bool) -> u16 {
    let rows = u16::try_from(message.len()).unwrap_or(0);
    rows + 1 + u16::from(menu && rows > 0)
}

/// `text` on rows of at most `width` columns, broken at spaces.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let clean = sanitize_text(text).into_owned();
    let mut rows = vec![String::new()];
    let mut used = 0;
    for word in clean.split_inclusive(' ') {
        let cols: usize = word.trim_end().chars().map(char_display_width).sum();
        if used > 0 && used + cols > width {
            rows.push(String::new());
            used = 0;
        }
        for ch in word.chars() {
            let cols = char_display_width(ch);
            if used + cols > width && ch != ' ' {
                rows.push(String::new());
                used = 0;
            }
            if let Some(row) = rows.last_mut() {
                row.push(ch);
            }
            used += cols;
        }
    }
    rows.truncate(MESSAGE_ROWS);
    rows
}

impl HomeLayout {
    /// The layout of `home` in `area`. The menu shows while its box has no
    /// focus.
    pub(crate) fn new(area: Rect, home: &HomeTab, input: Option<&DockedInput>) -> Self {
        let content = &home.content;
        let width = BLOCK_WIDTH.min(area.width);
        let menu = !input.is_some_and(|i| i.focused) && !content.menu.is_empty();
        let rows = if menu {
            u16::try_from(content.menu.len()).unwrap_or(u16::MAX)
        } else {
            let text = input.map_or(1, |i| docked_input_rows(&i.view(), text_width(width)));
            text + BOX_FRAME_ROWS
        };
        let message = content.message.as_ref().map_or_else(Vec::new, |span| {
            wrap(&span.text, usize::from(text_width(width)))
        });
        let under = keys_offset(&message, menu) + 1;
        let logo_rows = u16::try_from(content.logo.len()).unwrap_or(u16::MAX);
        let logo_width = content.logo.iter().map(|l| line_width(l)).max();
        let above = logo_rows.saturating_add(1);
        let fits = logo_width.is_some_and(|w| w <= usize::from(area.width))
            && above.saturating_add(rows.max(BASE_ROWS) + under) <= area.height;
        let above = if fits { above } else { 0 };
        let spare = area
            .height
            .saturating_sub(above + BASE_ROWS + keys_offset(&[], menu) + 1);
        let height = rows.min(area.height);
        // What grew past the room below moves the rest up.
        let lowest = area.height.saturating_sub(above + height + under);
        let top = area.row + (spare / 2).min(lowest);
        let block = Rect {
            row: top + above,
            col: area.col + (area.width - width) / 2,
            width,
            height,
        };
        Self {
            area,
            logo: fits.then_some(top),
            block,
            menu,
            first: (home.selected + 1).saturating_sub(usize::from(height)),
            message,
        }
    }

    /// What the cell `(col, row)` is on.
    pub(crate) fn hit(&self, (col, row): (u16, u16)) -> Option<HomeHit> {
        if !crate::rect_contains(self.block, col, row) {
            return None;
        }
        Some(if self.menu {
            HomeHit::Line(self.first + usize::from(row - self.block.row))
        } else {
            HomeHit::Box
        })
    }

    /// The first row under the block that is inside the area.
    const fn under(&self) -> u16 {
        self.block.row + self.block.height
    }

    fn has_row(&self, row: u16) -> bool {
        row < self.area.row + self.area.height
    }
}

/// Writes pieces of one row, left to right.
struct Pen<'a> {
    grid: &'a mut CellGrid,
    row: u16,
    col: u16,
    max: usize,
    used: usize,
    bg: Color,
}

impl Pen<'_> {
    fn put(&mut self, text: &str, fg: Color, modifiers: CellModifiers) {
        let col = self
            .col
            .saturating_add(u16::try_from(self.used).unwrap_or(u16::MAX));
        self.used += self.grid.write_text(
            self.row,
            col,
            self.max.saturating_sub(self.used),
            text,
            CellStyle::new(fg, self.bg, modifiers),
        );
    }

    fn spans(&mut self, spans: &[Span], theme: &UiTheme) {
        let own = self.bg;
        for span in spans {
            let (fg, bg, modifiers) = span_cell(span, own, theme, home_color);
            self.bg = bg;
            self.put(&span.text, fg, modifiers);
        }
        self.bg = own;
    }
}

fn fill(grid: &mut CellGrid, area: Rect, theme: &UiTheme, bg: Color) {
    for row in area.row..area.row + area.height {
        for col in area.col..area.col + area.width {
            grid.set_cell_with_char(row, col, ' ', theme.fg, bg, None, CellModifiers::NONE);
        }
    }
}

/// Draws the home in its area, with the cursor in the box when it has the
/// focus and hidden otherwise.
pub(crate) fn render(layout: &HomeLayout, shown: &Shown<'_>, grid: &mut CellGrid, theme: &UiTheme) {
    let area = layout.area;
    if area.width == 0 || area.height == 0 {
        return;
    }
    fill(grid, area, theme, theme.bg);
    let under = grid.cursor_pos();
    if under.is_some_and(|(row, col)| crate::rect_contains(area, col, row)) {
        grid.set_cursor(None, grid.cursor_shape());
    }
    draw_logo(layout, shown, grid, theme);
    if layout.menu {
        draw_menu(layout, shown, grid, theme);
    } else {
        draw_box(layout, shown, grid, theme);
    }
    draw_under(layout, shown, grid, theme);
}

fn draw_logo(layout: &HomeLayout, shown: &Shown<'_>, grid: &mut CellGrid, theme: &UiTheme) {
    let Some(top) = layout.logo else {
        return;
    };
    let logo = &shown.home.content.logo;
    let width = logo.iter().map(|l| line_width(l)).max().unwrap_or(0);
    let left = (usize::from(layout.area.width) - width) / 2;
    for (row, line) in (top..).zip(logo) {
        let mut pen = Pen {
            grid,
            row,
            col: layout.area.col + u16::try_from(left).unwrap_or(0),
            max: width,
            used: 0,
            bg: theme.bg,
        };
        pen.spans(line, theme);
    }
}

/// The bar at the left edge of `row` of the block.
fn bar(layout: &HomeLayout, row: u16, grid: &mut CellGrid, color: Color, bg: Color) {
    let col = layout.block.col;
    grid.set_cell(row, col, BAR, color, bg, None, CellModifiers::NONE);
}

fn draw_box(layout: &HomeLayout, shown: &Shown<'_>, grid: &mut CellGrid, theme: &UiTheme) {
    let block = layout.block;
    let content = &shown.home.content;
    let panel = theme.chat_panel_bg();
    fill(grid, block, theme, panel);
    for row in block.row..layout.under() {
        bar(layout, row, grid, home_color(content.accent, theme), panel);
    }
    let text = Rect {
        row: block.row + 1,
        col: block.col + PAD,
        width: text_width(block.width),
        height: block.height.saturating_sub(BOX_FRAME_ROWS),
    };
    if let Some(input) = shown.input {
        let boxed = UiTheme {
            float_bg: panel,
            float_fg: theme.fg,
            ..theme.clone()
        };
        if let Some(cursor) = render_docked_input(&input.view(), text, grid, &boxed) {
            grid.set_cursor(Some(cursor), CursorShape::Bar);
        }
    }
    let status = text.row + text.height + 1;
    if status < layout.under() {
        let mut pen = Pen {
            grid,
            row: status,
            col: text.col,
            max: usize::from(text.width),
            used: 0,
            bg: panel,
        };
        pen.spans(&content.status, theme);
    }
}

/// The note at the right end of a menu line. Ruvi itself counts what waits.
fn note(item: &HomeItem, pending: usize) -> (String, Style) {
    match item.kind {
        HomeItemKind::Pending if pending > 0 => (format!("{pending} waiting for you"), Style::Warn),
        HomeItemKind::Pending => (String::new(), Style::Muted),
        _ => (item.note.clone(), item.note_style),
    }
}

fn text_cols(text: &str) -> usize {
    sanitize_text(text).chars().map(char_display_width).sum()
}

fn draw_menu(layout: &HomeLayout, shown: &Shown<'_>, grid: &mut CellGrid, theme: &UiTheme) {
    let block = layout.block;
    let content = &shown.home.content;
    let lines = content.menu.iter().enumerate().skip(layout.first);
    for (row, (index, item)) in (block.row..layout.under()).zip(lines) {
        let selected = index == shown.home.selected;
        let mut look = BlockRow::plain(theme.bg);
        let mut weight = CellModifiers::NONE;
        if selected {
            weight = CellModifiers::BOLD;
            let line = Rect {
                row,
                height: 1,
                ..block
            };
            if theme.boxes.selected_fg.is_some() {
                look = select_block_row(grid, row, line, theme);
            } else {
                look = BlockRow::message(theme);
                fill(grid, line, theme, look.bg);
                let accent = look.fg(home_color(content.accent, theme));
                bar(layout, row, grid, accent, look.bg);
            }
        }
        let max = usize::from(text_width(block.width));
        let (note, style) = note(item, shown.pending);
        let note_at = max.saturating_sub(text_cols(&note));
        let mut pen = Pen {
            grid,
            row,
            col: block.col + PAD,
            max: note_at,
            used: 0,
            bg: look.bg,
        };
        pen.put(
            &key_name(&item.key),
            look.fg(home_color(Style::Key, theme)),
            CellModifiers::BOLD,
        );
        pen.used = pen.used.max(KEY_COLUMN);
        pen.put(&item.desc, look.fg(theme.fg), weight);
        pen.max = max;
        pen.used = note_at;
        let note_fg = look.fg(home_color(style, theme));
        pen.put(&note, note_fg, look.weight(CellModifiers::NONE));
    }
}

/// The message and the keys, under the block.
fn draw_under(layout: &HomeLayout, shown: &Shown<'_>, grid: &mut CellGrid, theme: &UiTheme) {
    let block = layout.block;
    let style = shown.home.content.message.as_ref().map(|s| s.style);
    for (row, line) in (layout.under() + u16::from(layout.menu)..).zip(&layout.message) {
        if layout.has_row(row) {
            let mut pen = Pen {
                grid,
                row,
                col: block.col + PAD,
                max: usize::from(text_width(block.width)),
                used: 0,
                bg: theme.bg,
            };
            pen.put(
                line,
                home_color(style.unwrap_or_default(), theme),
                CellModifiers::NONE,
            );
        }
    }
    let row = layout.under() + keys_offset(&layout.message, layout.menu);
    if !layout.has_row(row) {
        return;
    }
    let mut hints: Vec<(Cow<'_, str>, &str)> = if layout.menu {
        let keys = shown.hints.iter();
        keys.map(|(k, d)| (Cow::Borrowed(k.as_str()), *d)).collect()
    } else {
        let keys = shown.input.map_or(&[][..], |i| &i.keys);
        let named = keys.iter().filter(|(_, k)| !k.desc.is_empty());
        let mut all: Vec<_> = named
            .map(|(_, k)| (key_name(&k.key), k.desc.as_str()))
            .collect();
        all.push((Cow::Borrowed(LEAVE_HINT.0), LEAVE_HINT.1));
        all
    };
    let width = usize::from(block.width);
    let cols = |hints: &[(Cow<'_, str>, &str)]| -> usize {
        let text: usize = hints
            .iter()
            .map(|(k, d)| text_cols(k) + 1 + text_cols(d))
            .sum();
        text + HINT_GAP * hints.len().saturating_sub(1)
    };
    while cols(&hints) > width {
        hints.remove(0);
    }
    let mut pen = Pen {
        grid,
        row,
        col: block.col,
        max: width,
        used: width - cols(&hints),
        bg: theme.bg,
    };
    for (index, (key, desc)) in hints.iter().enumerate() {
        if index > 0 {
            pen.used += HINT_GAP;
        }
        pen.put(key, home_color(Style::Key, theme), CellModifiers::NONE);
        pen.used += 1;
        pen.put(desc, home_color(Style::Muted, theme), CellModifiers::NONE);
    }
}

#[cfg(test)]
#[path = "home_draw_tests.rs"]
mod tests;
