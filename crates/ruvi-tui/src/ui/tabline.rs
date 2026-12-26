//! Layout of the tabline, following Neovim's built-in tabline (`draw_tabline`).
//!
//! Each tab shows `|[window count][+] label [padding icon] `. Every tab keeps
//! room for its close icon ([`TabClose`]), shown or not, so nothing moves when
//! the mouse passes over a tab. With two or more tabs an `X` (close the
//! current tab) sits in the last column.
//!
//! The preview tab also types the word `preview` between its mark and label.
//!
//! Tabs that do not fit are split into even pages of whole tabs, and the row shows
//! the page of the current tab, with the number of hidden tabs at each end
//! (`‹3`, `5›`). Pages do not depend on which of their tabs is current, so a
//! tab never moves away from the mouse that clicks it.

use std::ops::Range;

use ruvi_core::editor::{PREVIEW_WORD, TabClose, TabId, TabSnapshot};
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
    /// What shows of the word `preview`, empty on a row without room for it.
    pub word: &'static str,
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

/// Columns of the preview tab's word and of the blank after it.
fn word_width(word: &str) -> usize {
    if word.is_empty() { 0 } else { word.len() + 1 }
}

/// Columns `tab` takes with its whole label. The preview tab counts the whole
/// word, so tabs do not change pages while it is typed or erased.
fn tab_width(tab: &TabSnapshot, tab_close: &TabClose) -> usize {
    let word = if tab.preview { PREVIEW_WORD } else { "" };
    lead_width(tab)
        + word_width(word)
        + sanitize_text(&tab.label).width()
        + tab_close.reserved_width()
        + 1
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
            let name = sanitize_text(&tab.label);
            // The word gives way to the file's name.
            let word = if word_width(tab.preview_word) + name.width() <= label_room {
                tab.preview_word
            } else {
                ""
            };
            let label = cut_start(&name, label_room);
            let start = col;
            let label_end = start + lead + word_width(word) + label.width();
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
                word,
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
#[path = "tabline_tests.rs"]
mod tests;
