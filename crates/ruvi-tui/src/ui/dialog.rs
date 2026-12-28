//! Draws the standard choice dialog of [`ruvi_core::overlays`] in the middle
//! of the screen.

use ruvi_core::overlays::{DialogChoice, DialogSnapshot, DialogWindow};

use crate::ui::grid::{CellGrid, CellModifiers, CursorShape};
use crate::ui::overlays::{BORDER, put_spans, render_compact_fallback, width};
use crate::ui::render::{PluginRole, UiTheme, draw_rounded_box};
use crate::ui::responsive::wrap_text as wrap;
use crate::ui::sanitize::sanitize_text;
use crate::ui::selection::{SELECTION_MARKER, SELECTION_MARKER_WIDTH, SELECTION_PADDING};

/// Spaces between the dialog's border and its text.
const DIALOG_PADDING: u16 = 1;
/// Widest dialog text, without border and padding.
const DIALOG_MAX_TEXT_WIDTH: usize = 64;
/// Fewest columns between an answer and its shortcut letter.
const DIALOG_SHORTCUT_GAP: usize = 2;
/// The dialog's last line: the keys every choice dialog reads.
const DIALOG_HINT: &str = "j/k move · Enter choose · Esc cancel";
/// Compact hint when the viewport is too narrow for the full hint line.
const DIALOG_COMPACT_HINT: &str = "j/k · Enter · Esc";
/// The dialog's last line while the question goes on below.
const DIALOG_READ_HINT: &str = "j read on · Esc cancel";
/// Compact [`DIALOG_READ_HINT`].
const DIALOG_COMPACT_READ_HINT: &str = "j · Esc";
/// Shown only when a glyph cannot physically fit in the inner text width.
const DIALOG_TOO_SMALL: &str = "Esc cancels · enlarge the window to answer";
/// Rows under the answers: an empty one and the keys.
const DIALOG_FOOTER_ROWS: usize = 2;
/// Rows of the line count under a question that does not fit.
const POSITION_ROWS: usize = 1;

/// One row inside the dialog's border.
enum DialogRow {
    /// A line of the question.
    Text(String),
    /// An empty separator line.
    Blank,
    /// The answer at this index.
    Choice(usize),
    /// Which lines of a long question these are.
    Position(DialogWindow),
    /// The line that names the keys.
    Hint,
    /// All there is when the screen has no room for the dialog.
    TooSmall,
}

/// Where the dialog sits and what each of its inner rows holds. Shared by
/// the renderer and [`dialog_hit_test`] so a click lands on what is drawn.
struct DialogLayout {
    top: u16,
    left: u16,
    width: u16,
    height: u16,
    text_width: usize,
    rows: Vec<DialogRow>,
    window: Option<DialogWindow>,
}

impl DialogLayout {
    /// First column of the text.
    const fn text_col(&self) -> u16 {
        self.left + 1 + DIALOG_PADDING
    }
}

fn choice_width(choice: &DialogChoice) -> usize {
    let shortcut = choice
        .shortcut
        .map_or(0, |s| DIALOG_SHORTCUT_GAP + width(&s.to_string()));
    SELECTION_MARKER_WIDTH + width(&choice.label) + shortcut
}

/// Draws as a space and isn't one: the braille pattern without dots.
const BLANK_PATTERN: char = '\u{2800}';

/// `paragraph` as it is drawn: a character that can't be seen is its code,
/// and any run of blanks is one space. Its width is the one on the screen, and
/// it begins a new row only where the last one is full.
fn plain(paragraph: &str) -> String {
    let shown = sanitize_text(paragraph);
    let words = shown.split(|c: char| c.is_whitespace() || c == BLANK_PATTERN);
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    words.join(" ")
}

/// Before every row of a list, so that none looks like a paragraph.
const LIST_INDENT: &str = "  ";

/// The lines of the question, wrapped at `text_width`; an empty string
/// separates two paragraphs, and a list has none.
fn question(dialog: &DialogSnapshot, text_width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for (at, paragraph) in dialog.body.iter().enumerate() {
        if dialog.list.contains(&at) {
            let room = text_width.saturating_sub(width(LIST_INDENT)).max(1);
            let rows = wrap(&plain(paragraph), room).into_iter();
            lines.extend(rows.map(|row| format!("{LIST_INDENT}{row}")));
            continue;
        }
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines.extend(wrap(&plain(paragraph), text_width));
    }
    lines
}

