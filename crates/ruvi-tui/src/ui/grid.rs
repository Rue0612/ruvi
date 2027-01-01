//! Zero-steady-state-allocation 2D cell grid and rare grapheme interner.

use std::collections::HashMap;

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

pub use crate::ui::cell_modifiers::CellModifiers;
use crate::ui::inline_text::InlineText;
use crate::ui::sanitize::{sanitize_grapheme, sanitize_text};

/// Marks text truncated to fit a bounded column width.
pub(super) const ELLIPSIS: &str = "…";

/// Styling applied when writing text into a [`CellGrid`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct CellStyle {
    /// Foreground color.
    pub fg: Color,
    /// Background color (`Color::Reset` preserves terminal transparency).
    pub bg: Color,
    /// Text styling modifiers.
    pub modifiers: CellModifiers,
}

impl CellStyle {
    /// Creates a [`CellStyle`] from foreground color, background color, and modifiers.
    #[must_use]
    pub const fn new(fg: Color, bg: Color, modifiers: CellModifiers) -> Self {
        Self { fg, bg, modifiers }
    }
}

/// Terminal color value supporting transparent defaults (`Reset`), 24-bit RGB, and 256-color palette indices.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Color {
    /// Default terminal foreground/background (transparent terminal background when used as `bg`).
    #[default]
    Reset,
    /// 24-bit truecolor RGB value.
    Rgb(u8, u8, u8),
    /// 8-bit ANSI / xterm-256 palette index.
    Indexed(u8),
}

/// Hardware terminal cursor shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CursorShape {
    /// Solid block cursor (`DECSCUSR 2`), used in Normal mode.
    #[default]
    Block,
    /// Vertical bar cursor (`DECSCUSR 6`), used in Insert and Command modes.
    Bar,
    /// Horizontal underline cursor (`DECSCUSR 4`).
    Underline,
}

/// Opaque handle to a rare multi-codepoint grapheme stored in [`GraphemeInterner`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct InternedGraphemeId(pub u32);

/// Interning table for rare multi-codepoint grapheme clusters exceeding inline capacity.
///
/// Graphemes of up to [`InlineText::CAPACITY`] bytes live inline inside [`InlineText`] and
/// never touch this table.
#[derive(Clone, Debug, Default)]
pub struct GraphemeInterner {
    entries: Vec<String>,
    lookup: HashMap<String, InternedGraphemeId>,
}

impl GraphemeInterner {
    /// Creates an empty [`GraphemeInterner`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Interns `grapheme`, returning its stable [`InternedGraphemeId`] without allocating
    /// if the grapheme has already been interned.
    pub fn intern(&mut self, grapheme: &str) -> InternedGraphemeId {
        if let Some(&id) = self.lookup.get(grapheme) {
            return id;
        }
        let id = InternedGraphemeId(u32::try_from(self.entries.len()).unwrap_or(u32::MAX));
        let owned = grapheme.to_owned();
        self.lookup.insert(owned.clone(), id);
        self.entries.push(owned);
        id
    }

    /// Resolves a previously interned [`InternedGraphemeId`] back to its string slice.
    #[must_use]
    pub fn resolve(&self, id: InternedGraphemeId) -> &str {
        self.entries.get(id.0 as usize).map_or("", String::as_str)
    }

    /// Returns the number of distinct interned graphemes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if no graphemes have been interned.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Grapheme payload stored in a single [`Cell`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CellGrapheme {
    /// Grapheme cluster short enough to live in the cell itself.
    Inline(InlineText),
    /// Reference into the owning [`CellGrid`]'s [`GraphemeInterner`].
    Interned(InternedGraphemeId),
}

impl CellGrapheme {
    /// Returns a constant inline space grapheme without allocation.
    #[must_use]
    pub const fn space() -> Self {
        Self::Inline(InlineText::SPACE)
    }
}

impl Default for CellGrapheme {
    fn default() -> Self {
        Self::space()
    }
}

/// Single terminal character cell in a [`CellGrid`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    /// Sanitized grapheme cluster displayed in this cell.
    pub grapheme: CellGrapheme,
    /// Foreground color.
    pub fg: Color,
    /// Background color (`Color::Reset` preserves terminal transparency).
    pub bg: Color,
    /// Optional separate underline/undercurl color (`SGR 58`).
    pub underline_color: Option<Color>,
    /// Text styling modifiers.
    pub modifiers: CellModifiers,
    /// `true` when this cell is the trailing spacer column of a 2-column wide grapheme.
    pub is_continuation: bool,
}

