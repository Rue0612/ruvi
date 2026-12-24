//! Drawing of the command line and its Ex completion popup.

use compact_str::CompactString;
use ruvi_core::visible_text::visible_grapheme;

use super::*;

/// Drawn in the last column when a double-width glyph does not fit there and
/// wraps to the next row, as Vim and Neovim do.
const WIDE_WRAP_FILLER: char = '>';

/// Column of the first text cell, right after the one-cell prompt.
const TEXT_START_COL: usize = 1;

/// A position in the wrapped command line: row from the top of the text, and
/// screen column.
type LayoutPos = (usize, usize);

/// One grapheme of the command line, or one letter of an invisible
/// character's code, placed on its wrapped row.
struct PlacedGlyph {
    /// Byte offset of the grapheme in the command-line text.
    byte: usize,
    pos: LayoutPos,
    glyph: CompactString,
    width: usize,
}

/// The command line (prompt and text) wrapped to the screen width, cell by
/// cell, like Vim's command line: it uses as many rows as the text needs.
struct CmdlineLayout {
    glyphs: Vec<PlacedGlyph>,
    /// Cells left empty at a row end by a wide glyph that wrapped.
    fillers: Vec<LayoutPos>,
    /// Where the cursor goes after the last glyph. A text that exactly fills
    /// its last row puts this at column 0 of an extra row.
    end: LayoutPos,
}

impl CmdlineLayout {
    fn new(text: &str, width: usize) -> Self {
        let mut glyphs = Vec::new();
        let mut fillers = Vec::new();
        let (mut row, mut col) = (0, TEXT_START_COL);
        for (byte, raw) in text.grapheme_indices(true) {
            for glyph in visible_grapheme(raw).graphemes(true) {
                let glyph_width = UnicodeWidthStr::width(glyph);
                if glyph_width > width {
                    continue;
                }
                if col + glyph_width > width {
                    fillers.extend((col..width).map(|c| (row, c)));
                    row += 1;
                    col = 0;
                }
                glyphs.push(PlacedGlyph {
                    byte,
                    pos: (row, col),
                    glyph: glyph.into(),
                    width: glyph_width,
                });
                col += glyph_width;
            }
        }
        let end = if col >= width {
            (row + 1, 0)
        } else {
            (row, col)
        };
        Self {
            glyphs,
            fillers,
            end,
        }
    }

    /// Number of rows the command line needs, including the cursor's.
    fn rows(&self) -> usize {
        self.end.0 + 1
    }

    /// Position of the glyph at or after `byte`, or the end position.
    fn pos_of(&self, byte: usize) -> LayoutPos {
        self.glyphs
            .iter()
            .find(|g| g.byte >= byte)
            .map_or(self.end, |g| g.pos)
    }
}

/// The rows of a wrapped command line that fit on screen, ending at
/// `bottom_row` and scrolled so the cursor row stays visible.
struct CmdlineWindow {
    /// Screen row of the first visible layout row.
    top: u16,
    /// First visible layout row.
    scroll: usize,
    /// Number of visible rows.
    rows: usize,
}

impl CmdlineWindow {
    fn new(layout: &CmdlineLayout, cursor_row: usize, bottom_row: u16) -> Self {
        let rows = layout.rows().min(usize::from(bottom_row) + 1);
        let scroll = (cursor_row + 1).saturating_sub(rows);
        let top = bottom_row + 1 - u16::try_from(rows).unwrap_or(bottom_row + 1);
        Self { top, scroll, rows }
    }

    /// Screen cell of a layout position, if it is visible.
    fn screen(&self, (row, col): LayoutPos) -> Option<(u16, u16)> {
        let visible = row.checked_sub(self.scroll).filter(|r| *r < self.rows)?;
        let screen_row = self.top + u16::try_from(visible).ok()?;
        Some((screen_row, u16::try_from(col).ok()?))
    }
}

/// First screen row of the command line once it has wrapped to the screen
/// width above `bottom_row`; `bottom_row` itself when there is none.
pub(super) fn cmdline_top_row(
    cmd: Option<&ruvi_core::editor::CmdlineSnapshot>,
    width: u16,
    bottom_row: u16,
) -> u16 {
    cmd.map_or(bottom_row, |cmd| {
        let layout = CmdlineLayout::new(&cmd.text, usize::from(width));
        let cursor = layout.pos_of(cursor_boundary(&cmd.text, cmd.cursor_byte));
        CmdlineWindow::new(&layout, cursor.0, bottom_row).top
    })
}

/// Largest char boundary of `text` at or before `byte`.
fn cursor_boundary(text: &str, byte: usize) -> usize {
    let mut boundary = byte.min(text.len());
    while boundary > 0 && !text.is_char_boundary(boundary) {
        boundary -= 1;
    }
    boundary
}

