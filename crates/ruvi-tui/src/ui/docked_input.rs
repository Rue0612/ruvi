//! Draws a docked tab input (decision 0022): the prompt, then the wrapped
//! text, growing upward to [`INPUT_MAX_ROWS`] rows and scrolling after that.
//! The text, cursor and wrapping live in [`ruvi_core::text_input`].

use crate::ui::PluginRole;
use ruvi_core::layout::Rect;
use ruvi_core::text_input::TextInput;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::ui::docked_subject::{SubjectLine, render_subject};
use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::render::UiTheme;
use crate::ui::sanitize::sanitize_text;
use crate::ui::shown_text::{cells, shown_cells};

/// Most rows a docked input grows to before it scrolls.
pub const INPUT_MAX_ROWS: u16 = 8;

/// What to draw for one docked input.
#[derive(Clone, Copy, Debug)]
pub struct DockedInputView<'a> {
    /// Shown before the text (plugin text).
    pub prompt: &'a str,
    /// Shown, dimmed, while the box is empty (plugin text).
    pub placeholder: &'a str,
    /// The text and cursor.
    pub input: &'a TextInput,
    /// Whether keys go to the box (the cursor is drawn in it).
    pub focused: bool,
    /// Lines under the text, such as the images it carries.
    pub notes: &'a [String],
    /// Warning lines under the notes, such as skipped image attachments.
    pub warnings: &'a [String],
    /// The line over the box, only for [`render_docked_input`].
    pub subject: Option<&'a SubjectLine>,
}

/// Display width of the prompt, leaving at least one column for text.
fn prompt_width(prompt: &str, width: u16) -> u16 {
    let w = u16::try_from(UnicodeWidthStr::width(prompt)).unwrap_or(u16::MAX);
    w.min(width.saturating_sub(1))
}

/// Rows the box needs at `width` columns: one per wrapped row, at least
/// one, at most [`INPUT_MAX_ROWS`].
#[must_use]
pub fn docked_input_rows(view: &DockedInputView<'_>, width: u16) -> u16 {
    let prompt = sanitize_text(view.prompt);
    let text_width = width.saturating_sub(prompt_width(&prompt, width)).max(1);
    let rows = view.input.layout(usize::from(text_width)).rows.len();
    let extra = view.notes.len().saturating_add(view.warnings.len());
    u16::try_from(rows)
        .unwrap_or(u16::MAX)
        .clamp(1, INPUT_MAX_ROWS)
        .saturating_add(u16::try_from(extra).unwrap_or(u16::MAX))
        .saturating_add(u16::from(view.subject.is_some()))
}

/// Writes `text` from `(row, col)` up to column `end`, invisible characters
/// as codes; returns the next column.
fn put(
    grid: &mut CellGrid,
    (row, col): (u16, u16),
    end: u16,
    text: &str,
    colors: (Color, Color),
    theme: &UiTheme,
) -> u16 {
    let mut col = col;
    for g in text.graphemes(true) {
        let (shown, (fg, bg)) = shown_cells(g, colors, theme);
        for (_, piece, width) in cells(&shown) {
            let w = u16::try_from(width).unwrap_or(0);
            if w == 0 {
                continue;
            }
            if col + w > end {
                return col;
            }
            grid.set_cell(row, col, piece, fg, bg, None, CellModifiers::NONE);
            if w == 2 {
                grid.set_continuation(row, col + 1, fg, bg, None, CellModifiers::NONE);
            }
            col += w;
        }
    }
    col
}

/// Draws the box in `area`. Returns the screen `(row, col)` of the cursor
/// when the box is focused.
pub fn render_docked_input(
    view: &DockedInputView<'_>,
    area: Rect,
    grid: &mut CellGrid,
    theme: &UiTheme,
) -> Option<(u16, u16)> {
    let mut area = area;
    if let Some(subject) = view.subject
        && area.height > 1
    {
        render_subject(subject, area, grid, theme);
        area.row += 1;
        area.height -= 1;
    }
    render_input_box(view, area, theme.float_bg, grid, theme)
}

/// Space inside a field, before its text and after it.
const FIELD_PAD: u16 = 1;

/// The part of a field's row for its text.
#[must_use]
pub const fn field_text(area: Rect) -> Rect {
    Rect {
        col: area.col + FIELD_PAD,
        width: area.width.saturating_sub(2 * FIELD_PAD),
        ..area
    }
}

/// Draws the field of a window: a darker row with the text a little inside.
/// Returns where the cursor is when the field is focused.
pub fn render_field(
    view: &DockedInputView<'_>,
    area: Rect,
    grid: &mut CellGrid,
    theme: &UiTheme,
) -> Option<(u16, u16)> {
    let (fg, bg) = (theme.float_fg, theme.float_bg);
    for col in area.col..area.col + area.width {
        grid.set_cell(area.row, col, " ", fg, bg, None, CellModifiers::NONE);
    }
    render_input_box(view, field_text(area), bg, grid, theme)
}

/// [`render_docked_input`] over `bg`, for a field of a form.
pub fn render_input_box(
    view: &DockedInputView<'_>,
    area: Rect,
    bg: Color,
    grid: &mut CellGrid,
    theme: &UiTheme,
) -> Option<(u16, u16)> {
    if area.width == 0 || area.height == 0 {
        return None;
    }
    let fg = theme.float_fg;
    let end = area.col + area.width;
    for row in area.row..area.row + area.height {
        for col in area.col..end {
            grid.set_cell(row, col, " ", fg, bg, None, CellModifiers::NONE);
        }
    }
    let prompt = sanitize_text(view.prompt);
    let text_col = area.col + prompt_width(&prompt, area.width);
    let _ = put(
        grid,
        (area.row, area.col),
        text_col,
        &prompt,
        (theme.plugin_fg(PluginRole::Accent), bg),
        theme,
    );
    let extra =
        u16::try_from(view.notes.len().saturating_add(view.warnings.len())).unwrap_or(u16::MAX);
    let height = area.height.saturating_sub(extra).max(1);
    let note_lines = view
        .notes
        .iter()
        .map(|line| (line.as_str(), PluginRole::Muted))
        .chain(
            view.warnings
                .iter()
                .map(|line| (line.as_str(), PluginRole::Warn)),
        );
    for (row, (line, role)) in (area.row + height..area.row + area.height).zip(note_lines) {
        let colors = (theme.plugin_fg(role), bg);
        let line = sanitize_text(line);
        let _ = put(grid, (row, text_col), end, &line, colors, theme);
    }
    let layout = view.input.layout(usize::from(end - text_col));
    let text = view.input.text();
    if text.is_empty() {
        let placeholder = sanitize_text(view.placeholder);
        let _ = put(
            grid,
            (area.row, text_col),
            end,
            &placeholder,
            (theme.plugin_fg(PluginRole::Muted), bg),
            theme,
        );
    }
    let first = layout.cursor.0.saturating_sub(usize::from(height) - 1);
    for (offset, range) in layout.rows.iter().skip(first).enumerate() {
        let Ok(offset) = u16::try_from(offset) else {
            break;
        };
        if offset >= height {
            break;
        }
        let _ = put(
            grid,
            (area.row + offset, text_col),
            end,
            &text[range.clone()],
            (fg, bg),
            theme,
        );
    }
    let (cursor_row, cursor_col) = layout.cursor;
    let row = area.row + u16::try_from(cursor_row - first).ok()?;
    let col = (text_col + u16::try_from(cursor_col).ok()?).min(end - 1);
    view.focused.then_some((row, col))
}

#[cfg(test)]
#[path = "docked_input_tests.rs"]
mod tests;
