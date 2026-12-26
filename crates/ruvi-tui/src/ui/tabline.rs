//! Layout of the tabline, following Neovim's built-in tabline (`draw_tabline`).
//!
//! Each tab shows `|[window count][+] label [padding icon] `. Every tab keeps
//! room for its close icon ([`TabClose`]), shown or not, so nothing moves when
//! the mouse passes over a tab. With two or more tabs an `X` (close the
//! current tab) sits in the last column.
//!
//! Tabs that do not fit are split into even pages of whole tabs, and the row shows
//! the page of the current tab, with the number of hidden tabs at each end
//! (`‹3`, `5›`). Pages do not depend on which of their tabs is current, so a
//! tab never moves away from the mouse that clicks it.

use std::ops::Range;

use ruvi_core::editor::{TabClose, TabId, TabSnapshot};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::ui::sanitize::sanitize_text;

/// Narrowest row that shows tabs.
const MIN_COLS: usize = 5;
/// Least room for tabs between two counts of hidden tabs. A narrower row
/// shows no counts.
const MIN_PAGE_COLS: usize = 12;
/// Blank, arrow and blank around a count of hidden tabs.
const HIDDEN_PADDING: usize = 3;
/// Columns of the `+` of an unsaved tab and of the blank before its label.
const MODIFIED_COLS: usize = 2;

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
    /// The preview tab: a dotted mark and an italic label.
    pub preview: bool,
    /// Column of the close icon, when the tab kept room for it.
    pub close: Option<u16>,
}

/// The count of the tabs hidden past one end of the row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HiddenTabs {
    pub start: u16,
    /// Column after the text (exclusive).
    pub end: u16,
    pub text: String,
    /// The hidden tab next to the row's end. A click goes there.
    pub nearest: TabId,
}

/// Everything on the tabline row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TablineLayout {
    pub spans: Vec<TabSpan>,
    pub before: Option<HiddenTabs>,
    pub after: Option<HiddenTabs>,
    /// The close `X` is drawn in the last column.
    pub close: bool,
}

/// Lays out `tabs` on a row `cols` wide.
pub(crate) fn layout_tabline(
    tabs: &[TabSnapshot],
    cols: u16,
    tab_close: &TabClose,
) -> TablineLayout {
    let columns = usize::from(cols);
    if tabs.is_empty() || columns < MIN_COLS {
        return TablineLayout {
            close: cols > 0 && tabs.len() >= 2,
            ..TablineLayout::default()
        };
    }
    let close = tabs.len() >= 2;
    let room = columns - usize::from(close);
    let widths: Vec<usize> = tabs.iter().map(|tab| tab_width(tab, tab_close)).collect();
    if widths.iter().sum::<usize>() <= room {
        return TablineLayout {
            spans: place_tabs(tabs, 0, room, tab_close),
            close,
            ..TablineLayout::default()
        };
    }

    let mut hidden_cols = tabs.len().to_string().len() + HIDDEN_PADDING;
    if room < 2 * hidden_cols + MIN_PAGE_COLS {
        hidden_cols = 0;
    }
    let page_cols = room - 2 * hidden_cols;
    let page = current_page(tabs, &widths, page_cols);
    let show_counts = hidden_cols > 0;
    let before = (show_counts && page.start > 0).then(|| {
        let text = format!(" ‹{} ", page.start);
        hidden_tabs(text, 0, tabs[page.start - 1].id)
    });
    let after = (show_counts && page.end < tabs.len()).then(|| {
        let text = format!(" {}› ", tabs.len() - page.end);
        let start = room - text.width();
        hidden_tabs(text, start, tabs[page.end].id)
    });
    let start = before.as_ref().map_or(0, |b| usize::from(b.end));
    TablineLayout {
        spans: place_tabs(&tabs[page], start, page_cols, tab_close),
        before,
        after,
        close,
    }
}

/// Columns are at most the row's width, a `u16`.
fn to_col(col: usize) -> u16 {
    u16::try_from(col).unwrap_or(u16::MAX)
}

fn hidden_tabs(text: String, start: usize, nearest: TabId) -> HiddenTabs {
    HiddenTabs {
        start: to_col(start),
        end: to_col(start + text.width()),
        text,
        nearest,
    }
}

/// The page of `tabs` that holds the current tab. Every tab counts as
/// unsaved, so a tab does not change pages when its `+` shows up.
fn current_page(tabs: &[TabSnapshot], widths: &[usize], page_cols: usize) -> Range<usize> {
    let widths: Vec<usize> = tabs
        .iter()
        .zip(widths)
        .map(|(tab, width)| width + if tab.dirty { 0 } else { MODIFIED_COLS })
        .collect();
    let active = tabs.iter().position(|tab| tab.active).unwrap_or(0);
    even_pages(&widths, page_cols)
        .into_iter()
        .find(|page| page.contains(&active))
        .unwrap_or(0..tabs.len())
}

