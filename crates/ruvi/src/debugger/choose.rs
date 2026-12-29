//! The window that asks what to run.

use ruvi_core::layout::Rect;
use ruvi_core::list_scroll::list_scroll;
use ruvi_modal::{KeyCode, KeyModifiers, KeyPress};
use ruvi_tui::ui::{
    CellGrid, CellModifiers, Color, MouseButton, MouseEvent, MouseKind, UiTheme, draw_rounded_box,
    render_compact_fallback,
};

use super::cargo::Target;
use crate::features::file_tree::write_sanitized_graphemes;

const TITLE: &str = "Debug";
const QUESTION: &str = "What do you want to run?";
const NOTE: &str = "Cargo builds it first, then it starts under the debugger.";
const HINTS: &str = "j/k move · Enter choose · Esc cancel";

const WIDTH: u16 = 63;
/// Rows of the window that are not targets.
const FRAME_ROWS: u16 = 9;
/// Rows from the window's top to the question and to the first target.
const QUESTION_ROW: u16 = 2;
const FIRST_ROW: u16 = 4;
/// Columns from the window's edge to the text and to the names.
const TEXT_COL: u16 = 2;
const NAME_COL: u16 = 4;
/// Columns kept at the right for the kind and the number of a target.
const KIND_COLS: u16 = 16;
const NUMBER_COLS: u16 = 5;
/// The targets a digit chooses.
const NUMBERED: usize = 9;

/// The open window.
#[derive(Debug)]
pub(super) struct Chooser {
    pub(super) targets: Vec<Target>,
    selected: usize,
    /// First target on the screen.
    top: usize,
}

/// What a key or a click did.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Choice {
    Open,
    Chosen(usize),
    Cancelled,
}

impl Chooser {
    pub(super) const fn new(targets: Vec<Target>) -> Self {
        Self {
            targets,
            selected: 0,
            top: 0,
        }
    }

    fn area(&self, (cols, rows): (u16, u16)) -> Option<Rect> {
        let targets = u16::try_from(self.targets.len()).unwrap_or(u16::MAX);
        let height = targets.saturating_add(FRAME_ROWS).min(rows);
        let area = Rect {
            row: (rows - height) / 2,
            col: cols.checked_sub(WIDTH)? / 2,
            width: WIDTH,
            height,
        };
        (height > FRAME_ROWS).then_some(area)
    }

    fn move_to(&mut self, selected: usize, term: (u16, u16)) {
        self.selected = selected.min(self.targets.len().saturating_sub(1));
        let rows = self.area(term).map_or(0, |area| area.height - FRAME_ROWS);
        let total = self.targets.len();
        self.top = list_scroll(self.top, self.selected, total, rows.into(), 0);
    }

    pub(super) fn key(&mut self, key: KeyPress, term: (u16, u16)) -> Choice {
        let control = key.modifiers == KeyModifiers::CTRL;
        let (next, previous) = (self.selected + 1, self.selected.saturating_sub(1));
        match key.code {
            KeyCode::Char('c') if control => return Choice::Cancelled,
            KeyCode::Char('n') if control => self.move_to(next, term),
            KeyCode::Char('p') if control => self.move_to(previous, term),
            KeyCode::Char('j') | KeyCode::Down | KeyCode::Tab => self.move_to(next, term),
            KeyCode::Char('k') | KeyCode::Up | KeyCode::BackTab => self.move_to(previous, term),
            KeyCode::Char('G') | KeyCode::End => self.move_to(usize::MAX, term),
            KeyCode::Char('g') | KeyCode::Home => self.move_to(0, term),
            KeyCode::Enter => return Choice::Chosen(self.selected),
            KeyCode::Esc | KeyCode::Char('q') => return Choice::Cancelled,
            KeyCode::Char(digit) => {
                let number = digit.to_digit(10).and_then(|n| usize::try_from(n).ok());
                let index = number.and_then(|n| n.checked_sub(1));
                if let Some(index) = index.filter(|&index| index < self.targets.len()) {
                    return Choice::Chosen(index);
                }
            }
            _ => {}
        }
        Choice::Open
    }

