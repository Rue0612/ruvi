//! Drawing one tab of the tabline.

use ruvi_core::editor::TabClose;

use super::{CellGrid, CellModifiers, TablineTheme, UiTheme, write_span};
use crate::ui::tabline::TabSpan;

/// The mark before an inactive tab's label.
const MARK: &str = "┃";
/// The mark before the active tab's label.
const ACTIVE_MARK: &str = "▸";
/// The mark of the preview tab.
const PREVIEW_MARK: &str = "┋";

/// Draws one tab. Inactive tabs start with `┃` and the active tab starts with
/// `▸` (display width 1) and carries [`CellModifiers::MARKED`] across its span
/// so it remains distinct under `NO_COLOR`. The current tab's label is also
/// bold, as Neovim's `TabLineSel`. A tab under the mouse is lighter, and the
/// close icon shows on the tabs [`TabClose::shows`] picks, in the room every
/// tab keeps for it. The preview tab has a dotted mark (`┋`), gray also when
/// current, the gray word `preview` while it shows, and an italic label.
pub(super) fn draw_tab(grid: &mut CellGrid, span: &TabSpan, tab_close: &TabClose, theme: &UiTheme) {
    let t = &theme.tabline;
    let (fg, bg, label_mods, lead_fg) = if span.active {
        (
            t.active_fg,
            t.active_bg,
            CellModifiers::BOLD,
            t.indicator_fg,
        )
    } else if span.hovered {
        (
            t.hover_fg(),
            t.hover_bg,
            CellModifiers::NONE,
            t.inactive_indicator_fg,
        )
    } else {
        (t.fg, t.bg, CellModifiers::NONE, t.inactive_indicator_fg)
    };
    let base = if span.active {
        CellModifiers::MARKED
    } else {
        CellModifiers::NONE
    };
    let (start, end) = (span.start, span.end);
    let (mark, lead_fg, label_mods) = match (span.preview, span.active) {
        (false, true) => (ACTIVE_MARK, lead_fg, label_mods),
        (false, false) => (MARK, lead_fg, label_mods),
        (true, true) => (
            PREVIEW_MARK,
            t.preview_gray(),
            label_mods | CellModifiers::ITALIC,
        ),
        (true, false) => (PREVIEW_MARK, lead_fg, label_mods | CellModifiers::ITALIC),
    };
    let mut col = write_span(grid, 0, start, end, mark, lead_fg, bg, base);
    if let Some(count) = &span.count {
        col = write_span(
            grid,
            0,
            col,
            end,
            count,
            TablineTheme::readable_fg(t.count_fg, fg, bg),
            bg,
            base | CellModifiers::BOLD,
        );
    }
    if span.modified {
        col = write_span(grid, 0, col, end, "+", fg, bg, base);
    }
    if span.count.is_some() || span.modified {
        col = write_span(grid, 0, col, end, " ", fg, bg, base);
    }
    if !span.word.is_empty() {
        // Gray like the mark; on other tabs, the gray of their labels.
        let gray = if span.active || span.hovered {
            t.preview_gray_for(fg, bg)
        } else {
            t.fg
        };
        col = write_span(grid, 0, col, end, span.word, gray, bg, base);
        col = write_span(grid, 0, col, end, " ", fg, bg, base);
    }
    col = write_span(grid, 0, col, end, &span.label, fg, bg, base | label_mods);
    let blank = " ".repeat(usize::from(end.saturating_sub(col)));
    let _ = write_span(grid, 0, col, end, &blank, fg, bg, base);
    if let Some(close_col) = span.close
        && tab_close.shows(span.active, span.hovered)
    {
        let _ = write_span(
            grid,
            0,
            close_col,
            end,
            &tab_close.icon,
            TablineTheme::readable_fg(t.close_fg, fg, bg),
            bg,
            base,
        );
    }
}
