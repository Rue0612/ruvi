//! Draws the work progress window of [`ruvi_core::overlays`] in the
//! bottom-right corner, and the colored lines it shares with the dialog.

use ruvi_core::overlays::ProgressSnapshot;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::render::{UiTheme, draw_rounded_box};
use crate::ui::sanitize::sanitize_text;

/// Spinner frames (fidget.nvim's default `dots`).
const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
/// Shown after a server whose work all finished (fidget.nvim's `done_icon`).
const DONE_ICON: &str = "✔";
/// Columns between a progress message and the work title.
const PROGRESS_GAP: usize = 2;
/// Widest progress window, border included.
const PROGRESS_MAX_WIDTH: u16 = 60;
/// Rows kept free under the progress window: the statusline and the
/// command line.
const PROGRESS_BOTTOM_ROWS: u16 = 2;
/// Columns kept free right of the progress window.
const PROGRESS_RIGHT_MARGIN: u16 = 1;
/// The border's share of a box: one cell on each side.
pub(super) const BORDER: u16 = 2;
/// Marks text cut to fit.
const ELLIPSIS: &str = "…";

/// One colored piece of a line.
pub(super) type Span = (String, Color, CellModifiers);

pub(super) fn width(text: &str) -> usize {
    UnicodeWidthStr::width(text)
}

fn spans_width(spans: &[Span]) -> usize {
    spans.iter().map(|(text, ..)| width(text)).sum()
}

/// Writes `spans` from `col` on `row`, cut at `max` columns (with an
/// ellipsis when something was cut).
pub(super) fn put_spans(
    grid: &mut CellGrid,
    row: u16,
    col: u16,
    spans: &[Span],
    max: usize,
    bg: Color,
) {
    let total = spans_width(spans);
    let limit = if total > max {
        max.saturating_sub(width(ELLIPSIS))
    } else {
        max
    };
    let mut used = 0usize;
    let mut last_fg = None;
    'spans: for (text, fg, modifiers) in spans {
        for g in sanitize_text(text).graphemes(true) {
            let gw = width(g);
            if gw == 0 {
                continue;
            }
            if used + gw > limit {
                break 'spans;
            }
            let c = col.saturating_add(u16::try_from(used).unwrap_or(u16::MAX));
            grid.set_cell(row, c, g, *fg, bg, None, *modifiers);
            if gw == 2 {
                grid.set_continuation(row, c + 1, *fg, bg, None, *modifiers);
            }
            used += gw;
            last_fg = Some(*fg);
        }
    }
    if total > max
        && let Some(fg) = last_fg
    {
        let c = col.saturating_add(u16::try_from(used).unwrap_or(u16::MAX));
        grid.set_cell(row, c, ELLIPSIS, fg, bg, None, CellModifiers::NONE);
    }
}

