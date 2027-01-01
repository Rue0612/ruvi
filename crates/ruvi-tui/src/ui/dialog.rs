//! Draws the standard choice dialog of [`ruvi_core::overlays`] in the middle
//! of the screen.

use ruvi_core::layout::Rect;
use ruvi_core::overlays::{DialogChoice, DialogKind, DialogSnapshot, DialogWindow};

use crate::ui::block::{
    CARE_MARK, KeyHint, RIGHT_PAD, TEXT_AT, fill_block, head_width, keys_width, put_head, put_keys,
};
use crate::ui::block_row::{BlockRow, select_care_row};
use crate::ui::grid::{CellGrid, CellModifiers, CursorShape};
use crate::ui::overlays::{put_spans, render_compact_fallback, width};
use crate::ui::render::UiTheme;
use crate::ui::responsive::wrap_text as wrap;

#[path = "dialog_text.rs"]
mod text;
use text::{Line, MAX_TEXT_WIDTH, draw_line, plain, position_text, question};

/// Columns between a shortcut letter and its answer.
const DIALOG_SHORTCUT_GAP: usize = 2;
/// Columns between the longest answer and what the answers say they do.
const NOTE_GAP: usize = 3;
/// Beside an answer that has to wait.
const WAITS_NOTE: &str = "once you read to the end";
/// The dialog's last line: the keys every choice dialog reads.
const DIALOG_KEYS: [KeyHint<'static>; 2] = [("Enter", "choose"), ("Esc", "cancel")];
/// The same at the end of a question longer than the screen, where `j` only
/// reads.
const DIALOG_END_KEYS: [KeyHint<'static>; 3] = [("Tab", "next"), DIALOG_KEYS[0], DIALOG_KEYS[1]];
/// The dialog's last line while the question goes on below, which is said
/// where it is cut.
const DIALOG_READ_KEYS: [KeyHint<'static>; 1] = [DIALOG_KEYS[1]];
/// Shown only when a glyph cannot physically fit in the inner text width.
const DIALOG_TOO_SMALL: &str = "Esc cancels · enlarge the window to answer";
/// Rows under the answers: an empty one and the keys.
const DIALOG_FOOTER_ROWS: usize = 2;
/// Rows of the line count under a question that does not fit.
const POSITION_ROWS: usize = 1;
/// Empty rows of a dialog: at its top, under its title and at its bottom.
const DIALOG_AIR_ROWS: usize = 3;
/// Empty rows around the line count: one over it and one under it.
const POSITION_AIR_ROWS: usize = 2;
/// Fewest lines of a question to leave on the screen for those rows.
const LEAST_LINES_WITH_AIR: usize = 10;
/// A screen with fewer rows has no empty rows around a question that doesn't
/// fit it.
const DIALOG_AIRY_SCREEN_ROWS: usize = 20;

/// One row under the dialog's title.
enum DialogRow {
    /// A line of the question.
    Text(Line),
    /// An empty separator line.
    Blank,
    /// The answer at this index.
    Choice(usize),
    /// How a long question goes on, on the page that it cuts or not.
    Position(DialogWindow, bool),
    /// The line that names the keys.
    Hint,
    /// All there is when the screen has no room for the dialog.
    TooSmall,
}

/// One row of the dialog's title.
struct HeadRow {
    title: String,
    /// Who asks, at the right end.
    asker: String,
}

/// Where the dialog sits and what each of its inner rows holds. Shared by
/// the renderer and [`dialog_hit_test`] so a click lands on what is drawn.
struct DialogLayout {
    area: Rect,
    text_width: usize,
    head_top: u16,
    head: Vec<HeadRow>,
    rows_top: u16,
    /// Columns of the shortcut letters and the gap after them.
    key_cols: usize,
    rows: Vec<DialogRow>,
    window: Option<DialogWindow>,
}

impl DialogLayout {
    /// First column of the text.
    const fn text_col(&self) -> u16 {
        self.area.col + TEXT_AT
    }
}

/// Columns before every answer: the widest shortcut letter and a gap, or
/// nothing when no answer has a letter.
fn key_cols(choices: &[DialogChoice]) -> usize {
    let letters = choices.iter().filter_map(|choice| choice.shortcut);
    let widest = letters.map(|key| width(&key.to_string())).max();
    widest.map_or(0, |cols| cols + DIALOG_SHORTCUT_GAP)
}

/// The dialog's title, with the mark of a question that needs care.
fn marked_title(dialog: &DialogSnapshot) -> String {
    let mark = match dialog.kind {
        DialogKind::Plain => "",
        DialogKind::Caution | DialogKind::Danger => CARE_MARK,
    };
    format!("{mark}{}", plain(&dialog.title))
}

/// Who asks, or nothing when Ruvi does.
fn asker(dialog: &DialogSnapshot) -> String {
    dialog.asker.as_deref().map(plain).unwrap_or_default()
}

/// The rows of the title. Who asks is never cut off: without room beside the
/// title it comes first, on its own row when the dialog is `airy`.
fn head(dialog: &DialogSnapshot, text_width: usize, airy: bool) -> Vec<HeadRow> {
    let title = marked_title(dialog);
    let asker = asker(dialog);
    if head_width(&title, &asker) <= text_width {
        return vec![HeadRow { title, asker }];
    }
    let whole = |title| HeadRow {
        title,
        asker: String::new(),
    };
    if !airy {
        let title = if asker.is_empty() {
            title
        } else {
            format!("{asker}: {title}")
        };
        return vec![whole(title)];
    }
    let mut rows = Vec::new();
    if !asker.is_empty() {
        let lines = wrap(&asker, text_width).into_iter();
        rows.extend(lines.map(|asker| HeadRow {
            title: String::new(),
            asker,
        }));
    }
    rows.extend(wrap(&title, text_width).into_iter().map(whole));
    rows
}

/// The dialog's inner rows for `room` rows, and the part of the question
/// they show. When vertical room cannot fit a line of the question plus every
/// answer at once, switches to a unified vertically scrollable viewport across
/// question lines and choices instead of collapsing to `DIALOG_TOO_SMALL`.
fn dialog_rows(
    dialog: &DialogSnapshot,
    question: Vec<Line>,
    text_width: usize,
    room: usize,
) -> (Vec<DialogRow>, Option<DialogWindow>) {
    let answers = dialog.choices.len();
    let lines = question.len();
    let separator = usize::from(lines > 0);
    let readable = question.iter().all(|line| line.width() <= text_width);
    if !readable || room == 0 {
        return (vec![DialogRow::TooSmall], None);
    }

    let whole = lines + separator + answers + DIALOG_FOOTER_ROWS <= room;
    // A question that does not fit always keeps the row that counts its
    // lines; the footer goes first on a short screen.
    let footer = whole || room > POSITION_ROWS + answers + DIALOG_FOOTER_ROWS;
    let footer_rows = if footer { DIALOG_FOOTER_ROWS } else { 0 };
    let visible = if whole {
        lines
    } else {
        room.saturating_sub(POSITION_ROWS + answers + footer_rows)
            .min(lines)
    };
    let air = !whole && visible >= LEAST_LINES_WITH_AIR + POSITION_AIR_ROWS;
    let visible = visible - if air { POSITION_AIR_ROWS } else { 0 };

    if visible == 0 && !whole {
        let mut unified: Vec<DialogRow> = question.into_iter().map(DialogRow::Text).collect();
        if separator > 0 {
            unified.push(DialogRow::Blank);
        }
        unified.extend((0..answers).map(DialogRow::Choice));
        let total = unified.len();
        let show_status = room >= 2;
        let content_rows = if show_status { room - 1 } else { room }.min(total);
        let first = dialog.first_row(text_width, lines, total, content_rows);
        let window = DialogWindow {
            width: text_width,
            lines,
            total,
            first,
            visible: content_rows,
        };
        let mut rows: Vec<DialogRow> = unified.into_iter().skip(first).take(content_rows).collect();
        if show_status {
            rows.push(DialogRow::Position(window, false));
        }
        return (rows, Some(window));
    }

    let window = DialogWindow {
        width: text_width,
        lines,
        total: lines,
        first: dialog.first_line(text_width, lines, visible),
        visible,
    };
    let mut rows: Vec<DialogRow> = question
        .into_iter()
        .skip(window.first)
        .take(visible)
        .map(DialogRow::Text)
        .collect();
    let cuts_page = matches!(rows.last(), Some(DialogRow::Text(line)) if line.on_page);
    if air {
        rows.push(DialogRow::Text(Line {
            on_page: cuts_page,
            ..Line::default()
        }));
    }
    if !whole {
        rows.push(DialogRow::Position(window, cuts_page));
    }
    if air || (whole && separator > 0) {
        rows.push(DialogRow::Blank);
    }
    rows.extend((0..answers).map(DialogRow::Choice));
    if footer {
        rows.extend([DialogRow::Blank, DialogRow::Hint]);
    }
    (rows, Some(window))
}

/// Rows of the dialog when all of it fits, without its title.
fn whole_rows(dialog: &DialogSnapshot, lines: usize) -> usize {
    lines + usize::from(lines > 0) + dialog.choices.len() + DIALOG_FOOTER_ROWS
}

fn dialog_layout(dialog: &DialogSnapshot, cols: u16, rows: u16) -> Option<DialogLayout> {
    let edges = TEXT_AT + RIGHT_PAD;
    if cols <= edges || rows < 2 || dialog.choices.is_empty() {
        return None;
    }
    let key_cols = key_cols(&dialog.choices);
    let title = marked_title(dialog);
    let asker = asker(dialog);
    let notes = dialog.choices.iter().map(|c| width(&c.note));
    let notes = notes.max().filter(|widest| *widest > 0);
    let notes = notes.map_or(0, |widest| NOTE_GAP + widest.max(width(WAITS_NOTE)));
    let answers = dialog.choices.iter();
    let answers = answers.map(|c| key_cols + width(&c.label) + notes);
    let longest = answers
        .chain([keys_width(&DIALOG_KEYS), head_width(&title, &asker)])
        .max()
        .unwrap_or(0)
        .min(MAX_TEXT_WIDTH);
    let text_width = longest
        .max(text::widest(dialog))
        .min(usize::from(cols - edges));
    let question = question(dialog, text_width);
    let screen = usize::from(rows);
    let airy_head = head(dialog, text_width, true);
    let fits = airy_head.len() + DIALOG_AIR_ROWS + whole_rows(dialog, question.len()) <= screen;
    let airy = fits || screen >= DIALOG_AIRY_SCREEN_ROWS;
    let (head, air) = if airy {
        (airy_head, DIALOG_AIR_ROWS)
    } else {
        (head(dialog, text_width, false), 0)
    };
    let room = screen.saturating_sub(head.len() + air);
    let (all, window) = dialog_rows(dialog, question, text_width, room);

    let cells = |n: usize| u16::try_from(n).unwrap_or(rows);
    let width = u16::try_from(text_width).unwrap_or(cols) + edges;
    let height = cells(head.len() + air + all.len()).min(rows);
    let top = (rows - height) / 2;
    let head_top = top + u16::from(airy);
    Some(DialogLayout {
        area: Rect {
            row: top,
            col: (cols - width) / 2,
            width,
            height,
        },
        text_width,
        head_top,
        rows_top: head_top + cells(head.len()) + u16::from(airy),
        head,
        key_cols,
        rows: all,
        window,
    })
}

/// The part of the question a `cols` x `rows` screen shows, for
/// [`DialogSnapshot::shown`]; `None` when it shows nothing of the dialog.
#[must_use]
pub fn dialog_window(dialog: &DialogSnapshot, cols: u16, rows: u16) -> Option<DialogWindow> {
    dialog_layout(dialog, cols, rows)?.window
}

/// Which answer of `dialog` is at screen cell (`row`, `col`), for a mouse
/// click; `None` outside the answers.
#[must_use]
pub fn dialog_hit_test(
    dialog: &DialogSnapshot,
    cols: u16,
    rows: u16,
    row: u16,
    col: u16,
) -> Option<usize> {
    let layout = dialog_layout(dialog, cols, rows)?;
    let inner = row.checked_sub(layout.rows_top)?;
    if !(layout.area.col..layout.area.col + layout.area.width).contains(&col) {
        return None;
    }
    match layout.rows.get(usize::from(inner))? {
        DialogRow::Choice(index) => Some(*index),
        _ => None,
    }
}

/// Draws the standard choice dialog centered on the screen, over what is
/// already there, dimmed: who asks, the question, the answers (the selected
/// one highlighted, each after its shortcut), and a line that names the keys.
/// A question that does not fit says how much is below, and its answers stay
/// muted until the last line was on the screen, but for the early ones.
pub fn render_dialog(dialog: &DialogSnapshot, grid: &mut CellGrid, theme: &UiTheme) {
    let Some(layout) = dialog_layout(dialog, grid.width(), grid.height()) else {
        let label = if dialog.title.trim().is_empty() {
            "Dialog"
        } else {
            dialog.title.as_str()
        };
        render_compact_fallback(grid, label, "Esc", theme);
        return;
    };
    grid.dim(theme);
    let bar = theme.care_fg(dialog.kind).unwrap_or(theme.gutter_fg);
    fill_block(grid, layout.area, bar, theme);
    let title_fg = theme.care_fg(dialog.kind).unwrap_or(theme.float_fg);
    for (row, line) in (layout.head_top..).zip(&layout.head) {
        let at = (row, layout.text_col());
        let texts = (line.title.as_str(), line.asker.as_str());
        put_head(grid, at, texts, layout.text_width, title_fg, theme);
    }

    let answerable = layout.window.is_some_and(|w| dialog.answerable_with(w));
    // The cursor marks the selected answer, or else the last status line.
    let mut cursor = (layout.rows_top, layout.text_col());
    for (i, line) in layout.rows.iter().enumerate() {
        let row = layout.rows_top + u16::try_from(i).unwrap_or(0);
        let on_cursor = draw_row(dialog, line, answerable, &layout, row, grid, theme);
        if on_cursor {
            let on_page = matches!(line, DialogRow::Position(_, true));
            let edge = if on_page { TEXT_AT } else { 0 };
            cursor = (row, layout.text_col() + edge);
        }
    }
    grid.set_cursor(Some(cursor), CursorShape::Block);
}

/// Draws `line` on `row`. Whether the cursor goes there, unless a later row
/// asks for it too.
fn draw_row(
    dialog: &DialogSnapshot,
    line: &DialogRow,
    answerable: bool,
    layout: &DialogLayout,
    row: u16,
    grid: &mut CellGrid,
    theme: &UiTheme,
) -> bool {
    let reads = layout.window.is_some_and(|w| w.visible < w.total);
    let keys: &[KeyHint] = match (answerable, reads) {
        (false, _) => &DIALOG_READ_KEYS,
        (true, true) => &DIALOG_END_KEYS,
        (true, false) => &DIALOG_KEYS,
    };
    let at = (row, layout.text_col());
    let (text, fg, modifiers, on_cursor) = match line {
        DialogRow::Blank => return false,
        DialogRow::Hint => {
            put_keys(grid, at, keys, layout.text_width, theme);
            return false;
        }
        DialogRow::Choice(index) => {
            draw_choice(dialog, *index, answerable, layout, row, grid, theme);
            return answerable && *index == dialog.selected;
        }
        DialogRow::Position(window, on_page) => {
            let Some(spans) = position_text(*window, answerable, layout.text_width) else {
                put_keys(grid, at, keys, layout.text_width, theme);
                return false;
            };
            let line = Line {
                spans,
                on_page: *on_page,
            };
            draw_line(&line, dialog.kind, at, layout.text_width, grid, theme);
            return true;
        }
        DialogRow::TooSmall => {
            let text = DIALOG_TOO_SMALL.to_owned();
            (text, theme.more_msg_fg, CellModifiers::NONE, true)
        }
        DialogRow::Text(line) => {
            draw_line(line, dialog.kind, at, layout.text_width, grid, theme);
            return false;
        }
    };
    let span = [(text, fg, modifiers)];
    put_spans(grid, row, at.1, &span, layout.text_width, theme.block_bg());
    on_cursor
}

/// Draws the answer at `index` on `row`, after its shortcut letter. One that
/// cannot be picked yet is muted and has no highlight.
fn draw_choice(
    dialog: &DialogSnapshot,
    index: usize,
    answerable: bool,
    layout: &DialogLayout,
    row: u16,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let choice = &dialog.choices[index];
    let muted = theme.muted_on(theme.block_bg());
    let waits = !answerable && !choice.early;
    let (label_fg, key_fg) = if waits {
        (muted, muted)
    } else {
        (theme.float_fg, theme.dialog_key_fg)
    };
    let (look, state) = if answerable && index == dialog.selected {
        let care = theme.care_fg(dialog.kind);
        let look = select_care_row(grid, row, layout.area, care, theme);
        (look, CellModifiers::BOLD | CellModifiers::MARKED)
    } else {
        (BlockRow::plain(theme.block_bg()), CellModifiers::NONE)
    };
    let key = choice.shortcut.map(String::from).unwrap_or_default();
    let gap = layout.key_cols.saturating_sub(width(&key));
    let mut spans = vec![
        (key, key_fg, state | CellModifiers::BOLD),
        (" ".repeat(gap), label_fg, state),
        (choice.label.clone(), label_fg, state),
    ];
    let note = if waits { WAITS_NOTE } else { &choice.note };
    let labels = dialog.choices.iter().map(|c| width(&c.label));
    let note_at = labels.max().unwrap_or(0) + NOTE_GAP;
    if !choice.note.is_empty() && layout.key_cols + note_at + width(note) <= layout.text_width {
        let gap = " ".repeat(note_at - width(&choice.label));
        spans.push((format!("{gap}{note}"), muted, CellModifiers::NONE));
    }
    look.put(grid, (row, layout.text_col()), &spans, layout.text_width);
}

#[cfg(test)]
#[path = "dialog_tests.rs"]
mod tests;
