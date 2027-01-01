//! The window with the value of the variable at the cursor, or under the
//! mouse. It only reads the program's memory.

use std::time::{Duration, Instant};

use ruvi_core::coords::CharIdx;
use ruvi_core::debug_view::DebugLine;
use ruvi_core::editor::EditorState;
use ruvi_core::layout::Rect;
use ruvi_core::list_scroll::list_scroll;
use ruvi_core::visible_text::visible_width;
use ruvi_modal::{KeyCode, KeyModifiers, KeyPress, Mode};
use ruvi_tui::ui::{
    Block, BlockRow, CellGrid, CellModifiers, CursorShape, KeyHint, MouseButton, MouseEvent,
    MouseKind, UiTheme, debug_line_width, draw_block, draw_debug_line, put_spans, select_block_row,
};

use super::panel::{Entry, Lines, Panel};
use super::screen::step_over_text;
use super::stopped::{Stopped, VariablePath};
use super::watch::{named_at, variable_of, written};
use crate::app::mouse::{rect_contains, window_click_to_char_idx};

/// How long the mouse rests on a variable before its value shows.
const HOVER_DELAY: Duration = Duration::from_millis(400);
const KEYS: &[KeyHint<'static>] = &[("w", "watch"), ("Enter", "open"), ("Esc", "close")];
const MAX_WIDTH: u16 = 72;
/// Most lines of values at once.
const MAX_LINES: usize = 12;
/// Rows of the type, above the values.
const KIND_ROWS: u16 = 1;
const WHEEL_LINES: usize = 3;

/// What a key did to the window.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Did {
    Nothing,
    Close,
    Toggle(VariablePath),
    Watch(VariablePath),
    /// It isn't one of the window's keys.
    Other,
}

#[derive(Debug)]
pub(super) struct ValueWindow {
    path: VariablePath,
    /// The cell it is next to, as `(row, col)`; `None` until the cursor's is
    /// known.
    pub(super) at: Option<(u16, u16)>,
    /// Whether it takes the keys: one that the mouse opened doesn't.
    pub(super) keys: bool,
    /// Where the cursor was: the window closes when it moves.
    cursor: CharIdx,
    kind: String,
    lines: Vec<(DebugLine, Entry)>,
    /// `None` is the variable itself.
    selected: Option<usize>,
    top: usize,
}

impl ValueWindow {
    pub(super) fn new(path: VariablePath, at: Option<(u16, u16)>, editor: &EditorState) -> Self {
        Self {
            path,
            keys: at.is_none(),
            at,
            cursor: editor.cursor(),
            kind: String::new(),
            lines: Vec::new(),
            selected: None,
            top: 0,
        }
    }

    /// Reads the value again. Returns the parts to ask for and whether it is
    /// not as before, or `None` when there is nothing to show any more.
    pub(super) fn refresh(
        &mut self,
        stopped: &Stopped,
        panel: &Panel,
        editor: &EditorState,
    ) -> Option<(Vec<i64>, bool)> {
        if editor.cursor() != self.cursor {
            return None;
        }
        let (kind, Lines { lines, wanted }) = panel.value_lines(stopped, &self.path)?;
        let changed = self.kind != kind || self.lines != lines;
        self.kind = kind;
        self.lines = lines;
        let last = self.lines.len().checked_sub(1);
        self.selected = self.selected.and_then(|at| Some(at.min(last?)));
        Some((wanted, changed))
    }

    /// The window's place, and that of the values that show in it.
    fn area(&self, (cols, rows): (u16, u16)) -> Option<(Rect, Rect)> {
        let (row, col) = self.at?;
        let title = written(&self.path);
        let block = block(&title);
        let lines = self.lines.iter().map(|(line, _)| debug_line_width(line));
        let widest = lines.fold(visible_width(&self.kind), usize::max);
        let shown = self.lines.len().clamp(1, MAX_LINES);
        let (width, height) = block.size(widest, shown + usize::from(KIND_ROWS));
        let width = width.min(MAX_WIDTH).min(cols);
        // The statusline and the messages stay in view.
        let below = rows.saturating_sub(row + 3);
        let (row, height) = if height <= below || below >= row {
            (row + 1, height.min(below))
        } else {
            let height = height.min(row);
            (row - height, height)
        };
        let area = Rect {
            row,
            col: col.min(cols - width),
            width,
            height,
        };
        let inner = block.content(area);
        let values = Rect {
            row: inner.row + KIND_ROWS,
            height: inner.height.saturating_sub(KIND_ROWS),
            ..inner
        };
        (values.height > 0).then_some((area, values))
    }