/// Draws the progress window above the statusline, at the right edge.
/// Lines that do not fit are dropped from the top (the oldest work).
pub fn render_progress(progress: &ProgressSnapshot, grid: &mut CellGrid, theme: &UiTheme) {
    let mut lines: Vec<Vec<Span>> = Vec::new();
    for group in &progress.groups {
        let icon = if group.done() {
            DONE_ICON
        } else {
            SPINNER[progress.frame % SPINNER.len()]
        };
        lines.push(vec![
            (
                group.name.clone(),
                theme.progress_title_fg,
                CellModifiers::BOLD,
            ),
            (" ".to_owned(), theme.float_fg, CellModifiers::NONE),
            (icon.to_owned(), theme.progress_icon_fg, CellModifiers::NONE),
        ]);
        for item in &group.items {
            let title_fg = if item.done {
                theme.progress_done_fg
            } else {
                theme.progress_running_fg
            };
            lines.push(vec![
                (item.message.clone(), theme.float_fg, CellModifiers::NONE),
                (
                    " ".repeat(PROGRESS_GAP),
                    theme.float_fg,
                    CellModifiers::NONE,
                ),
                (item.title.clone(), title_fg, CellModifiers::NONE),
            ]);
        }
    }

    let (cols, rows) = (grid.width(), grid.height());
    let max_width = PROGRESS_MAX_WIDTH.min(cols.saturating_sub(PROGRESS_RIGHT_MARGIN));
    let max_height = rows.saturating_sub(PROGRESS_BOTTOM_ROWS);
    if max_width <= BORDER || max_height <= BORDER || lines.is_empty() {
        return;
    }
    let text_rows = usize::from(max_height - BORDER);
    let shown = &lines[lines.len().saturating_sub(text_rows)..];
    let text_width = shown
        .iter()
        .map(|l| spans_width(l))
        .max()
        .unwrap_or(0)
        .min(usize::from(max_width - BORDER));
    let box_width = u16::try_from(text_width).unwrap_or(max_width) + BORDER;
    let box_height = u16::try_from(shown.len()).unwrap_or(max_height) + BORDER;
    let top = max_height - box_height;
    let left = cols - PROGRESS_RIGHT_MARGIN - box_width;
    draw_rounded_box(
        grid,
        top,
        left,
        box_width,
        box_height,
        None,
        theme.float_border_fg,
        theme.float_bg,
    );
    for (i, line) in shown.iter().enumerate() {
        let row = top + 1 + u16::try_from(i).unwrap_or(0);
        put_spans(grid, row, left + 1, line, text_width, theme.float_bg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruvi_core::overlays::{ProgressGroup, ProgressItem};

    fn row_text(grid: &CellGrid, row: u16) -> String {
        grid.row_raw_text(row)
    }

    fn progress(done: bool) -> ProgressSnapshot {
        ProgressSnapshot {
            groups: vec![ProgressGroup {
                name: "rust_analyzer".into(),
                items: vec![ProgressItem {
                    title: "cargo clippy".into(),
                    message: "3/12: ruvi-core (25%)".into(),
                    done,
                }],
            }],
            frame: 11,
        }
    }

    #[test]
    fn progress_sits_in_the_bottom_right_corner_above_the_statusline() {
        let theme = UiTheme::default();
        let mut grid = CellGrid::new(80, 24);
        render_progress(&progress(false), &mut grid, &theme);
        // Two text rows plus the border end right above the statusline (22).
        let bottom = 24 - PROGRESS_BOTTOM_ROWS - 1;
        assert!(row_text(&grid, bottom).trim_end().ends_with('╯'));
        assert!(row_text(&grid, bottom - 3).trim_end().ends_with('╮'));
        let header = row_text(&grid, bottom - 2);
        // frame 11 wraps to the second spinner frame.
        assert!(header.contains("rust_analyzer ⠙"), "{header:?}");
        let item = row_text(&grid, bottom - 1);
        assert!(
            item.contains("3/12: ruvi-core (25%)  cargo clippy"),
            "{item:?}"
        );
        // One free column at the right edge, rounded border.
        assert_eq!(row_text(&grid, bottom).chars().last(), Some(' '));
        assert!(row_text(&grid, bottom).contains('╰'));

        let mut grid = CellGrid::new(80, 24);
        render_progress(&progress(true), &mut grid, &theme);
        assert!(row_text(&grid, bottom - 2).contains("rust_analyzer ✔"));
    }

    #[test]
    fn progress_uses_theme_colors() {
        let theme = UiTheme::default();
        let mut grid = CellGrid::new(80, 24);
        render_progress(&progress(false), &mut grid, &theme);
        let bottom = 24 - PROGRESS_BOTTOM_ROWS - 1;
        let header = row_text(&grid, bottom - 2);
        let col = u16::try_from(header.find("rust_analyzer").unwrap()).unwrap();
        let cell = grid.get(bottom - 2, col).unwrap();
        assert_eq!(cell.fg, theme.progress_title_fg);
        assert_eq!(cell.bg, theme.float_bg);
    }

    #[test]
    fn a_tiny_terminal_draws_nothing_and_does_not_panic() {
        let theme = UiTheme::default();
        for (w, h) in [(0, 0), (2, 2), (3, 4), (10, 3)] {
            let mut grid = CellGrid::new(w, h);
            render_progress(&progress(false), &mut grid, &theme);
        }
    }
}