/// Splits tabs of these widths into pages of whole tabs, at most `page_cols`
/// wide. A page ends once it holds its share of the columns left, so the last
/// page does not get a single leftover tab. A tab wider than a page gets its
/// own.
fn even_pages(widths: &[usize], page_cols: usize) -> Vec<Range<usize>> {
    let mut pages = Vec::new();
    let mut left: usize = widths.iter().sum();
    let mut start = 0;
    while start < widths.len() {
        let share = left.div_ceil(left.div_ceil(page_cols).max(1));
        let mut end = start;
        let mut used = 0;
        while end < widths.len()
            && used < share
            && (end == start || used + widths[end] <= page_cols)
        {
            used += widths[end];
            end += 1;
        }
        pages.push(start..end);
        left -= used;
        start = end;
    }
    pages
}

/// The window count shown on a tab with more than one window.
fn window_count(tab: &TabSnapshot) -> Option<String> {
    (tab.window_count > 1).then(|| tab.window_count.to_string())
}

/// Columns before the label: the mark, the window count, `+` and a blank.
fn lead_width(tab: &TabSnapshot) -> usize {
    let count = window_count(tab).map_or(0, |count| count.len());
    let blank = usize::from(count > 0 || tab.dirty);
    1 + count + usize::from(tab.dirty) + blank
}

/// Columns `tab` takes with its whole label.
fn tab_width(tab: &TabSnapshot, tab_close: &TabClose) -> usize {
    lead_width(tab) + sanitize_text(&tab.label).width() + tab_close.reserved_width() + 1
}

/// The end of `label` that fits in `room` columns.
fn cut_start(label: &str, room: usize) -> String {
    let mut used = 0;
    let mut kept: Vec<&str> = label
        .graphemes(true)
        .rev()
        .take_while(|g| {
            used += g.width();
            used <= room
        })
        .collect();
    kept.reverse();
    kept.concat()
}

/// Places `tabs` one after the other from column `start`, in `room` columns.
/// Only a tab that does not fit in `room` by itself has its label cut.
fn place_tabs(
    tabs: &[TabSnapshot],
    start: usize,
    room: usize,
    tab_close: &TabClose,
) -> Vec<TabSpan> {
    let reserve = tab_close.reserved_width();
    let mut col = start;
    tabs.iter()
        .map(|tab| {
            let lead = lead_width(tab);
            let reserve = if lead + reserve + 1 < room {
                reserve
            } else {
                0
            };
            let label_room = room.saturating_sub(lead + reserve + 1);
            let label = cut_start(&sanitize_text(&tab.label), label_room);
            let start = col;
            let label_end = start + lead + label.width();
            col = label_end + reserve + 1;
            TabSpan {
                id: tab.id,
                active: tab.active,
                start: to_col(start),
                end: to_col(col),
                count: window_count(tab),
                modified: tab.dirty,
                label,
                hovered: tab.hovered,
                preview: tab.preview,
                close: (reserve > 0).then(|| to_col(label_end + usize::from(tab_close.padding))),
            }
        })
        .collect()
}

