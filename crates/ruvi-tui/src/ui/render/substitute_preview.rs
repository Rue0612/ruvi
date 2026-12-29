//! Rendering of the live `:substitute` preview split (`inccommand=split`),
//! combining right-aligned line numbers, projected Tree-sitter syntax colors,
//! and highlighted replacement spans.

use ruvi_core::editor::{
    SubstitutePreviewRow, SubstitutePreviewSnapshot, SubstituteReplacementSpan,
};

use super::pane::syntax_style_at;
use super::*;

/// Maximum fraction of screen height occupied by the preview split (`height / 3`).
const MAX_PANEL_HEIGHT_DIVISOR: u16 = 3;
/// Minimum preview panel height in terminal rows (header + at least one row).
const MIN_PANEL_HEIGHT: u16 = 2;
/// Tab expansion width inside preview lines.
const PREVIEW_TAB_WIDTH: u16 = 4;

/// Returns whether `byte` lies inside any sorted, non-overlapping replacement span.
fn in_replacement(replacements: &[SubstituteReplacementSpan], byte: usize) -> bool {
    let idx = replacements.partition_point(|span| span.after_end <= byte);
    replacements
        .get(idx)
        .is_some_and(|span| span.after_start <= byte && byte < span.after_end)
}

/// Counts decimal digits of a positive 1-based line number.
fn decimal_digits(mut n: usize) -> usize {
    let mut digits = 1usize;
    while n >= 10 {
        n /= 10;
        digits += 1;
    }
    digits
}

/// Renders one preview row: right-aligned line number, divider, and syntax +
/// replacement highlighted proposed line text.
fn render_preview_row(
    grid: &mut CellGrid,
    row: u16,
    width: u16,
    gutter_digits: usize,
    line: &SubstitutePreviewRow,
    theme: &UiTheme,
) {
    let line_num = format!(" {:>gutter_digits$} ", line.row.0 + 1);
    let col = write_span(
        grid,
        row,
        0,
        width,
        &line_num,
        theme.gutter_fg,
        theme.float_bg,
        CellModifiers::NONE,
    );
    let mut col = write_span(
        grid,
        row,
        col,
        width,
        "│ ",
        theme.divider_fg,
        theme.float_bg,
        CellModifiers::NONE,
    );

    let text_origin = col;
    for (byte, grapheme) in line.after.grapheme_indices(true) {
        if col >= width {
            break;
        }
        let (fg, bg, mods) = if in_replacement(&line.replacements, byte) {
            (theme.cursearch_fg, theme.cursearch_bg, CellModifiers::BOLD)
        } else if let Some(style) = syntax_style_at(&line.syntax, byte, &theme.syntax) {
            (
                style.fg.unwrap_or(theme.float_fg),
                theme.float_bg,
                style.modifiers,
            )
        } else {
            (theme.float_fg, theme.float_bg, CellModifiers::NONE)
        };

        if grapheme == "\t" {
            let offset = col.saturating_sub(text_origin);
            let spaces = PREVIEW_TAB_WIDTH - (offset % PREVIEW_TAB_WIDTH);
            for _ in 0..spaces {
                if col >= width {
                    break;
                }
                grid.set_cell_with_char(row, col, ' ', fg, bg, None, mods);
                col += 1;
            }
            continue;
        }

        let clean = sanitize_text(grapheme);
        for piece in clean.as_ref().graphemes(true) {
            let w = u16::try_from(piece.width()).unwrap_or(1);
            if w == 0 {
                continue;
            }
            if col + w > width {
                col = width;
                break;
            }
            grid.set_cell(row, col, piece, fg, bg, None, mods);
            if w == 2 {
                grid.set_continuation(row, col + 1, fg, bg, None, mods);
            }
            col += w;
        }
    }
}