impl Default for Cell {
    fn default() -> Self {
        Self {
            grapheme: CellGrapheme::space(),
            fg: Color::Reset,
            bg: Color::Reset,
            underline_color: None,
            modifiers: CellModifiers::NONE,
            is_continuation: false,
        }
    }
}

/// Pre-allocated 2D terminal cell matrix with zero steady-state heap allocations.
#[derive(Clone, Debug)]
pub struct CellGrid {
    width: u16,
    height: u16,
    pub(super) cells: Vec<Cell>,
    interner: GraphemeInterner,
    cursor_pos: Option<(u16, u16)>,
    cursor_shape: CursorShape,
    cursor_color: Option<Color>,
}

impl Default for CellGrid {
    fn default() -> Self {
        Self::new(0, 0)
    }
}

impl CellGrid {
    /// Allocates a new [`CellGrid`] of `width` columns by `height` rows filled with blank cells.
    #[must_use]
    pub fn new(width: u16, height: u16) -> Self {
        let len = usize::from(width) * usize::from(height);
        Self {
            width,
            height,
            cells: vec![Cell::default(); len],
            interner: GraphemeInterner::new(),
            cursor_pos: None,
            cursor_shape: CursorShape::Block,
            cursor_color: None,
        }
    }

    /// Returns the grid width in columns.
    #[must_use]
    pub const fn width(&self) -> u16 {
        self.width
    }

    /// Returns the grid height in rows.
    #[must_use]
    pub const fn height(&self) -> u16 {
        self.height
    }

    /// Returns the active terminal cursor position `(row, col)`, if visible.
    #[must_use]
    pub const fn cursor_pos(&self) -> Option<(u16, u16)> {
        self.cursor_pos
    }

    /// Returns the active terminal cursor shape.
    #[must_use]
    pub const fn cursor_shape(&self) -> CursorShape {
        self.cursor_shape
    }

    /// Sets the terminal cursor position `(row, col)` and shape.
    pub fn set_cursor(&mut self, pos: Option<(u16, u16)>, shape: CursorShape) {
        self.cursor_pos = pos.filter(|&(r, c)| r < self.height && c < self.width);
        self.cursor_shape = shape;
    }

    /// The color asked for the terminal's cursor; `None` leaves the terminal's own.
    #[must_use]
    pub const fn cursor_color(&self) -> Option<Color> {
        self.cursor_color
    }

    /// Asks for a color of the terminal's cursor.
    pub const fn set_cursor_color(&mut self, color: Option<Color>) {
        self.cursor_color = color;
    }