    /// Whether it covers the cell `(row, col)`.
    pub(super) fn covers(&self, (row, col): (u16, u16), term: (u16, u16)) -> bool {
        self.area(term)
            .is_some_and(|(area, _)| rect_contains(area, col, row))
    }

    fn select(&mut self, selected: Option<usize>, term: (u16, u16)) {
        self.selected = selected;
        let rows = self.area(term).map_or(1, |(_, values)| values.height);
        let total = self.lines.len();
        self.top = list_scroll(self.top, selected.unwrap_or(0), total, rows.into(), 0);
    }

    fn entry(&self) -> Option<&Entry> {
        self.lines.get(self.selected?).map(|(_, entry)| entry)
    }

    /// Opens or closes the parts of the selected line.
    fn toggle(&self) -> Did {
        match self.entry() {
            Some(Entry::Variable(key)) => Did::Toggle(key.clone()),
            _ => Did::Nothing,
        }
    }

    pub(super) fn key(&mut self, key: KeyPress, term: (u16, u16)) -> Did {
        if key.modifiers == KeyModifiers::CTRL && key.code == KeyCode::Char('c') {
            return Did::Close;
        }
        let entries: Vec<Entry> = self.lines.iter().map(|(_, entry)| entry.clone()).collect();
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => {
                let next = match self.selected {
                    Some(at) => step_over_text(&entries, at, 1),
                    None => 0,
                };
                self.select(entries.get(next).map(|_| next), term);
            }
            KeyCode::Char('k') | KeyCode::Up => {
                let before = self.selected.filter(|&at| at > 0);
                self.select(before.map(|at| step_over_text(&entries, at, -1)), term);
            }
            KeyCode::Enter
            | KeyCode::Char('o' | ' ' | 'l' | 'h')
            | KeyCode::Right
            | KeyCode::Left => {
                return self.toggle();
            }
            KeyCode::Char('w') => {
                let selected = match self.entry() {
                    Some(Entry::Variable(key) | Entry::Value(key)) => variable_of(key),
                    _ => None,
                };
                return Did::Watch(selected.unwrap_or_else(|| self.path.clone()));
            }
            KeyCode::Esc | KeyCode::Char('q') => return Did::Close,
            _ => return Did::Other,
        }
        Did::Nothing
    }

    /// A click or a turn of the wheel. `None` when it was not over the window.
    pub(super) fn mouse(&mut self, mouse: MouseEvent, term: (u16, u16)) -> Option<Did> {
        let (area, values) = self.area(term)?;
        if !rect_contains(area, mouse.column, mouse.row) {
            return None;
        }
        let rows = usize::from(values.height);
        let most = self.lines.len().saturating_sub(rows);
        match mouse.kind {
            MouseKind::ScrollDown => self.top = (self.top + WHEEL_LINES).min(most),
            MouseKind::ScrollUp => self.top = self.top.saturating_sub(WHEEL_LINES),
            MouseKind::Down(MouseButton::Left) => {
                self.keys = true;
                let shown = mouse.row.checked_sub(values.row).map(usize::from);
                let line = shown.filter(|&at| at < rows).map(|at| self.top + at);
                if let Some(line) = line.filter(|&line| line < self.lines.len()) {
                    self.selected = Some(line);
                    return Some(self.toggle());
                }
            }
            _ => {}
        }
        Some(Did::Nothing)
    }

    pub(super) fn draw(&self, grid: &mut CellGrid, theme: &UiTheme) {
        let Some((area, values)) = self.area((grid.width(), grid.height())) else {
            return;
        };
        let inner = draw_block(grid, area, &block(&written(&self.path)), theme);
        let kind = [(
            self.kind.clone(),
            theme.readable(theme.gutter_fg, theme.block_bg()),
            CellModifiers::NONE,
        )];
        let bg = theme.block_bg();
        put_spans(grid, inner.row, inner.col, &kind, inner.width.into(), bg);
        let (start, end) = (values.col, values.col + values.width);
        let rows = values.row..values.row + values.height;
        let lines = self.lines.iter().enumerate().skip(self.top);
        for (row, (at, (line, _))) in rows.zip(lines) {
            let selected = self.selected == Some(at);
            let look = if selected {
                select_block_row(grid, row, area, theme)
            } else {
                BlockRow::plain(bg)
            };
            draw_debug_line(line, (row, start, end), look, selected, grid, theme);
        }
        if self.keys {
            let selected = self.selected.and_then(|at| at.checked_sub(self.top));
            let row = selected.and_then(|at| u16::try_from(at).ok());
            // On the name of the variable itself while no part is selected.
            let row = row.map_or(area.row, |row| values.row + row);
            grid.set_cursor(Some((row, start)), CursorShape::Block);
        }
    }
}

