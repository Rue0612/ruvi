//! Draws a row's diagnostics over its text.

use ruvi_core::debug_view::DebugInk;

use super::debug_draw::ink_fg;
use super::inlay_draw::RowHints;
use super::pane::{curl_cell, display_width_advance, underline_cell};
use super::*;

/// Foreground color of a diagnostic severity.
#[must_use]
pub const fn diagnostic_fg(severity: DiagnosticSeverity, theme: &UiTheme) -> Color {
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
#[must_use]
pub const fn diagnostic_sign(severity: DiagnosticSeverity, theme: &UiTheme) -> char {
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

impl DiagnosticLayout<'_> {
    /// The screen column of cell `vcol` of the row, unless it is scrolled out.
    fn screen_col(&self, vcol: usize) -> Option<u16> {
        let rel = vcol.checked_sub(self.left_col)?;
        (rel < self.text_cols).then(|| self.text_start_col + u16::try_from(rel).unwrap_or(u16::MAX))
    }

    /// The screen columns of the bytes `from..to` of `line` that `entry` shows.
    pub(super) fn cells(
        &self,
        entry: &ruvi_core::display_map::VisualRowEntry,
        line: &str,
        (from, to): (usize, usize),
    ) -> impl Iterator<Item = u16> {
        let seg_start = entry.byte_range.start.min(line.len());
        let seg_end = entry.byte_range.end.min(line.len());
        let (from, to) = (from.max(seg_start), to.min(seg_end));
        let shown = from < to && line.is_char_boundary(from) && line.is_char_boundary(to);
        let cells = if shown {
            let start = display_width_advance(line, seg_start, self.seg_dcol, from, self.tabstop);
            let end = display_width_advance(line, from, start, to, self.tabstop);
            start - self.seg_dcol..end - self.seg_dcol
        } else {
            0..0
        };
        let shift = entry.breakindent_cols + self.hints.width_before(from + 1);
        cells.filter_map(move |cell| self.screen_col(cell + shift))
    }
}

/// Spaces between the end of the text and the first diagnostic message
/// (`vim.diagnostic.config` `virtual_text.spacing`).
pub(super) const VIRTUAL_TEXT_SPACING: usize = 4;

/// Blank columns at each side of a message in its block.
pub(super) const BLOCK_PAD: u16 = 1;

/// The colors a message is drawn in.
#[derive(Clone, Copy)]
pub(super) struct MessageInk {
    /// Whether it is a block, and not just text.
    pub(super) filled: bool,
    /// The text of the block, or of the message without one.
    pub(super) fg: Color,
    /// The fill of the block.
    pub(super) bg: Color,
    /// What is beside the block.
    pub(super) plain: Color,
}

impl MessageInk {
    /// The colors for `severity`. `blocks` is what the user chose; without a
    /// choice the theme decides. Without colors a block would be just more
    /// blanks, so there is none.
    pub(super) fn new(severity: DiagnosticSeverity, blocks: Option<bool>, theme: &UiTheme) -> Self {
        let plain = diagnostic_fg(severity, theme);
        let filled = blocks.unwrap_or(theme.diagnostic_blocks.shown) && !theme.no_color;
        let (fg, bg) = if filled {
            theme.diagnostic_block(severity)
        } else {
            (plain, theme.bg)
        };
        Self {
            filled,
            fg,
            bg,
            plain,
        }
    }
}

/// What a line shows over and after its text.
pub(super) struct RowNotes<'a> {
    /// Whether the user wants the messages as blocks, if they said.
    pub(super) blocks: Option<bool>,
    pub(super) diagnostics: Option<&'a DiagnosticRow>,
    /// Values of the program being debugged.
    pub(super) values: &'a [(DebugInk, String)],
}

/// One text after the end of a line.
struct AfterLine {
    text: String,
    fg: Color,
    /// The fill, for a message drawn as a block.
    fill: Option<Color>,
    modifiers: CellModifiers,
    /// Whether this note is separated by a space from the previous note.
    separated: bool,
}

