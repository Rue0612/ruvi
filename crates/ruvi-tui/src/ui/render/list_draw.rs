//! The panel of a quickfix or location-list window, in the shared box.

use unicode_width::UnicodeWidthStr;

use ruvi_core::layout::Rect;
use ruvi_core::list_panel::{ListPanel, ListRow, list_chrome};
use ruvi_core::quickfix::DiagSeverity;

use super::diagnostic_draw::{diagnostic_fg, diagnostic_sign};
use super::*;
use crate::ui::block::{Block, KeyHint, draw_block, select_block_row};
use crate::ui::overlays::{Span, put_spans};

/// What the keys of a list do.
const KEYS: &[KeyHint] = &[("Enter", "go"), ("j/k", "move"), ("Esc", "close")];
/// Columns between the parts of a row.
const GAP: usize = 3;

/// Draws `list` over the whole pane. Answers where the terminal cursor goes:
/// on the selected row, when the window has the focus.
pub(super) fn render_list(
    pane: &PaneView<'_>,
    list: &ListPanel,
    (width, height): (u16, u16),
    grid: &mut CellGrid,
    theme: &UiTheme,
) -> Option<(u16, u16)> {
    let (above, below) = list_chrome(height);
    let block = Block {
        title: if above > 0 { &list.title } else { "" },
        beside: if above > 0 { &list.beside } else { "" },
        keys: if below > 0 { KEYS } else { &[] },
        airy: below > 0,
        ..Block::default()
    };
    let area = Rect {
        row: pane.rect.row,
        col: pane.rect.col,
        width,
        height,
    };
    let inner = draw_block(grid, area, &block, theme);
    let selected = pane.cursor.0.0.saturating_sub(pane.top_visual_row.0);
    let place_width = list.rows.iter().map(|r| r.place.width()).max().unwrap_or(0);
    let mut cursor = None;
    for (index, (row, entry)) in (inner.row..inner.row + inner.height)
        .zip(&list.rows)
        .enumerate()
    {
        let is_selected = index == selected;
        let bg = if is_selected {
            cursor = pane.active.then_some((row, inner.col));
            select_block_row(grid, row, area, theme)
        } else {
            theme.block_bg()
        };
        put_row(
            grid,
            (row, inner),
            entry,
            (place_width, is_selected, bg),
            theme,
        );
    }
    cursor
}

/// Writes one entry: its mark, place and text, and its code at the right.
fn put_row(
    grid: &mut CellGrid,
    (row, inner): (u16, Rect),
    entry: &ListRow,
    (place_width, selected, bg): (usize, bool, Color),
    theme: &UiTheme,
) {
    let muted = theme.gutter_fg;
    let bold = if selected {
        CellModifiers::BOLD | CellModifiers::MARKED
    } else {
        CellModifiers::NONE
    };
    let mut spans: Vec<Span> = Vec::new();
    if let Some(severity) = entry.severity {
        let severity = match severity {
            DiagSeverity::Error => DiagnosticSeverity::Error,
            DiagSeverity::Warning => DiagnosticSeverity::Warn,
            DiagSeverity::Info => DiagnosticSeverity::Info,
            DiagSeverity::Hint => DiagnosticSeverity::Hint,
        };
        let mark = format!("{}  ", diagnostic_sign(severity, theme));
        spans.push((mark, diagnostic_fg(severity, theme), bold));
    }
    let pad = place_width.saturating_sub(entry.place.width()) + GAP;
    let place = format!("{}{}", entry.place, " ".repeat(pad));
    spans.push((place, muted, bold));
    spans.push((
        sanitize_text(&entry.text).into_owned(),
        theme.float_fg,
        bold,
    ));

    let room = usize::from(inner.width);
    let code = entry.code.as_deref().map(sanitize_text).unwrap_or_default();
    let code_width = if code.is_empty() {
        0
    } else {
        code.width() + GAP
    };
    // The code gives way when the row has little room for the text.
    let shows_code = code_width > 0 && code_width < room / 2;
    let text_room = if shows_code { room - code_width } else { room };
    put_spans(grid, row, inner.col, &spans, text_room, bg);
    if shows_code {
        let at = u16::try_from(room - code.width()).unwrap_or(0);
        let span = [(code.into_owned(), muted, bold)];
        put_spans(grid, row, inner.col + at, &span, room, bg);
    }
}
