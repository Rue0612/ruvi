//! The window that asks what to run.

use ruvi_core::layout::Rect;
use ruvi_core::list_scroll::list_scroll;
use ruvi_modal::{KeyCode, KeyModifiers, KeyPress};
use ruvi_tui::ui::{
    Block, BlockRow, CellGrid, CellModifiers, Color, CursorShape, KeyHint, MouseButton, MouseEvent,
    MouseKind, UiTheme, draw_block, put_spans, render_compact_fallback, select_block_row,
};

use super::cargo::Target;

const TITLE: &str = "Debug";
const QUESTION: &str = "What do you want to run?";
const NOTE: &str = "Cargo builds it first, then it starts under the debugger.";
const HINTS: &str = "Enter choose · Esc cancel";
const KEYS: &[KeyHint<'static>] = &[("j/k", "move"), ("Enter", "choose"), ("Esc", "cancel")];

/// Columns of what the window holds.
const COLS: usize = 60;
/// Rows from the question to the first target, and from the last one to the
/// end of the note.
const FIRST_ROW: u16 = 2;
const NOTE_ROWS: u16 = 2;
/// Columns kept at the right for the kind and the number of a target.
const KIND_COLS: u16 = 14;
const NUMBER_COLS: u16 = 1;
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

    /// The window's place, and that of the targets that show in it.
    fn area(&self, (cols, rows): (u16, u16)) -> Option<(Rect, Rect)> {
        let around = usize::from(FIRST_ROW + NOTE_ROWS);
        let block = block("");
        let (width, height) = block.size(COLS, self.targets.len() + around);
        let height = height.min(rows);
        let area = Rect {
            row: (rows - height) / 2,
            col: cols.checked_sub(width)? / 2,
            width,
            height,
        };
        let inner = block.content(area);
        let shown = inner.height.checked_sub(FIRST_ROW + NOTE_ROWS)?;
        let targets = Rect {
            row: inner.row + FIRST_ROW,
            height: shown,
            ..inner
        };
        (shown > 0).then_some((area, targets))
    }

    fn move_to(&mut self, selected: usize, term: (u16, u16)) {
        self.selected = selected.min(self.targets.len().saturating_sub(1));
        let rows = self.area(term).map_or(0, |(_, targets)| targets.height);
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
                let Some((area, targets)) = self.area(term) else {
                    return Choice::Open;
                };
                let rows = targets.row..targets.row + targets.height;
                let inside = (area.col..area.col + area.width).contains(&mouse.column);
                if inside && rows.contains(&mouse.row) {
                    return Choice::Chosen(self.top + usize::from(mouse.row - targets.row));
                }
            }
            _ => {}
        }
        Choice::Open
    }

    pub(super) fn draw(&self, grid: &mut CellGrid, theme: &UiTheme) {
        let Some((area, targets)) = self.area((grid.width(), grid.height())) else {
            return render_compact_fallback(grid, TITLE, HINTS, theme);
        };
        let total = self.targets.len();
        let end = self.top + usize::from(targets.height);
        let beside = if total > targets.height.into() {
            format!("{}\u{2013}{} of {total}", self.top + 1, end.min(total))
        } else {
            String::new()
        };
        grid.dim(theme);
        draw_block(grid, area, &block(&beside), theme);
        let mut text = |row: u16, text: &str, fg: Color, style| {
            let spans = [(text.to_owned(), fg, style)];
            let (width, bg) = (targets.width.into(), theme.block_bg());
            put_spans(grid, row, targets.col, &spans, width, bg);
        };
        let question = targets.row - FIRST_ROW;
        text(question, QUESTION, theme.float_fg, CellModifiers::BOLD);
        let note = targets.row + targets.height + NOTE_ROWS - 1;
        text(
            note,
            NOTE,
            theme.readable(theme.gutter_fg, theme.block_bg()),
            CellModifiers::NONE,
        );

        let shown = self.targets.iter().enumerate().skip(self.top);
        let rows = targets.row..targets.row + targets.height;
        for (row, (index, target)) in rows.zip(shown) {
            let place = Rect { row, ..targets };
            self.draw_target((index, target), area, place, grid, theme);
        }
        let selected = u16::try_from(self.selected - self.top).unwrap_or(0);
        let cursor = Some((targets.row + selected, targets.col));
        grid.set_cursor(cursor, CursorShape::Block);
    }

    fn draw_target(
        &self,
        (index, target): (usize, &Target),
        window: Rect,
        place: Rect,
        grid: &mut CellGrid,
        theme: &UiTheme,
    ) {
        let (look, style) = if index == self.selected {
            let look = select_block_row(grid, place.row, window, theme);
            (look, CellModifiers::BOLD | CellModifiers::MARKED)
        } else {
            (BlockRow::plain(theme.block_bg()), CellModifiers::NONE)
        };
        let mut put = |col: u16, width: u16, text: String, fg: Color| {
            let spans = [(text, fg, style)];
            look.put(grid, (place.row, place.col + col), &spans, width.into());
        };
        let kind = place.width - KIND_COLS;
        put(0, kind - 1, target.name.clone(), theme.float_fg);
        let label = target.label().to_owned();
        let label_fg = if target.is_one_test() {
            theme.debug.log
        } else {
            theme.readable(theme.gutter_fg, look.bg)
        };
        put(kind, KIND_COLS - NUMBER_COLS - 1, label, label_fg);
        if index < NUMBERED {
            let number = (index + 1).to_string();
            let at = place.width - NUMBER_COLS;
            put(at, NUMBER_COLS, number, theme.dialog_key_fg);
        }
    }
}

/// The window, with what part of the list shows `beside` its title.
const fn block(beside: &str) -> Block<'_> {
    Block {
        role: None,
        title: TITLE,
        beside,
        keys: KEYS,
        airy: true,
    }
}

#[cfg(test)]
#[path = "choose_tests.rs"]
mod tests;