impl RowNotes<'_> {
    /// The texts after the end of the line: the values, then the first line
    /// of each message, worst first.
    fn after_line(&self, theme: &UiTheme) -> Vec<AfterLine> {
        let inline_base = CellModifiers::ITALIC.union(CellModifiers::MARKED_SUBTLE);
        let prefix = (theme.no_color && !self.values.is_empty()).then(|| AfterLine {
            text: " \u{2502}  ".to_owned(),
            fg: theme.debug.faint,
            fill: None,
            modifiers: inline_base,
            separated: false,
        });
        let values = self.values.iter().map(|(ink, text)| {
            let (fg, mods) = ink_fg(*ink, theme);
            AfterLine {
                text: sanitize_text(text).into_owned(),
                fg,
                fill: None,
                modifiers: mods | inline_base,
                separated: false,
            }
        });
        let messages = self.diagnostics.map_or(&[][..], |diag| &diag.virtual_text);
        let messages = messages.iter().map(|(severity, message)| {
            let text = sanitize_text(message);
            let ink = MessageInk::new(*severity, self.blocks, theme);
            let text = if theme.no_color {
                format!("{} {text}", severity.prefix())
            } else if ink.filled {
                let pad = " ".repeat(usize::from(BLOCK_PAD));
                format!("{pad}{text}{pad}")
            } else {
                text.into_owned()
            };
            AfterLine {
                text,
                fg: ink.fg,
                fill: ink.filled.then_some(ink.bg),
                modifiers: CellModifiers::NONE,
                separated: true,
            }
        });
        prefix.into_iter().chain(values).chain(messages).collect()
    }
}

/// Draws the notes of one visual row: an undercurl (colored like the
/// severity) under WARN and ERROR ranges, then, on the last visual row of the
/// line, the texts after it.
pub(super) fn render_row_notes(
    grid: &mut CellGrid,
    abs_row: u16,
    entry: &ruvi_core::display_map::VisualRowEntry,
    notes: &RowNotes<'_>,
    line: &str,
    layout: DiagnosticLayout<'_>,
    theme: &UiTheme,
) {
    let seg_dcol = layout.seg_dcol;
    let seg_start = entry.byte_range.start.min(line.len());
    let seg_end = entry.byte_range.end.min(line.len());
    let underlines = notes.diagnostics.map_or(&[][..], |diag| &diag.underlines);
    for &(from, to, severity) in underlines {
        let color = diagnostic_fg(severity, theme);
        for col in layout.cells(entry, line, (from, to)) {
            match severity {
                DiagnosticSeverity::Error => curl_cell(grid, abs_row, col, color),
                DiagnosticSeverity::Warn => underline_cell(grid, abs_row, col, color),
                DiagnosticSeverity::Info | DiagnosticSeverity::Hint => {}
            }
        }
    }

    if seg_end < line.len() {
        return;
    }
    let end_dcol = display_width_advance(line, seg_start, seg_dcol, seg_end, layout.tabstop);
    let mut vcol = entry.breakindent_cols + end_dcol - seg_dcol
        + layout.hints.width_before(line.len() + 1)
        + VIRTUAL_TEXT_SPACING;
    // The last cell written, which a text that does not fit ends in.
    let mut last = None;
    for (i, note) in notes.after_line(theme).into_iter().enumerate() {
        if i == 0 && note.fill.is_some() {
            // The text starts in the same column with a block and without.
            vcol -= usize::from(BLOCK_PAD);
        }
        // The values are pieces of one text.
        if i > 0 && note.separated {
            vcol += 1;
        }
        let ink = (note.fg, note.fill, note.modifiers);
        for ch in note.text.chars() {
            let w = UnicodeWidthChar::width(ch).unwrap_or(0);
            if w == 0 {
                continue;
            }
            // Stop at the pane edge; never draw half of a wide character.
            let fits = layout
                .screen_col(vcol)
                .filter(|sc| sc + u16::try_from(w).unwrap_or(1) <= layout.col_end);
            let Some(sc) = fits else {
                if let Some((col, ink)) = last {
                    put_over(grid, abs_row, col, CUT_MARK, ink);
                }
                return;
            };
            let Some(bg) = put_over(grid, abs_row, sc, ch, ink) else {
                return;
            };
            if w == 2 {
                grid.set_continuation(abs_row, sc + 1, note.fg, bg, None, note.modifiers);
            }
            last = Some((sc, ink));
            vcol += w;
        }
    }
}

/// Writes `ch` over a cell in a text color, fill, and modifiers; with no fill,
/// the cell keeps the background it has. Returns the background.
fn put_over(
    grid: &mut CellGrid,
    row: u16,
    col: u16,
    ch: char,
    (fg, fill, modifiers): (Color, Option<Color>, CellModifiers),
) -> Option<Color> {
    let bg = fill.or(grid.get(row, col).map(|cell| cell.bg))?;
    grid.set_cell_with_char(row, col, ch, fg, bg, None, modifiers);
    Some(bg)
}