/// The dialog's inner rows for `room` rows, and the part of the question
/// they show. When vertical room cannot fit a line of the question plus every
/// answer at once, switches to a unified vertically scrollable viewport across
/// question lines and choices instead of collapsing to `DIALOG_TOO_SMALL`.
fn dialog_rows(
    dialog: &DialogSnapshot,
    question: Vec<String>,
    text_width: usize,
    room: usize,
) -> (Vec<DialogRow>, Option<DialogWindow>) {
    let answers = dialog.choices.len();
    let lines = question.len();
    let separator = usize::from(lines > 0);
    let readable = question.iter().all(|line| width(line) <= text_width);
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
            rows.push(DialogRow::Position(window));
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
    if !whole {
        rows.push(DialogRow::Position(window));
    } else if separator > 0 {
        rows.push(DialogRow::Blank);
    }
    rows.extend((0..answers).map(DialogRow::Choice));
    if footer {
        rows.extend([DialogRow::Blank, DialogRow::Hint]);
    }
    (rows, Some(window))
}

fn dialog_layout(dialog: &DialogSnapshot, cols: u16, rows: u16) -> Option<DialogLayout> {
    let frame = BORDER + 2 * DIALOG_PADDING;
    if cols <= frame || rows <= BORDER || dialog.choices.is_empty() {
        return None;
    }
    let longest = dialog
        .body
        .iter()
        .map(|p| width(LIST_INDENT) + width(&plain(p)))
        .chain(dialog.choices.iter().map(choice_width))
        .chain([
            width(DIALOG_HINT),
            width(&dialog.title) + usize::from(frame),
        ])
        .max()
        .unwrap_or(0);
    let text_width = longest
        .min(DIALOG_MAX_TEXT_WIDTH)
        .min(usize::from(cols - frame));
    let room = usize::from(rows - BORDER);
    let (all, window) = dialog_rows(dialog, question(dialog, text_width), text_width, room);

    let width = u16::try_from(text_width).unwrap_or(cols) + frame;
    let height = u16::try_from(all.len()).unwrap_or(rows) + BORDER;
    Some(DialogLayout {
        top: (rows - height) / 2,
        left: (cols - width) / 2,
        width,
        height,
        text_width,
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
    let inner = row.checked_sub(layout.top + 1)?;
    if col <= layout.left || col >= layout.left + layout.width - 1 {
        return None;
    }
    match layout.rows.get(usize::from(inner))? {
        DialogRow::Choice(index) => Some(*index),
        _ => None,
    }
}

/// `Lines 1-9 of 30`, and that the rest has to be read first.
fn position_text(window: DialogWindow, answerable: bool, text_width: usize) -> String {
    if window.first >= window.lines {
        let (hint, compact) = if answerable {
            (DIALOG_HINT, DIALOG_COMPACT_HINT)
        } else {
            (DIALOG_READ_HINT, DIALOG_COMPACT_READ_HINT)
        };
        let fits = text_width >= width(hint);
        return if fits { hint } else { compact }.to_owned();
    }
    let q_end = (window.first + window.visible).min(window.lines);
    let (first, last) = (window.first + 1, q_end.max(window.first + 1));
    let rest = if answerable {
        ""
    } else {
        " · read to the end to answer"
    };
    let full = format!("Lines {first}-{last} of {}{rest}", window.lines);
    if width(&full) <= text_width {
        return full;
    }
    if answerable {
        format!("{first}-{last}/{} · j/k", window.lines)
    } else {
        format!("{first}-{last}/{} · j scroll", window.lines)
    }
}

/// Draws the standard choice dialog centered on the screen: the question,
/// the answers (the selected one highlighted, each with its shortcut), and
/// a line that names the keys. A question that does not fit shows which
/// lines are on the screen, and its answers stay dimmed until the last one was.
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
    draw_rounded_box(
        grid,
        layout.top,
        layout.left,
        layout.width,
        layout.height,
        Some(&dialog.title),
        theme.float_border_fg,
        theme.float_bg,
    );
    let answerable = layout.window.is_some_and(|w| dialog.answerable_with(w));
    let hint = if answerable {
        DIALOG_HINT
    } else {
        DIALOG_READ_HINT
    };
    let mut selected_row = None;
    let mut position_row = None;
    let mut too_small_row = None;
    let mut hint_row = None;
    for (i, line) in layout.rows.iter().enumerate() {
        let row = layout.top + 1 + u16::try_from(i).unwrap_or(0);
        let (text, fg) = match line {
            DialogRow::Text(text) => (text.clone(), theme.float_fg),
            DialogRow::Blank => continue,
            DialogRow::Position(window) => {
                position_row = Some(row);
                (
                    position_text(*window, answerable, layout.text_width),
                    theme.more_msg_fg,
                )
            }
            DialogRow::Hint => {
                hint_row = Some(row);
                (hint.to_owned(), theme.float_border_fg)
            }
            DialogRow::TooSmall => {
                too_small_row = Some(row);
                (DIALOG_TOO_SMALL.to_owned(), theme.more_msg_fg)
            }
            DialogRow::Choice(index) => {
                if answerable && *index == dialog.selected {
                    selected_row = Some(row);
                }
                draw_choice(dialog, *index, answerable, &layout, row, grid, theme);
                continue;
            }
        };
        put_spans(
            grid,
            row,
            layout.text_col(),
            &[(text, fg, CellModifiers::NONE)],
            layout.text_width,
            theme.float_bg,
        );
    }
    let cursor_row = selected_row
        .or(position_row)
        .or(too_small_row)
        .or(hint_row)
        .unwrap_or(layout.top + 1);
    grid.set_cursor(Some((cursor_row, layout.text_col())), CursorShape::Block);
}

/// Draws the answer at `index` on `row`. One that cannot be picked yet has
/// no marker or highlight.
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
    let selected = answerable && index == dialog.selected;
    let (label_fg, key_fg) = if answerable {
        (theme.float_fg, theme.dialog_key_fg)
    } else {
        let muted = theme.plugin_fg(PluginRole::Muted);
        (muted, muted)
    };
    let bg = if selected {
        theme.dialog_selected_bg
    } else {
        theme.float_bg
    };
    // The highlight spans the padding too, like a menu row.
    for c in layout.left + 1..layout.left + layout.width - 1 {
        grid.set_cell(row, c, " ", theme.float_fg, bg, None, CellModifiers::NONE);
    }
    let (marker, marker_mods, label_mods) = if selected {
        (SELECTION_MARKER, CellModifiers::BOLD, CellModifiers::BOLD)
    } else {
        (SELECTION_PADDING, CellModifiers::NONE, CellModifiers::NONE)
    };
    if let Some(shortcut) = choice.shortcut {
        let key = shortcut.to_string();
        let key_w = width(&key);
        let used = SELECTION_MARKER_WIDTH + width(&choice.label);
        if used + DIALOG_SHORTCUT_GAP + key_w <= layout.text_width {
            let gap = layout.text_width.saturating_sub(used + key_w);
            let spans = vec![
                (marker.to_owned(), theme.dialog_key_fg, marker_mods),
                (choice.label.clone(), label_fg, label_mods),
                (" ".repeat(gap), theme.float_fg, CellModifiers::NONE),
                (key, key_fg, CellModifiers::BOLD),
            ];
            put_spans(grid, row, layout.text_col(), &spans, layout.text_width, bg);
            return;
        }
        if layout.text_width > SELECTION_MARKER_WIDTH + key_w + 1 {
            let label_budget = layout.text_width - key_w - 1;
            let spans = vec![
                (marker.to_owned(), theme.dialog_key_fg, marker_mods),
                (choice.label.clone(), label_fg, label_mods),
            ];
            put_spans(grid, row, layout.text_col(), &spans, label_budget, bg);
            let key_col = layout.text_col() + u16::try_from(layout.text_width - key_w).unwrap_or(0);
            put_spans(
                grid,
                row,
                key_col,
                &[(key, key_fg, CellModifiers::BOLD)],
                key_w,
                bg,
            );
            return;
        }
    }
    let spans = vec![
        (marker.to_owned(), theme.dialog_key_fg, marker_mods),
        (choice.label.clone(), label_fg, label_mods),
    ];
    put_spans(grid, row, layout.text_col(), &spans, layout.text_width, bg);
}

#[cfg(test)]
#[path = "dialog_tests.rs"]
mod tests;