    pub(super) fn mouse(&mut self, mouse: MouseEvent, term: (u16, u16)) -> Choice {
        match mouse.kind {
            MouseKind::ScrollDown => self.move_to(self.selected + 1, term),
            MouseKind::ScrollUp => self.move_to(self.selected.saturating_sub(1), term),
            MouseKind::Down(MouseButton::Left) => {
                let Some(area) = self.area(term) else {
                    return Choice::Open;
                };
                let first = area.row + FIRST_ROW;
                let rows = first..first + area.height - FRAME_ROWS;
                let inside = (area.col..area.col + area.width).contains(&mouse.column);
                if inside && rows.contains(&mouse.row) {
                    return Choice::Chosen(self.top + usize::from(mouse.row - first));
                }
            }
            _ => {}
        }
        Choice::Open
    }

    pub(super) fn draw(&self, grid: &mut CellGrid, theme: &UiTheme) {
        let Some(area) = self.area((grid.width(), grid.height())) else {
            return render_compact_fallback(grid, TITLE, HINTS, theme);
        };
        let title = Some(TITLE);
        let (fg, bg) = (theme.float_border_fg, theme.float_bg);
        draw_rounded_box(
            grid,
            area.row,
            area.col,
            area.width,
            area.height,
            title,
            fg,
            bg,
        );
        let inner = area.width - 2 * TEXT_COL;
        let mut text = |row: u16, text: &str, fg: Color, style| {
            let (row, col) = (area.row + row, area.col + TEXT_COL);
            write_sanitized_graphemes(grid, row, col, 0, inner.into(), text, fg, bg, style);
        };
        text(QUESTION_ROW, QUESTION, theme.float_fg, CellModifiers::BOLD);
        let end = area.height;
        text(end - 4, NOTE, theme.gutter_fg, CellModifiers::NONE);
        text(end - 2, HINTS, theme.gutter_fg, CellModifiers::NONE);

        let shown = self.targets.iter().enumerate().skip(self.top);
        let rows = area.row + FIRST_ROW..area.row + area.height + FIRST_ROW - FRAME_ROWS;
        for (row, (index, target)) in rows.zip(shown) {
            self.draw_target(index, target, Rect { row, ..area }, grid, theme);
        }
        grid.set_cursor(None, ruvi_tui::ui::CursorShape::Block);
    }

    fn draw_target(
        &self,
        index: usize,
        target: &Target,
        area: Rect,
        grid: &mut CellGrid,
        theme: &UiTheme,
    ) {
        let (bg, style) = if index == self.selected {
            (theme.cursorline_bg, CellModifiers::BOLD)
        } else {
            (theme.float_bg, CellModifiers::NONE)
        };
        let none = CellModifiers::NONE;
        for col in area.col + 1..area.col + area.width - 1 {
            grid.set_cell_with_char(area.row, col, ' ', theme.float_fg, bg, None, none);
        }
        let mut put = |col: u16, width: u16, text: &str, fg: Color, style| {
            let col = area.col + col;
            write_sanitized_graphemes(grid, area.row, col, 0, width.into(), text, fg, bg, style);
        };
        let kind = area.width - KIND_COLS;
        put(
            NAME_COL,
            kind - NAME_COL - 1,
            &target.name,
            theme.float_fg,
            style,
        );
        put(
            kind,
            KIND_COLS - NUMBER_COLS,
            target.kind.label(),
            theme.gutter_fg,
            none,
        );
        if index < NUMBERED {
            let number = (index + 1).to_string();
            let fg = theme.dialog_key_fg;
            put(
                area.width - NUMBER_COLS,
                NUMBER_COLS - 1,
                &number,
                fg,
                CellModifiers::BOLD,
            );
        }
    }
}

#[cfg(test)]
#[path = "choose_tests.rs"]
mod tests;
