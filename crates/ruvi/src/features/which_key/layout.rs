//! Where the key hints panel goes and how many keys it holds. Pure numbers,
//! so another front end can reuse it.

use ruvi_core::editor::{KeyHintsPanel, KeyHintsPosition};

use super::entries::Entry;
use super::text_width;

/// Key rows of the low band when `which_key_rows` is `0`.
const BAND_ROWS: u16 = 4;
/// Key rows of the corner box when `which_key_rows` is `0`: two columns of
/// four would hide most lists.
const CORNER_ROWS: u16 = 12;
/// Narrowest column.
const MIN_COL_WIDTH: usize = 14;
/// Blank cells between columns (which-key `layout.spacing`).
pub(super) const COL_SPACING: usize = 3;
/// Blank cells between a key and its description.
pub(super) const KEY_GAP: usize = 2;
/// Cells of the box beside the content: the bar, a blank and the right padding.
pub(super) const PAD_X: usize = 4;
/// Narrowest corner box, so its title row fits.
const CORNER_MIN_WIDTH: usize = 44;
/// Rows around the keys: padding, title, gap, padding.
const PADDED_CHROME: u16 = 4;
/// Rows around the keys without room to pad: the title.
const COMPACT_CHROME: u16 = 1;

/// The screen the panel is placed on.
#[derive(Clone, Copy, Debug)]
pub struct Screen {
    /// Columns.
    pub cols: u16,
    /// Rows, the command line included.
    pub rows: u16,
    /// The cursor, as `(row, column)`, like [`CellGrid::cursor_pos`].
    ///
    /// [`CellGrid::cursor_pos`]: ruvi_tui::ui::CellGrid::cursor_pos
    pub cursor: Option<(u16, u16)>,
}

impl Screen {
    /// The screen `grid` draws.
    #[must_use]
    pub fn of(grid: &ruvi_tui::ui::CellGrid) -> Self {
        Self {
            cols: grid.width(),
            rows: grid.height(),
            cursor: grid.cursor_pos(),
        }
    }
}

/// A placed panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Panel {
    pub(super) left: u16,
    pub(super) top: u16,
    pub(super) width: u16,
    pub(super) height: u16,
    pub(super) padded: bool,
    pub(super) key_rows: usize,
    pub(super) cols: usize,
}

impl Panel {
    pub(super) const fn per_page(&self) -> usize {
        self.key_rows * self.cols
    }

    pub(super) const fn pages(&self, entries: usize) -> usize {
        entries.div_ceil(self.per_page())
    }

    /// `true` when the cell is on the panel.
    pub(super) const fn contains(&self, col: u16, row: u16) -> bool {
        col >= self.left
            && col - self.left < self.width
            && row >= self.top
            && row - self.top < self.height
    }
}

/// The height and key rows that fit in `room` rows.
fn fit(room: u16, want: u16) -> (u16, u16, bool) {
    let padded = room >= want.min(BAND_ROWS) + PADDED_CHROME;
    let chrome = if padded {
        PADDED_CHROME
    } else {
        COMPACT_CHROME
    };
    let rows = want.min(room.saturating_sub(chrome));
    (rows + chrome, rows, padded)
}

/// One column of a screenful.
pub(super) struct Column<'a> {
    pub(super) entries: &'a [Entry],
    /// Cells its widest key takes, so its descriptions line up.
    pub(super) key_width: usize,
    /// Its widest entry, at least [`MIN_COL_WIDTH`] and never more than the
    /// room there is.
    pub(super) width: usize,
}

/// The columns of `page`, `key_rows` entries each.
pub(super) fn split(page: &[Entry], key_rows: usize, avail: usize) -> Vec<Column<'_>> {
    page.chunks(key_rows.max(1))
        .map(|entries| {
            let widest = |text: fn(&Entry) -> &str| {
                entries
                    .iter()
                    .map(|e| text_width(text(e)))
                    .max()
                    .unwrap_or(0)
            };
            let key_width = widest(|e| &e.key);
            let item = key_width + KEY_GAP + widest(|e| &e.desc);
            Column {
                entries,
                key_width,
                width: item.max(MIN_COL_WIDTH).min(avail),
            }
        })
        .collect()
}