/// Draws the `inccommand=split` live `:substitute` preview above `cmd_row`.
pub(super) fn render_substitute_preview(
    preview: &SubstitutePreviewSnapshot,
    grid: &mut CellGrid,
    cmd_row: u16,
    theme: &UiTheme,
) {
    let width = grid.width();
    if width == 0 || cmd_row < MIN_PANEL_HEIGHT {
        return;
    }
    let max_panel_height = (grid.height() / MAX_PANEL_HEIGHT_DIVISOR)
        .max(MIN_PANEL_HEIGHT)
        .min(cmd_row);
    let desired_height = u16::try_from(preview.lines.len().saturating_add(1)).unwrap_or(u16::MAX);
    let panel_height = desired_height.min(max_panel_height);
    let panel_top = cmd_row.saturating_sub(panel_height);

    for r in panel_top..cmd_row {
        for c in 0..width {
            grid.set_cell_with_char(
                r,
                c,
                ' ',
                theme.float_fg,
                theme.float_bg,
                None,
                CellModifiers::NONE,
            );
        }
    }

    let plus = if preview.more { "+" } else { "" };
    let raw_header = format!(
        "─ :substitute preview ({}{plus} matches, {}{plus} lines) ─",
        preview.total_matches, preview.affected_lines
    );
    let header = sanitize_text(&raw_header);
    let header_end = write_span(
        grid,
        panel_top,
        0,
        width,
        header.as_ref(),
        theme.float_title_fg,
        theme.float_bg,
        CellModifiers::BOLD,
    );
    for c in header_end..width {
        grid.set_cell_with_char(
            panel_top,
            c,
            '─',
            theme.float_border_fg,
            theme.float_bg,
            None,
            CellModifiers::NONE,
        );
    }

    let max_rows = usize::from(panel_height.saturating_sub(1));
    let gutter_digits = preview
        .lines
        .iter()
        .take(max_rows)
        .map(|line| decimal_digits(line.row.0 + 1))
        .max()
        .unwrap_or(1);

    for (idx, line) in preview.lines.iter().take(max_rows).enumerate() {
        let r = panel_top + 1 + u16::try_from(idx).unwrap_or(0);
        if r >= cmd_row {
            break;
        }
        render_preview_row(grid, r, width, gutter_digits, line, theme);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruvi_core::coords::BufferRow;
    use ruvi_core::highlight::HighlightGroup;

    #[test]
    fn renders_gutter_syntax_and_replacement_highlights() {
        let theme = UiTheme::catppuccin_mocha_transparent();
        let mut grid = CellGrid::new(60, 12);
        // "pub enum Permission {"
        //  0..3     4..8    9..19  20..21
        let preview = SubstitutePreviewSnapshot {
            lines: vec![SubstitutePreviewRow {
                row: BufferRow(31), // 1-based line 32
                before: "pub enum Capability {".to_owned(),
                after: "pub enum Permission {".to_owned(),
                replacements: vec![SubstituteReplacementSpan {
                    before_start: 9,
                    before_end: 19,
                    after_start: 9,
                    after_end: 19,
                }],
                syntax: vec![
                    (0, 3, HighlightGroup::Keyword),
                    (4, 8, HighlightGroup::Keyword),
                    (20, 21, HighlightGroup::PunctuationSpecial),
                ],
            }],
            total_matches: 1,
            affected_lines: 1,
            more: false,
        };

        render_substitute_preview(&preview, &mut grid, 11, &theme);

        // Panel sits at rows 9 (header) and 10 (row 32): " 32 │ pub enum Permission {"
        let content_row = 10;
        // Gutter digits "32" at cols 1..3 use gutter_fg.
        let gutter_cell = grid.get(content_row, 1).unwrap();
        assert_eq!(grid.resolve_grapheme(&gutter_cell.grapheme), "3");
        assert_eq!(gutter_cell.fg, theme.gutter_fg);
        // Divider "│" at col 4 uses divider_fg.
        let div_cell = grid.get(content_row, 4).unwrap();
        assert_eq!(grid.resolve_grapheme(&div_cell.grapheme), "│");
        assert_eq!(div_cell.fg, theme.divider_fg);
        // Keyword "pub" starts at col 6 and receives syntax keyword color.
        let kw_fg = theme
            .syntax
            .get(HighlightGroup::Keyword)
            .unwrap()
            .fg
            .unwrap();
        let kw_cell = grid.get(content_row, 6).unwrap();
        assert_eq!(grid.resolve_grapheme(&kw_cell.grapheme), "p");
        assert_eq!(kw_cell.fg, kw_fg);
        // Replaced span "Permission" starts at col 6 + 9 = 15 with cursearch colors.
        let repl_cell = grid.get(content_row, 15).unwrap();
        assert_eq!(grid.resolve_grapheme(&repl_cell.grapheme), "P");
        assert_eq!(repl_cell.fg, theme.cursearch_fg);
        assert_eq!(repl_cell.bg, theme.cursearch_bg);
        assert!(repl_cell.modifiers.contains(CellModifiers::BOLD));
    }
}
