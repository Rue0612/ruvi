//! Draws a row's diagnostics over its text.

use super::inlay_draw::RowHints;
use super::pane::{curl_cell, display_width_advance, underline_cell};
use super::*;

/// Foreground color of a diagnostic severity.
pub(super) const fn diagnostic_fg(severity: DiagnosticSeverity, theme: &UiTheme) -> Color {
    match severity {
        DiagnosticSeverity::Error => theme.diagnostic_error_fg,
        DiagnosticSeverity::Warn => theme.diagnostic_warn_fg,
        DiagnosticSeverity::Info => theme.diagnostic_info_fg,
        DiagnosticSeverity::Hint => theme.diagnostic_hint_fg,
    }
}

/// The mark of a diagnostic beside the code.
const DIAGNOSTIC_SIGN: char = '\u{2022}';

/// Ends a message cut at the edge of its pane.
const CUT_MARK: char = '\u{2026}';

/// What the sign column shows of a diagnostic: a mark in its color, or
/// its letter where there are no colors.
pub(super) const fn diagnostic_sign(severity: DiagnosticSeverity, theme: &UiTheme) -> char {
    if theme.no_color {
        severity.sign()
    } else {
        DIAGNOSTIC_SIGN
    }
}

/// Where the text of a pane starts and how it is scrolled.
#[derive(Clone, Copy)]
pub(super) struct DiagnosticLayout<'a> {
    pub(super) text_start_col: u16,
    pub(super) col_end: u16,
    pub(super) left_col: usize,
    pub(super) text_cols: usize,
    pub(super) tabstop: usize,
    pub(super) seg_dcol: usize,
    /// The row's inlay hints, which shift what comes after them.
    pub(super) hints: &'a RowHints<'a>,
}

/// Spaces between the end of the text and the first diagnostic message
/// (`vim.diagnostic.config` `virtual_text.spacing`).
pub(super) const VIRTUAL_TEXT_SPACING: usize = 4;

/// Draws the diagnostics of one visual row over its text: an undercurl
/// (colored like the severity) under WARN and ERROR ranges, then, on the last
/// visual row of the line, the first line of each message after the text
/// (`virtual_text = true`), worst first.
pub(super) fn render_diagnostics(
    grid: &mut CellGrid,
    abs_row: u16,
    entry: &ruvi_core::display_map::VisualRowEntry,
    diag: &DiagnosticRow,
    line: &str,
    layout: DiagnosticLayout<'_>,
    theme: &UiTheme,
) {
    let seg_start = entry.byte_range.start.min(line.len());
    let seg_end = entry.byte_range.end.min(line.len());
    let seg_dcol = layout.seg_dcol;
    let screen_col = |vcol: usize| -> Option<u16> {
        let rel = vcol.checked_sub(layout.left_col)?;
        (rel < layout.text_cols)
            .then(|| layout.text_start_col + u16::try_from(rel).unwrap_or(u16::MAX))
    };
    for &(from, to, severity) in &diag.underlines {
        let (from, to) = (from.max(seg_start), to.min(seg_end));
        if from >= to || !line.is_char_boundary(from) || !line.is_char_boundary(to) {
            continue;
        }
        let d0_abs = display_width_advance(line, seg_start, seg_dcol, from, layout.tabstop);
        let d1_abs = display_width_advance(line, from, d0_abs, to, layout.tabstop);
        let d0 = d0_abs - seg_dcol;
        let d1 = d1_abs - seg_dcol;
        let color = diagnostic_fg(severity, theme);
        for d in d0..d1 {
            let shift = layout.hints.width_before(from + 1);
            if let Some(sc) = screen_col(entry.breakindent_cols + d + shift) {
                match severity {
                    DiagnosticSeverity::Error => curl_cell(grid, abs_row, sc, color),
                    DiagnosticSeverity::Warn => underline_cell(grid, abs_row, sc, color),
                    DiagnosticSeverity::Info | DiagnosticSeverity::Hint => {}
                }
            }
        }
    }

    if seg_end < line.len() || diag.virtual_text.is_empty() {
        return;
    }
    let end_dcol = display_width_advance(line, seg_start, seg_dcol, seg_end, layout.tabstop);
    let mut vcol = entry.breakindent_cols + end_dcol - seg_dcol
        + layout.hints.width_before(line.len() + 1)
        + VIRTUAL_TEXT_SPACING;
    // The last cell written, which a message that does not fit ends in.
    let mut last = None;
    for (i, (severity, message)) in diag.virtual_text.iter().enumerate() {
        if i > 0 {
            vcol += 1;
        }
        let fg = diagnostic_fg(*severity, theme);
        let prefix = theme.no_color.then(|| severity.prefix());
        let prefix = prefix.into_iter().flat_map(|p| p.chars().chain([' ']));
        for ch in prefix.chain(sanitize_text(message).chars()) {
            let w = UnicodeWidthChar::width(ch).unwrap_or(0);
            if w == 0 {
                continue;
            }
            // Stop at the pane edge; never draw half of a wide character.
            let fits =
                screen_col(vcol).filter(|sc| sc + u16::try_from(w).unwrap_or(1) <= layout.col_end);
            let Some(sc) = fits else {
                if let Some((col, fg)) = last {
                    put_over(grid, abs_row, col, CUT_MARK, fg);
                }
                return;
            };
            let Some(bg) = put_over(grid, abs_row, sc, ch, fg) else {
                return;
            };
            if w == 2 {
                grid.set_continuation(abs_row, sc + 1, fg, bg, None, CellModifiers::NONE);
            }
            last = Some((sc, fg));
            vcol += w;
        }
    }
}

/// Writes `ch` over a cell, keeping the background it has.
fn put_over(grid: &mut CellGrid, row: u16, col: u16, ch: char, fg: Color) -> Option<Color> {
    let bg = grid.get(row, col)?.bg;
    grid.set_cell_with_char(row, col, ch, fg, bg, None, CellModifiers::NONE);
    Some(bg)
}