fn total_width(columns: &[Column<'_>]) -> usize {
    let cells: usize = columns.iter().map(|c| c.width).sum();
    cells + COL_SPACING * columns.len().saturating_sub(1)
}

/// What the columns are chosen from.
struct Columns<'a> {
    entries: &'a [Entry],
    /// Cells for the columns.
    avail: usize,
    rows_wanted: usize,
}

impl Columns<'_> {
    /// The key rows `cols` columns need, up to `rows`.
    fn rows(&self, cols: usize, rows: usize) -> usize {
        self.entries.len().div_ceil(cols).min(rows).max(1)
    }

    /// The cells the widest screenful takes with `cols` columns.
    fn width(&self, cols: usize, rows: usize) -> usize {
        let rows = self.rows(cols, rows);
        self.entries
            .chunks(rows * cols)
            .map(|page| total_width(&split(page, rows, self.avail)))
            .max()
            .unwrap_or(0)
    }

    /// The most columns that fit on every screenful, at most `most`.
    fn fitting(&self, rows: usize, most: usize) -> usize {
        (2..=most)
            .rev()
            .find(|&cols| self.width(cols, rows) <= self.avail)
            .unwrap_or(1)
    }
}

/// Places the panel: at most half the screen, and never over the cursor's
/// row. `None` when there is no room or nothing to show.
pub(super) fn place(entries: &[Entry], screen: Screen, settings: KeyHintsPanel) -> Option<Panel> {
    if entries.is_empty() || screen.rows < 3 {
        return None;
    }
    let screen_width = usize::from(screen.cols);
    let corner = settings.position == KeyHintsPosition::Corner;
    let default_rows = if corner { CORNER_ROWS } else { BAND_ROWS };
    let rows_wanted = if settings.rows == 0 {
        default_rows
    } else {
        settings.rows
    };
    // The corner box keeps a quarter of the screen beside it for the code.
    let room = if corner {
        screen_width * 3 / 4
    } else {
        screen_width
    };
    let columns = Columns {
        entries,
        avail: room.saturating_sub(PAD_X).max(1),
        rows_wanted: usize::from(rows_wanted),
    };
    let most = if !corner {
        entries.len()
    } else if entries.len() > columns.rows_wanted {
        2
    } else {
        1
    };
    let cols = columns.fitting(columns.rows_wanted, most);
    let want = u16::try_from(columns.rows(cols, columns.rows_wanted)).unwrap_or(rows_wanted);
    let width = if corner {
        (columns.width(cols, columns.rows_wanted) + PAD_X)
            .max(CORNER_MIN_WIDTH)
            .min(screen_width)
    } else {
        screen_width
    };
    let width = u16::try_from(width).unwrap_or(screen.cols);
    let left = screen.cols - width;
    // The band sits on the command line, the corner box above the status line.
    let limit = screen.rows - if corner { 2 } else { 1 };
    let cap = (screen.rows / 2).max(2).min(limit);
    let (mut height, mut key_rows, mut padded) = fit(cap, want);
    let mut top = limit - height;
    if let Some((row, col)) = screen.cursor
        && col >= left
        && row >= top
        && row < limit
    {
        let (above, below) = (row, limit - row - 1);
        let on_top = above >= height || above >= below;
        (height, key_rows, padded) = fit(cap.min(if on_top { above } else { below }), want);
        top = if on_top { 0 } else { limit - height };
    }
    // Fewer rows than wanted may take another number of columns.
    let cols = if key_rows < want {
        let shown = columns.fitting(usize::from(key_rows), most);
        if columns.width(shown, usize::from(key_rows)) + PAD_X <= usize::from(width) {
            shown
        } else {
            cols
        }
    } else {
        cols
    };
    (key_rows > 0).then(|| Panel {
        left,
        top,
        width,
        height,
        padded,
        key_rows: usize::from(key_rows),
        cols,
    })
}
