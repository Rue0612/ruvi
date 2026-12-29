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
/// Cells left of the keys: the bar and its padding.
pub(super) const PAD_LEFT: usize = 3;
/// Cells right of the keys.
pub(super) const PAD_RIGHT: usize = 2;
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
    /// The cursor, as `(column, row)`.
    pub cursor: Option<(u16, u16)>,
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
    pub(super) key_width: usize,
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

/// Cells each column of `page` takes: its widest entry, at least
/// [`MIN_COL_WIDTH`] and never more than `avail`.
pub(super) fn column_widths(
    page: &[Entry],
    key_rows: usize,
    key_width: usize,
    avail: usize,
) -> Vec<usize> {
    page.chunks(key_rows.max(1))
        .map(|column| {
            let widest = column
                .iter()
                .map(|e| text_width(&e.desc))
                .max()
                .unwrap_or(0);
            (key_width + KEY_GAP + widest).max(MIN_COL_WIDTH).min(avail)
        })
        .collect()
}

fn total_width(widths: &[usize]) -> usize {
    widths.iter().sum::<usize>() + COL_SPACING * widths.len().saturating_sub(1)
}

/// What the columns are chosen from.
struct Columns<'a> {
    entries: &'a [Entry],
    key_width: usize,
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
            .map(|page| total_width(&column_widths(page, rows, self.key_width, self.avail)))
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
    let key_width = entries.iter().map(|e| text_width(&e.key)).max()?;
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
        key_width,
        avail: room.saturating_sub(PAD_LEFT + PAD_RIGHT).max(1),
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
        (columns.width(cols, columns.rows_wanted) + PAD_LEFT + PAD_RIGHT)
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
    if let Some((col, row)) = screen.cursor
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
        if columns.width(shown, usize::from(key_rows)) + PAD_LEFT + PAD_RIGHT <= usize::from(width)
        {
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
        key_width,
    })
}