/// Hit-tests terminal coordinates `(col, row)` against the rendered tabline.
///
/// Returns the [`TabId`] whose tab occupies `(col, row)` on row `0`, using the
/// same layout as tabline rendering. On a count of hidden tabs it is the
/// nearest of them. The close `X` (last column) is not a tab:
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
    let layout = layout_tabline(tabs, term_cols, tab_close);
    let hidden = [&layout.before, &layout.after].into_iter().flatten();
    hidden
        .map(|h| (h.start..h.end, h.nearest))
        .chain(layout.spans.iter().map(|s| (s.start..s.end, s.id)))
        .find_map(|(cols, id)| cols.contains(&col).then_some(id))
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
        && layout_tabline(tabs, term_cols, tab_close).close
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
    let layout = layout_tabline(tabs, term_cols, tab_close);
    layout.spans.iter().find_map(|s| {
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
            preview: false,
        }
    }

    fn no_close() -> TabClose {
        TabClose {
            button: TabCloseButton::Never,
            ..TabClose::default()
        }
    }

    fn row(tabs: &[TabSnapshot], cols: u16) -> String {
        let layout = layout_tabline(tabs, cols, &no_close());
        let mut out = vec![' '; usize::from(cols)];
        let mut put = |start: u16, text: &str| {
            for (i, ch) in text.chars().enumerate() {
                out[usize::from(start) + i] = ch;
            }
        };
        for h in [&layout.before, &layout.after].into_iter().flatten() {
            put(h.start, &h.text);
        }
        for s in &layout.spans {
            let mut lead = s.count.clone().unwrap_or_default();
            if s.modified {
                lead.push('+');
            }
            if !lead.is_empty() {
                lead.push(' ');
            }
            put(s.start, &format!("|{lead}{} ", s.label));
        }
        if layout.close {
            put(cols - 1, "X");
        }
        out.into_iter().collect()
    }

    /// Tabs `f0.rs`, `f1.rs`, ... with tab `active` current.
    fn files(count: u64, active: u64) -> Vec<TabSnapshot> {
        (0..count)
            .map(|i| tab(i, &format!("f{i}.rs"), i == active, false, 1))
            .collect()
    }

    #[test]
    fn labels_counts_and_close_button_like_neovim() {
        let tabs = [
            tab(1, "core/main.rs", false, false, 1),
            tab(2, "notes.txt", true, true, 2),
        ];
        assert_eq!(row(&tabs, 40), "|core/main.rs |2+ notes.txt            X");
        let spans = layout_tabline(&tabs, 40, &no_close()).spans;
        assert_eq!((spans[0].start, spans[0].end), (0, 14));
        assert_eq!((spans[1].start, spans[1].end), (14, 28));
    }

    #[test]
    fn only_a_tab_too_long_for_the_row_loses_its_start() {
        let long = "a/b/c/very_long_file_name.rs";
        let tabs = [
            tab(1, long, true, false, 1),
            tab(2, "x.rs", false, false, 1),
        ];
        assert_eq!(row(&tabs, 40), "|a/b/c/very_long_file_name.rs |x.rs    X");
        assert_eq!(row(&tabs, 30), "|y_long_file_name.rs      1› X");
    }

    /// The page has 31 - 1 - 2 * 4 = 22 columns, and a tab takes 7, or 9 with
    /// the `+` it may get, so a page holds two tabs.
    #[test]
    fn the_current_tab_always_shows_with_the_hidden_tabs_counted() {
        assert_eq!(row(&files(6, 0), 31), "|f0.rs |f1.rs              4› X");
        assert_eq!(row(&files(6, 3), 31), " ‹2 |f2.rs |f3.rs          2› X");
        assert_eq!(row(&files(6, 5), 31), " ‹4 |f4.rs |f5.rs             X");
        for active in 0..6 {
            let spans = layout_tabline(&files(6, active), 31, &no_close()).spans;
            assert!(spans.iter().any(|s| s.active), "tab {active}");
        }
    }

    #[test]
    fn no_page_holds_a_single_leftover_tab() {
        assert_eq!(even_pages(&[9; 7], 30), [0..3, 3..5, 5..7]);
        assert_eq!(even_pages(&[9; 11], 60), [0..6, 6..11]);
        assert_eq!(even_pages(&[9, 50, 9], 30), [0..1, 1..2, 2..3]);
    }

    /// Neither going to another tab of the page nor editing one moves tabs to
    /// another page.
    #[test]
    fn a_page_keeps_its_tabs() {
        let ids = |tabs: &[TabSnapshot]| -> Vec<TabId> {
            let spans = layout_tabline(tabs, 31, &no_close()).spans;
            spans.iter().map(|s| s.id).collect()
        };
        let page = ids(&files(6, 2));
        assert_eq!(ids(&files(6, 3)), page);
        let mut edited = files(6, 3);
        edited[2].dirty = true;
        edited[3].dirty = true;
        assert_eq!(ids(&edited), page);
    }

    #[test]
    fn a_click_on_a_count_goes_to_the_nearest_hidden_tab() {
        let tabs = files(6, 3);
        let hit = |col| tabline_hit_test(&tabs, &no_close(), 31, col, 0);
        assert_eq!(hit(1), Some(TabId(1)));
        assert_eq!(hit(4), Some(TabId(2)));
        assert_eq!(hit(27), Some(TabId(4)));
        assert_eq!(hit(22), None);
        assert_eq!(hit(30), None);
    }

    /// No width panics, draws past the row or loses the current tab.
    #[test]
    fn every_width_keeps_the_current_tab_inside_the_row() {
        let mut tabs = files(12, 7);
        tabs[7] = tab(7, "日本語/a_long_name.rs", true, true, 3);
        for tab_close in [no_close(), TabClose::default()] {
            for cols in 0..200 {
                let layout = layout_tabline(&tabs, cols, &tab_close);
                let ends = layout.spans.iter().map(|s| s.end);
                let limit = layout.after.as_ref().map_or(cols, |a| a.start);
                assert!(ends.max().unwrap_or(0) <= limit, "{cols} columns");
                if usize::from(cols) >= 2 * MIN_COLS {
                    assert!(layout.spans.iter().any(|s| s.active), "{cols} columns");
                }
            }
        }
    }

    #[test]
    fn single_tab_has_no_close_button_and_tiny_rows_show_no_tabs() {
        let single = [tab(1, "a.rs", true, false, 1)];
        assert_eq!(row(&single, 20), "|a.rs               ");
        assert_eq!(layout_tabline(&single, 4, &no_close()).spans, []);
    }
}
