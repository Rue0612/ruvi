//! Layout of the tabline, following Neovim's built-in tabline (`draw_tabline`).
//!
//! Each tab gets an equal share of the width (at least 6 columns) and shows
//! ` [window count][+] label [padding icon] `, where the label is cut from its
//! start when it does not fit. Every tab keeps room for its close icon
//! ([`TabClose`]), shown or not, so nothing moves when the mouse passes over
//! a tab. With two or more tabs an `X` (close the current tab) sits in the
//! last column.

use ruvi_core::editor::{TabClose, TabId, TabSnapshot};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::ui::sanitize::sanitize_text;

/// One tab's place and text on the tabline row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TabSpan {
    pub id: TabId,
    pub active: bool,
    /// First column of the tab (inclusive).
    pub start: u16,
    /// Column after the tab (exclusive).
    pub end: u16,
    /// Window count, drawn in the title color when the tab has 2+ windows.
    pub count: Option<String>,
    pub modified: bool,
    /// Label after cutting it to the room the tab has.
    pub label: String,
    /// The mouse is over this tab.
    pub hovered: bool,
    /// Column of the close icon, when the tab kept room for it.
    pub close: Option<u16>,
}

/// Lays out `tabs` on a row `cols` wide. Returns the spans and whether the
/// close `X` is drawn in the last column.
pub(crate) fn layout_tabline(
    tabs: &[TabSnapshot],
    cols: u16,
    tab_close: &TabClose,
) -> (Vec<TabSpan>, bool) {
    let mut spans = Vec::new();
    if tabs.is_empty() || cols == 0 {
        return (spans, false);
    }
    let columns = usize::from(cols);
    let count = tabs.len();
    let tabwidth = ((columns.saturating_sub(1) + count / 2) / count).max(6);

    let reserve = tab_close.reserved_width();
    let mut col = 0usize;
    for tab in tabs {
        if col + 4 >= columns {
            break;
        }
        let start = col;
        col += 1; // leading space
        let mut count_text = None;
        let modified = tab.dirty;
        if modified || tab.window_count > 1 {
            if tab.window_count > 1 {
                let text = tab.window_count.to_string();
                if col + text.len() + 3 >= columns {
                    break;
                }
                col += text.len();
                count_text = Some(text);
            }
            if modified {
                col += 1;
            }
            col += 1; // space before the label
        }

        let room = (start + tabwidth).saturating_sub(col + 1 + reserve);
        let mut label = String::new();
        if room > 0 {
            let clean = sanitize_text(&tab.label);
            let graphemes: Vec<&str> = clean.graphemes(true).collect();
            let mut len: usize = graphemes.iter().map(|g| g.width()).sum();
            let mut skip = 0;
            while len > room && skip < graphemes.len() {
                len -= graphemes[skip].width();
                skip += 1;
            }
            let max = columns.saturating_sub(col + 1 + reserve);
            let mut used = 0;
            for g in &graphemes[skip..] {
                let w = g.width();
                if used + w > max {
                    break;
                }
                used += w;
                label.push_str(g);
            }
            col += used;
        }
        let mut close = None;
        if reserve > 0 && col + reserve < columns {
            col += usize::from(tab_close.padding);
            close = u16::try_from(col).ok();
            col += reserve - usize::from(tab_close.padding);
        }
        col += 1; // trailing space
        let col_u16 = u16::try_from(col.min(columns)).unwrap_or(cols);
        spans.push(TabSpan {
            id: tab.id,
            active: tab.active,
            start: u16::try_from(start).unwrap_or(cols),
            end: col_u16,
            count: count_text,
            modified,
            label,
            hovered: tab.hovered,
            close,
        });
    }
    (spans, count >= 2)
}

/// Hit-tests terminal coordinates `(col, row)` against the rendered tabline.
///
/// Returns the [`TabId`] whose tab occupies `(col, row)` on row `0`, using the
/// same layout as tabline rendering. The close `X` (last column) is not a tab:
/// see [`tabline_close_hit`].
#[must_use]
pub fn tabline_hit_test(
    tabs: &[TabSnapshot],
    tab_close: &TabClose,
    term_cols: u16,
    col: u16,
    row: u16,
) -> Option<TabId> {
    if row != 0 || col >= term_cols || tabline_close_hit(tabs, tab_close, term_cols, col, row) {
        return None;
    }
    let (spans, _) = layout_tabline(tabs, term_cols, tab_close);
    spans
        .iter()
        .find(|s| col >= s.start && col < s.end)
        .map(|s| s.id)
}