    /// Returns a slice of all cells in row-major order.
    #[must_use]
    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }

    /// Returns a shared reference to the [`GraphemeInterner`] backing interned cells.
    #[must_use]
    pub const fn interner(&self) -> &GraphemeInterner {
        &self.interner
    }

    /// Resizes the grid to `width` x `height` and resets all cells to blank defaults.
    ///
    /// Reuses existing `Vec` capacity whenever `width * height` fits within prior allocation.
    pub fn resize(&mut self, width: u16, height: u16) {
        self.width = width;
        self.height = height;
        let len = usize::from(width) * usize::from(height);
        self.cells.resize_with(len, Cell::default);
        self.clear(Color::Reset, Color::Reset);
    }

    /// Clears all cells in-place to spaces with `(fg, bg)` and resets cursor state
    /// with zero heap allocations.
    pub fn clear(&mut self, fg: Color, bg: Color) {
        for cell in &mut self.cells {
            cell.grapheme = CellGrapheme::space();
            cell.fg = fg;
            cell.bg = bg;
            cell.underline_color = None;
            cell.modifiers = CellModifiers::NONE;
            cell.is_continuation = false;
        }
        self.cursor_pos = None;
        self.cursor_shape = CursorShape::Block;
        self.cursor_color = None;
    }

    /// Returns the cell at `(row, col)`, or `None` if out of bounds.
    #[must_use]
    pub fn get(&self, row: u16, col: u16) -> Option<&Cell> {
        let idx = self.cell_index(row, col)?;
        self.cells.get(idx)
    }

    /// Writes a sanitized grapheme cluster and styling into `(row, col)`.
    ///
    /// Out-of-bounds coordinates are ignored safely. Any C0, DEL, C1, or `BiDi` control
    /// characters in `grapheme` are stripped before storage; if nothing remains after
    /// sanitization, a space (`" "`) is written instead.
    #[expect(clippy::too_many_arguments, reason = "hot-path cell write")]
    pub fn set_cell(
        &mut self,
        row: u16,
        col: u16,
        grapheme: &str,
        fg: Color,
        bg: Color,
        underline_color: Option<Color>,
        modifiers: CellModifiers,
    ) {
        let Some(idx) = self.cell_index(row, col) else {
            return;
        };

        // Repair any 2-column wide grapheme pair split by overwriting either half.
        if self.cells[idx].is_continuation && col > 0 {
            let prev_idx = idx - 1;
            self.cells[prev_idx].grapheme = CellGrapheme::space();
            self.cells[prev_idx].is_continuation = false;
        }
        if col + 1 < self.width && self.cells[idx + 1].is_continuation {
            let next_idx = idx + 1;
            self.cells[next_idx].grapheme = CellGrapheme::space();
            self.cells[next_idx].is_continuation = false;
        }

        let cleaned = sanitize_grapheme(grapheme);
        let text = if cleaned.is_empty() {
            " "
        } else {
            cleaned.as_ref()
        };

        let cell_grapheme = InlineText::new(text).map_or_else(
            || CellGrapheme::Interned(self.interner.intern(text)),
            CellGrapheme::Inline,
        );

        let cell = &mut self.cells[idx];
        cell.grapheme = cell_grapheme;
        cell.fg = fg;
        cell.bg = bg;
        cell.underline_color = underline_color;
        cell.modifiers = modifiers;
        cell.is_continuation = false;
    }

    /// Writes a single Unicode scalar `ch` into `(row, col)` without heap allocation.
    #[expect(clippy::too_many_arguments, reason = "forwards to set_cell")]
    pub fn set_cell_with_char(
        &mut self,
        row: u16,
        col: u16,
        ch: char,
        fg: Color,
        bg: Color,
        underline_color: Option<Color>,
        modifiers: CellModifiers,
    ) {
        let mut buf = [0u8; 4];
        let s = ch.encode_utf8(&mut buf);
        self.set_cell(row, col, s, fg, bg, underline_color, modifiers);
    }

    /// Marks `(row, col)` as the trailing spacer cell of a 2-column wide grapheme.
    pub fn set_continuation(
        &mut self,
        row: u16,
        col: u16,
        fg: Color,
        bg: Color,
        underline_color: Option<Color>,
        modifiers: CellModifiers,
    ) {
        let Some(idx) = self.cell_index(row, col) else {
            return;
        };
        if col + 1 < self.width && self.cells[idx + 1].is_continuation {
            let next_idx = idx + 1;
            self.cells[next_idx].grapheme = CellGrapheme::space();
            self.cells[next_idx].is_continuation = false;
        }
        let cell = &mut self.cells[idx];
        cell.grapheme = CellGrapheme::space();
        cell.fg = fg;
        cell.bg = bg;
        cell.underline_color = underline_color;
        cell.modifiers = modifiers;
        cell.is_continuation = true;
    }

    /// Writes sanitized grapheme clusters of `text` starting at `(row, col)`,
    /// hard-clipping at `max_cols` and the grid width.
    ///
    /// Returns the number of terminal columns written. Zero-width graphemes are
    /// skipped, and width-2 graphemes mark their trailing cell as a continuation.
    pub fn write_text(
        &mut self,
        row: u16,
        col: u16,
        max_cols: usize,
        text: &str,
        style: CellStyle,
    ) -> usize {
        if row >= self.height || col >= self.width || max_cols == 0 {
            return 0;
        }
        let clean = sanitize_text(text);
        self.write_sanitized(row, col, max_cols, clean.as_ref(), style)
    }

    /// Writes sanitized grapheme clusters of `text` starting at `(row, col)`,
    /// truncating with an ellipsis (`…`) if `text` overflows `max_cols` or the
    /// remaining grid width.
    ///
    /// Returns the number of terminal columns written (including any ellipsis).
    pub fn write_text_truncated(
        &mut self,
        row: u16,
        col: u16,
        max_cols: usize,
        text: &str,
        style: CellStyle,
    ) -> usize {
        if row >= self.height || col >= self.width || max_cols == 0 {
            return 0;
        }
        let budget = max_cols.min(usize::from(self.width - col));
        let clean = sanitize_text(text);
        let total: usize = clean.graphemes(true).map(UnicodeWidthStr::width).sum();
        if total == 0 {
            return 0;
        }
        let truncated = total > budget;
        let ellipsis_w = UnicodeWidthStr::width(ELLIPSIS);
        let limit = if truncated {
            budget.saturating_sub(ellipsis_w)
        } else {
            budget
        };
        let mut used = self.write_sanitized(row, col, limit, clean.as_ref(), style);
        if truncated && used.saturating_add(ellipsis_w) <= budget {
            let c = col.saturating_add(u16::try_from(used).unwrap_or(u16::MAX));
            self.set_cell(row, c, ELLIPSIS, style.fg, style.bg, None, style.modifiers);
            used += ellipsis_w;
        }
        used
    }

    fn write_sanitized(
        &mut self,
        row: u16,
        col: u16,
        max_cols: usize,
        clean: &str,
        style: CellStyle,
    ) -> usize {
        if row >= self.height || col >= self.width || max_cols == 0 {
            return 0;
        }
        let budget = max_cols.min(usize::from(self.width - col));
        let mut used = 0usize;
        for g in clean.graphemes(true) {
            let gw = UnicodeWidthStr::width(g);
            if gw == 0 {
                continue;
            }
            if used.saturating_add(gw) > budget {
                break;
            }
            let c = col.saturating_add(u16::try_from(used).unwrap_or(u16::MAX));
            self.set_cell(row, c, g, style.fg, style.bg, None, style.modifiers);
            if gw == 2 {
                self.set_continuation(row, c + 1, style.fg, style.bg, None, style.modifiers);
            }
            used += gw;
        }
        used
    }

    /// Resolves a [`CellGrapheme`] stored in this grid to its `&str` representation.
    #[must_use]
    pub fn resolve_grapheme<'a>(&'a self, grapheme: &'a CellGrapheme) -> &'a str {
        match grapheme {
            CellGrapheme::Inline(text) => text.as_str(),
            CellGrapheme::Interned(id) => self.interner.resolve(*id),
        }
    }

    /// Copies the contents and dimensions of `other` into `self` in-place.
    ///
    /// Performs zero heap allocations once capacities and rare interned graphemes are warm.
    pub fn copy_from(&mut self, other: &Self) {
        self.width = other.width;
        self.height = other.height;
        self.cursor_pos = other.cursor_pos;
        self.cursor_shape = other.cursor_shape;

        let len = other.cells.len();
        self.cells.resize_with(len, Cell::default);

        for (dst, src) in self.cells.iter_mut().zip(other.cells.iter()) {
            dst.fg = src.fg;
            dst.bg = src.bg;
            dst.underline_color = src.underline_color;
            dst.modifiers = src.modifiers;
            dst.is_continuation = src.is_continuation;
            dst.grapheme = match &src.grapheme {
                CellGrapheme::Inline(text) => CellGrapheme::Inline(*text),
                CellGrapheme::Interned(id) => {
                    let s = other.interner.resolve(*id);
                    CellGrapheme::Interned(self.interner.intern(s))
                }
            };
        }
    }

    /// Returns the text of `row` with trailing spaces trimmed (skipping wide-char continuation spacers).
    #[must_use]
    pub fn row_text(&self, row: u16) -> String {
        let mut out = self.row_raw_text(row);
        let trimmed_len = out.trim_end_matches(' ').len();
        out.truncate(trimmed_len);
        out
    }

    /// Returns the full untrimmed text of `row` (skipping wide-char continuation spacers).
    #[must_use]
    pub fn row_raw_text(&self, row: u16) -> String {
        if row >= self.height {
            return String::new();
        }
        let start = usize::from(row) * usize::from(self.width);
        let end = start + usize::from(self.width);
        let mut out = String::with_capacity(usize::from(self.width));
        for cell in &self.cells[start..end] {
            if !cell.is_continuation {
                out.push_str(self.resolve_grapheme(&cell.grapheme));
            }
        }
        out
    }

    /// Returns a multi-line string snapshot of the entire grid with trailing spaces trimmed per row.
    #[must_use]
    pub fn snapshot_text(&self) -> String {
        let mut out = String::new();
        for r in 0..self.height {
            if r > 0 {
                out.push('\n');
            }
            out.push_str(&self.row_text(r));
        }
        out
    }

    #[inline]
    fn cell_index(&self, row: u16, col: u16) -> Option<usize> {
        if row < self.height && col < self.width {
            Some(usize::from(row) * usize::from(self.width) + usize::from(col))
        } else {
            None
        }
    }
}

#[cfg(test)]
#[path = "grid_tests.rs"]
mod tests;
