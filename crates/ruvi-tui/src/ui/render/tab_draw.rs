//! Drawing one tab of the tabline.

use ruvi_core::diagnostics::DiagnosticSeverity;
use ruvi_core::editor::TabClose;

use super::{CellGrid, CellModifiers, Color, TablineTheme, UiTheme, write_span};
use crate::ui::tabline::{LEAD_COLS, MarkKind, TabMark, TabSpan};

/// A line in the middle of its column. Drawn in the bar's color on a block's,
/// it leaves a stripe at the left, a gap, and the start of the block.
const GAP: &str = "┃";
/// A stripe at the left of its column, for a bar without a color of its own.
const STRIPE: &str = "▎";
/// The dotted stripe of the preview tab.
const PREVIEW_STRIPE: &str = "┋";
/// What comes before a count of errors without colors.
const ERROR_LETTER: &str = "E";

/// Text and background of a block that is set apart from its bar.
#[derive(Clone, Copy)]
struct Ink {
    fg: Color,
    bg: Color,
    mods: CellModifiers,
}

/// Draws one tab. The current tab, and the one under the mouse in its own
/// colors, is a block set apart by a stripe and a gap; the others are only
/// their names. The current tab also carries [`CellModifiers::MARKED`] across
/// its span, so it remains distinct under `NO_COLOR`, and its label is bold, as
/// Neovim's `TabLineSel`. The preview tab has a dotted stripe in every state,
/// the word `preview` while it shows, and an italic label. The close icon
/// shows on the tabs [`TabClose::shows`] picks, unless a mark is there.
pub(super) fn draw_tab(grid: &mut CellGrid, span: &TabSpan, tab_close: &TabClose, theme: &UiTheme) {
    let t = &theme.tabline;
    let (fg, bg, mods, mut label_mods) = if span.active {
        let mods = CellModifiers::MARKED;
        (t.active_fg, t.active_bg, mods, mods | CellModifiers::BOLD)
    } else if span.hovered {
        let mods = CellModifiers::NONE;
        (t.hover_text(), t.hover_bg, mods, mods)
    } else {
        (t.fg, t.bg, CellModifiers::NONE, CellModifiers::NONE)
    };
    if span.preview {
        label_mods |= CellModifiers::ITALIC;
    }
    let ink = Ink { fg, bg, mods };
    let (start, end) = (span.start, span.end);
    let blank = " ".repeat(usize::from(end.saturating_sub(start)));
    let _ = write_span(grid, 0, start, end, &blank, fg, bg, mods);
    let apart = span.active || span.hovered;
    if span.preview {
        let (dots, bar) = if apart {
            (t.dots(bg, fg), t.fill_bg)
        } else {
            (fg, bg)
        };
        let _ = write_span(grid, 0, start, end, PREVIEW_STRIPE, dots, bar, mods);
    } else if apart {
        draw_stripe(grid, span, bg, t.fill_bg, mods);
    }
    let word_at = start.saturating_add(LEAD_COLS);
    let gray = if span.active {
        t.preview_gray()
    } else if span.hovered {
        t.hover_preview_gray()
    } else {
        fg
    };
    let _ = write_span(grid, 0, word_at, end, span.word, gray, bg, mods);
    let label_at = start.saturating_add(span.label_at);
    let _ = write_span(grid, 0, label_at, end, &span.label, fg, bg, label_mods);
    if let Some(mark) = &span.mark {
        draw_mark(grid, mark, end, ink, theme);
    } else if let Some(close_col) = span.close
        && tab_close.shows(span.active, span.hovered)
    {
        let icon = &tab_close.icon;
        let close_fg = TablineTheme::readable_fg(t.close_fg, fg, bg);
        let _ = write_span(grid, 0, close_col, end, icon, close_fg, bg, mods);
    }
}

/// The stripe and the gap that start a tab with the background `block`, on a
/// bar with the background `bar`.
fn draw_stripe(grid: &mut CellGrid, span: &TabSpan, block: Color, bar: Color, mods: CellModifiers) {
    let (glyph, fg, bg) = if bar == Color::Reset {
        // The terminal's own background can't be the color of a line.
        (STRIPE, block, bar)
    } else {
        (GAP, bar, block)
    };
    let _ = write_span(grid, 0, span.start, span.end, glyph, fg, bg, mods);
}

/// The dot of an unsaved tab in the colors of its name, or its count of
/// errors as a small block.
fn draw_mark(grid: &mut CellGrid, mark: &TabMark, end: u16, tab: Ink, theme: &UiTheme) {
    let Ink { fg, bg, mods } = tab;
    let (fg, bg, mods) = match mark.kind {
        MarkKind::Unsaved => (fg, bg, mods),
        MarkKind::Errors => {
            let (text, fill) = theme.diagnostic_block(DiagnosticSeverity::Error);
            (text, fill, mods | CellModifiers::BOLD)
        }
    };
    let _ = write_span(grid, 0, mark.start, end, &mark.text, fg, bg, mods);
    if theme.no_color && mark.kind == MarkKind::Errors {
        let _ = write_span(grid, 0, mark.start, end, ERROR_LETTER, fg, bg, mods);
    }
}