/// Whether `(col, row)` is the tabline's close `X`, drawn in the last column
/// with two or more tabs (closes the current tab, like Neovim).
#[must_use]
pub fn tabline_close_hit(
    tabs: &[TabSnapshot],
    tab_close: &TabClose,
    term_cols: u16,
    col: u16,
    row: u16,
) -> bool {
    row == 0
        && term_cols > 0
        && col == term_cols - 1
        && layout_tabline(tabs, term_cols, tab_close).1
}

/// The tab whose close icon is at `(col, row)`. The icon only shows on some
/// tabs ([`TabClose::shows`]), but the mouse is over the tab when it clicks
/// there, so a hover-only icon is always shown at that moment.
#[must_use]
pub fn tabline_tab_close_hit(
    tabs: &[TabSnapshot],
    tab_close: &TabClose,
    term_cols: u16,
    col: u16,
    row: u16,
) -> Option<TabId> {
    if row != 0 {
        return None;
    }
    let width = u16::try_from(unicode_width::UnicodeWidthStr::width(
        tab_close.icon.as_str(),
    ))
    .unwrap_or(0);
    let (spans, _) = layout_tabline(tabs, term_cols, tab_close);
    spans.iter().find_map(|s| {
        let start = s.close?;
        let tab_shows = tab_close.shows(s.active, true);
        (tab_shows && col >= start && col < start.saturating_add(width)).then_some(s.id)
    })
}

#[cfg(test)]
mod tests {
    use ruvi_core::editor::TabCloseButton;

    use super::*;

    fn tab(id: u64, label: &str, active: bool, dirty: bool, windows: usize) -> TabSnapshot {
        TabSnapshot {
            id: TabId(id),
            label: label.to_owned(),
            active,
            dirty,
            window_count: windows,
            hovered: false,
        }
    }

    fn no_close() -> TabClose {
        TabClose {
            button: TabCloseButton::Never,
            ..TabClose::default()
        }
    }

    fn row(tabs: &[TabSnapshot], cols: u16) -> String {
        let (spans, close) = layout_tabline(tabs, cols, &no_close());
        let mut out = vec![' '; usize::from(cols)];
        for s in &spans {
            let mut text = String::from(" ");
            if let Some(c) = &s.count {
                text.push_str(c);
            }
            if s.modified {
                text.push('+');
            }
            if s.count.is_some() || s.modified {
                text.push(' ');
            }
            text.push_str(&s.label);
            text.push(' ');
            for (i, ch) in text.chars().enumerate() {
                if let Some(cell) = out.get_mut(usize::from(s.start) + i) {
                    *cell = ch;
                }
            }
        }
        if close {
            *out.last_mut().unwrap() = 'X';
        }
        out.into_iter().collect()
    }

    #[test]
    fn labels_counts_and_close_button_like_neovim() {
        let tabs = [
            tab(1, "c/r/s/main.rs", false, false, 1),
            tab(2, "notes.txt", true, true, 2),
        ];
        assert_eq!(row(&tabs, 40), " c/r/s/main.rs  2+ notes.txt           X");
        let (spans, _) = layout_tabline(&tabs, 40, &no_close());
        assert_eq!((spans[0].start, spans[0].end), (0, 15));
        assert_eq!((spans[1].start, spans[1].end), (15, 29));
    }

    #[test]
    fn long_labels_lose_their_start_to_fit_the_tab_width() {
        let tabs = [
            tab(1, "a/b/c/very_long_file_name.rs", true, false, 1),
            tab(2, "x.rs", false, false, 1),
        ];
        // Tab width (20 - 1 + 1) / 2 = 10: room for 8 label columns.
        assert_eq!(row(&tabs, 20), " _name.rs  x.rs    X");
    }

    #[test]
    fn single_tab_has_no_close_button_and_tiny_rows_stop_early() {
        assert_eq!(
            row(&[tab(1, "a.rs", true, false, 1)], 20),
            " a.rs               "
        );
        let (spans, _) = layout_tabline(&[tab(1, "a.rs", true, false, 1)], 4, &no_close());
        assert_eq!(spans, [] as [_; 0]);
    }
}
