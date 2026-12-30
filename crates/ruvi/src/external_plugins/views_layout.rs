//! Where each part of a plugin's window goes: drawing it, moving in it and
//! clicking on it all read the same [`Layout`].

use ruvi_core::layout::Rect;
use ruvi_protocols::plugin::View;
use ruvi_tui::ui::Block;

use super::super::confirm::without_asker;
use super::legend::legend_rows;

/// Fewest rows of a window with empty rows between its parts.
const AIRY_ROWS: u16 = 12;

/// The parts of a window, in screen cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::external_plugins) struct Layout {
    pub(in crate::external_plugins) area: Rect,
    /// The plugin's lines and its field.
    pub(in crate::external_plugins) text: Rect,
    /// First row of the keys.
    pub(super) keys: u16,
    /// How many rows they have.
    pub(super) key_rows: usize,
    /// Whether empty rows separate the parts.
    pub(super) airy: bool,
    /// The row that says which plugin it is from, when that has no room
    /// beside the title.
    pub(super) asker: Option<u16>,
    /// What shows about the line the cursor is on, under the text.
    pub(super) detail: Option<Rect>,
}

/// The title of `view` without a start that reads as Ruvi's own words for who
/// opened it.
pub(super) fn title(view: &View) -> String {
    without_asker(view.title.as_deref().unwrap_or_default())
}

impl Layout {
    /// The parts of a window of `view` that takes all of `area`. `asker` says
    /// which plugin it is from.
    pub(in crate::external_plugins) fn new(view: &View, asker: &str, area: Rect) -> Self {
        let airy = area.height >= AIRY_ROWS;
        let title = title(view);
        let head = Block {
            title: &title,
            beside: asker,
            airy,
            ..Block::default()
        };
        let own_row = !title.is_empty() && head.size(0, 0).0 > area.width;
        let mut text = head.content(area);
        let asker = own_row.then(|| text.row - u16::from(airy));
        text.row += u16::from(own_row);
        text.height = text.height.saturating_sub(u16::from(own_row));

        let gap = u16::from(airy);
        let room = text.height.saturating_sub(gap);
        // One row of text always shows.
        let most = usize::from(room.saturating_sub(1)).max(1);
        let key_rows = legend_rows(view, usize::from(text.width), most);
        let rows = u16::try_from(key_rows).unwrap_or(u16::MAX);
        text.height = room.saturating_sub(rows).max(1);
        Self {
            area,
            text,
            keys: text.row + text.height + gap,
            key_rows,
            airy,
            asker,
            detail: None,
        }
    }

    /// The same window with `rows` rows under the text for what shows about
    /// the line the cursor is on. They leave the `total` rows of the text the
    /// room they need, up to half of it.
    #[must_use]
    pub(in crate::external_plugins) fn with_detail(mut self, rows: usize, total: usize) -> Self {
        let above = self.above_detail();
        let total = u16::try_from(total).unwrap_or(u16::MAX).max(1);
        let list = total.min(self.text.height.div_ceil(2));
        let most = self.text.height.saturating_sub(list + above);
        let height = u16::try_from(rows).unwrap_or(u16::MAX).min(most);
        if height == 0 {
            return self;
        }
        self.text.height -= height + above;
        self.detail = Some(Rect {
            row: self.text.row + self.text.height + above,
            height,
            ..self.text
        });
        self
    }

    /// Rows between the text and the detail: a rule, with an empty row on each
    /// side when there is room.
    pub(super) fn above_detail(&self) -> u16 {
        if self.airy { 3 } else { 1 }
    }

    /// The same window without the rows that `total` rows of text leave
    /// empty. Its top stays, so text that comes later only makes it longer.
    #[must_use]
    pub(in crate::external_plugins) fn fit(mut self, total: usize) -> Self {
        let rows = u16::try_from(total).unwrap_or(u16::MAX).max(1);
        let empty = self.text.height.saturating_sub(rows);
        self.text.height -= empty;
        self.area.height -= empty;
        self.keys -= empty;
        if let Some(detail) = &mut self.detail {
            detail.row -= empty;
        }
        self
    }

    /// The screen row of row `below` of the text on the screen, if it has it.
    pub(super) fn row_of(&self, below: usize) -> Option<u16> {
        let below = u16::try_from(below).ok()?;
        (below < self.text.height).then(|| self.text.row + below)
    }

    /// Rows of the plugin's text on the screen at once.
    pub(in crate::external_plugins) fn rows(&self) -> usize {
        usize::from(self.text.height)
    }

    /// Columns of the plugin's text.
    pub(in crate::external_plugins) fn cols(&self) -> usize {
        usize::from(self.text.width)
    }
}