const fn block(title: &str) -> Block<'_> {
    Block {
        role: None,
        title,
        beside: "",
        keys: KEYS,
        airy: false,
    }
}

/// A variable under the mouse, whose value shows when the mouse rests there.
#[derive(Debug)]
struct Resting {
    path: VariablePath,
    at: (u16, u16),
    until: Instant,
}

/// The mouse over the code.
#[derive(Debug, Default)]
pub(super) struct Hover(Option<Resting>);

impl Hover {
    /// Notes that the mouse is at `at`, over the variable `path`. Returns
    /// whether the window `shown` is about something else now.
    pub(super) fn moved(
        &mut self,
        path: Option<VariablePath>,
        at: (u16, u16),
        shown: Option<&ValueWindow>,
        now: Instant,
    ) -> bool {
        if let Some(shown) = shown
            && path.as_ref() == Some(&shown.path)
        {
            self.0 = None;
            return false;
        }
        let same = |resting: &Resting| Some(&resting.path) == path.as_ref();
        if !self.0.as_ref().is_some_and(same) {
            let until = now + HOVER_DELAY;
            self.0 = path.map(|path| Resting { path, at, until });
        }
        shown.is_some()
    }

    pub(super) fn clear(&mut self) {
        self.0 = None;
    }

    /// The time until [`Self::take`] has something.
    pub(super) fn wait(&self, now: Instant) -> Option<Duration> {
        Some(self.0.as_ref()?.until.saturating_duration_since(now))
    }

    /// The variable the mouse rests on, once, and its cell.
    pub(super) fn take(&mut self, now: Instant) -> Option<(VariablePath, (u16, u16))> {
        let resting = self.0.take_if(|resting| resting.until <= now)?;
        Some((resting.path, resting.at))
    }
}

/// The variable that the code names at `(row, col)`, in the file where the
/// program stopped.
pub(super) fn variable_under(
    (row, col): (u16, u16),
    editor: &EditorState,
    (cols, rows): (u16, u16),
) -> Option<VariablePath> {
    let stop = editor.debug_view()?.stop.as_ref()?;
    let (rects, _, _) = editor.compute_tab_layout(cols, rows);
    let shown = rects.iter().find(|wr| rect_contains(wr.rect, col, row))?;
    let win = editor.window(shown.window_id)?;
    let buf = editor.buffer(win.buffer_id)?;
    if buf.path() != Some(&stop.path) {
        return None;
    }
    let text = shown.rect.col + ruvi_tui::ui::gutter_width(buf.len_lines(), &win.options);
    if col < text {
        return None;
    }
    // In Insert mode what is after a line is its end, not its last character.
    let at = window_click_to_char_idx(col, row, shown.rect, win, buf, Mode::Insert, None)?;
    let rope = buf.rope();
    let line = rope.char_to_line(at.0);
    let byte = rope.char_to_byte(at.0) - rope.line_to_byte(line);
    named_at(&rope.line(line).to_string(), byte)
}
