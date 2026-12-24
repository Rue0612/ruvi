//! Zero-steady-state-allocation 2D cell grid and rare grapheme interner.

use std::collections::HashMap;
use std::ops::{BitOr, BitOrAssign};

use compact_str::CompactString;

use crate::ui::sanitize::sanitize_grapheme;

/// Maximum byte length stored inline in [`CompactString`] without heap allocation.
const MAX_INLINE_GRAPHEME_BYTES: usize = std::mem::size_of::<CompactString>();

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

/// Bitmask of cell text styling attributes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct CellModifiers(u8);

impl CellModifiers {
    /// No text styling modifiers.
    pub const NONE: Self = Self(0);
    /// Bold / bright intensity (`SGR 1`).
    pub const BOLD: Self = Self(1 << 0);
    /// Italic text (`SGR 3`).
    pub const ITALIC: Self = Self(1 << 1);
    /// Straight underline (`SGR 4`).
    pub const UNDERLINE: Self = Self(1 << 2);
    /// Curly diagnostic underline (`SGR 4:3`).
    pub const UNDERCURL: Self = Self(1 << 3);
    /// Reverse video (`SGR 7`).
    pub const REVERSE: Self = Self(1 << 4);
    /// Dim / faint intensity (`SGR 2`).
    pub const DIM: Self = Self(1 << 5);

    /// Returns `true` if no modifiers are enabled.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Returns `true` if all modifiers in `other` are set in `self`.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Returns the union of `self` and `other`.
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Enables all modifiers in `other`.
    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    /// Clears all modifiers in `other`.
    pub fn remove(&mut self, other: Self) {
        self.0 &= !other.0;
    }
}

impl BitOr for CellModifiers {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        self.union(rhs)
    }
}

impl BitOrAssign for CellModifiers {
    fn bitor_assign(&mut self, rhs: Self) {
        self.insert(rhs);
    }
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
/// Common ASCII and UTF-8 graphemes (`<= 24` bytes on 64-bit platforms) live inline inside
/// [`CompactString`] and never touch this table.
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
    /// Stack/inline grapheme cluster fitting within [`CompactString`] inline capacity.
    Inline(CompactString),
    /// Reference into the owning [`CellGrid`]'s [`GraphemeInterner`].
    Interned(InternedGraphemeId),
}

impl CellGrapheme {
    /// Returns a constant inline space grapheme without allocation.
    #[must_use]
    pub const fn space() -> Self {
        Self::Inline(CompactString::const_new(" "))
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
    cells: Vec<Cell>,
    interner: GraphemeInterner,
    cursor_pos: Option<(u16, u16)>,
    cursor_shape: CursorShape,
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

        let cell_grapheme = if text.len() <= MAX_INLINE_GRAPHEME_BYTES {
            CellGrapheme::Inline(CompactString::new(text))
        } else {
            CellGrapheme::Interned(self.interner.intern(text))
        };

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

    /// Resolves a [`CellGrapheme`] stored in this grid to its `&str` representation.
    #[must_use]
    pub fn resolve_grapheme<'a>(&'a self, grapheme: &'a CellGrapheme) -> &'a str {
        match grapheme {
            CellGrapheme::Inline(cs) => cs.as_str(),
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
                CellGrapheme::Inline(cs) => CellGrapheme::Inline(cs.clone()),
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
mod tests {
    use super::*;

    #[test]
    fn grid_sanitizes_control_bytes_and_interns_long_graphemes() {
        let mut grid = CellGrid::new(10, 2);
        grid.set_cell(
            0,
            0,
            "\x1b[31m",
            Color::Reset,
            Color::Reset,
            None,
            CellModifiers::NONE,
        );
        assert_eq!(
            grid.resolve_grapheme(&grid.get(0, 0).unwrap().grapheme),
            "[31m"
        );

        grid.set_cell(
            0,
            1,
            "\x1b",
            Color::Reset,
            Color::Reset,
            None,
            CellModifiers::NONE,
        );
        assert_eq!(
            grid.resolve_grapheme(&grid.get(0, 1).unwrap().grapheme),
            " "
        );

        // Rare >24-byte multi-codepoint grapheme cluster (family emoji + variation selectors)
        let long_grapheme = "👨\u{200D}👩\u{200D}👧\u{200D}👦\u{FE0F}extra";
        assert!(long_grapheme.len() > MAX_INLINE_GRAPHEME_BYTES);
        grid.set_cell(
            1,
            0,
            long_grapheme,
            Color::Rgb(255, 0, 0),
            Color::Reset,
            None,
            CellModifiers::BOLD,
        );
        assert_eq!(grid.interner().len(), 1);
        assert!(matches!(
            grid.get(1, 0).unwrap().grapheme,
            CellGrapheme::Interned(_)
        ));
        assert_eq!(
            grid.resolve_grapheme(&grid.get(1, 0).unwrap().grapheme),
            long_grapheme
        );

        // Interning the same rare grapheme again reuses the existing ID
        grid.set_cell(
            1,
            1,
            long_grapheme,
            Color::Reset,
            Color::Reset,
            None,
            CellModifiers::NONE,
        );
        assert_eq!(grid.interner().len(), 1);
    }

    #[test]
    fn grid_repairs_split_wide_grapheme_pairs() {
        let mut grid = CellGrid::new(6, 1);
        grid.set_cell(
            0,
            1,
            "界",
            Color::Reset,
            Color::Reset,
            None,
            CellModifiers::NONE,
        );
        grid.set_continuation(0, 2, Color::Reset, Color::Reset, None, CellModifiers::NONE);

        // Overwriting the trailing continuation cell clears the orphaned lead cell.
        grid.set_cell_with_char(
            0,
            2,
            '│',
            Color::Reset,
            Color::Reset,
            None,
            CellModifiers::NONE,
        );
        assert_eq!(
            grid.resolve_grapheme(&grid.get(0, 1).unwrap().grapheme),
            " "
        );
        assert!(!grid.get(0, 1).unwrap().is_continuation);
        assert_eq!(
            grid.resolve_grapheme(&grid.get(0, 2).unwrap().grapheme),
            "│"
        );
        assert!(!grid.get(0, 2).unwrap().is_continuation);

        // Overwriting the lead cell clears the orphaned continuation cell.
        grid.set_cell(
            0,
            3,
            "🦀",
            Color::Reset,
            Color::Reset,
            None,
            CellModifiers::NONE,
        );
        grid.set_continuation(0, 4, Color::Reset, Color::Reset, None, CellModifiers::NONE);
        grid.set_cell_with_char(
            0,
            3,
            'x',
            Color::Reset,
            Color::Reset,
            None,
            CellModifiers::NONE,
        );
        assert_eq!(
            grid.resolve_grapheme(&grid.get(0, 3).unwrap().grapheme),
            "x"
        );
        assert_eq!(
            grid.resolve_grapheme(&grid.get(0, 4).unwrap().grapheme),
            " "
        );
        assert!(!grid.get(0, 4).unwrap().is_continuation);
    }
}