/// Draws the command line wrapped onto as many rows as it needs, growing
/// upward from `bottom_row` over the windows, then its completion popup
/// above it. Returns the cursor position.
pub(super) fn render_cmdline(
    cmd: &ruvi_core::editor::CmdlineSnapshot,
    grid: &mut CellGrid,
    bottom_row: u16,
    theme: &UiTheme,
) -> (u16, u16) {
    let (fg, bg, mods) = (theme.cmdline_fg, theme.cmdline_bg, CellModifiers::NONE);
    let layout = CmdlineLayout::new(&cmd.text, usize::from(grid.width()));
    let cursor = layout.pos_of(cursor_boundary(&cmd.text, cmd.cursor_byte));
    let window = CmdlineWindow::new(&layout, cursor.0, bottom_row);
    for row in window.top..=bottom_row {
        for c in 0..grid.width() {
            grid.set_cell_with_char(row, c, ' ', fg, bg, None, mods);
        }
    }
    if let Some((row, col)) = window.screen((0, 0)) {
        let prompt = sanitize_char(cmd.prompt).unwrap_or(':');
        grid.set_cell_with_char(row, col, prompt, fg, bg, None, mods);
    }
    for &pos in &layout.fillers {
        if let Some((row, col)) = window.screen(pos) {
            grid.set_cell_with_char(row, col, WIDE_WRAP_FILLER, fg, bg, None, mods);
        }
    }
    for placed in &layout.glyphs {
        let Some((row, col)) = window.screen(placed.pos) else {
            continue;
        };
        grid.set_cell(row, col, &placed.glyph, fg, bg, None, mods);
        if placed.width == 2 {
            grid.set_continuation(row, col + 1, fg, bg, None, mods);
        }
    }
    if let Some(completion) = &cmd.completion {
        let start = cursor_boundary(&cmd.text, completion.start_byte);
        let word_col = layout.pos_of(start).1;
        render_cmdline_completion(completion, word_col, grid, window.top, theme);
    }
    window.screen(cursor).unwrap_or((bottom_row, 0))
}

/// Draws the Ex completion popup in the rows right above the command line
/// (`cmd_row` is its top row), left-aligned with the word being completed,
/// which starts at screen column `word_col`. Styled like the key hints
/// panel: panel background, key-colored labels, muted details.
fn render_cmdline_completion(
    completion: &ruvi_core::editor::CmdlineCompletionSnapshot,
    word_col: usize,
    grid: &mut CellGrid,
    cmd_row: u16,
    theme: &UiTheme,
) {
    let rows = u16::try_from(completion.items.len())
        .unwrap_or(u16::MAX)
        .min(cmd_row);
    if rows == 0 || grid.width() < 8 {
        return;
    }
    let label_width = completion
        .items
        .iter()
        .map(|(l, _)| UnicodeWidthStr::width(sanitize_text(l).as_ref()))
        .max()
        .unwrap_or(0);
    let detail_width = completion
        .items
        .iter()
        .map(|(_, d)| UnicodeWidthStr::width(sanitize_text(d).as_ref()))
        .max()
        .unwrap_or(0);
    let gap = if detail_width > 0 { 2 } else { 0 };
    // One cell of padding on each side.
    let wanted = label_width + gap + detail_width + 2;
    let width = u16::try_from(wanted).unwrap_or(u16::MAX).min(grid.width());
    let left = u16::try_from(word_col)
        .unwrap_or(u16::MAX)
        .min(grid.width().saturating_sub(width));
    let first_row = cmd_row - rows;
    for (i, (label, detail)) in completion.items.iter().take(usize::from(rows)).enumerate() {
        let row = first_row + u16::try_from(i).unwrap_or(0);
        let selected = completion.selected == Some(i);
        let bg = if selected {
            theme.cursorline_bg
        } else {
            theme.float_bg
        };
        for c in left..left + width {
            grid.set_cell_with_char(row, c, ' ', theme.float_fg, bg, None, CellModifiers::NONE);
        }
        let end = left + width;
        let mut col = write_span(
            grid,
            row,
            left + 1,
            end,
            sanitize_text(label).as_ref(),
            theme.which_key_group_fg,
            bg,
            CellModifiers::NONE,
        );
        if !detail.is_empty() {
            let detail_col = left + 1 + u16::try_from(label_width + gap).unwrap_or(0);
            col = col.max(detail_col);
            write_span(
                grid,
                row,
                col,
                end,
                sanitize_text(detail).as_ref(),
                theme.which_key_separator_fg,
                bg,
                CellModifiers::NONE,
            );
        }
    }
}
