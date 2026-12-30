//! The first row of a map of cards: where the user is, how many cards wait
//! for them, and the names of the ways to see the same cards.

use ruvi_core::flow::map::MapLayout;
use ruvi_core::flow::{FlowLayout, FlowStyle};
use ruvi_core::layout::Rect;
use unicode_width::UnicodeWidthStr;

use crate::ui::PluginRole;
use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::render::UiTheme;

use super::cards::{BAR, CardsFrame, EDGE, TRAIL_SEPARATOR, text_color, trail_runs};
use super::map::put_text;

/// Marks what waits for the user.
const WAITS: &str = "▲";
/// Empty columns between two parts of the row.
const GAP: usize = 2;
/// Columns the names of the views leave for the rest of the row. In a
/// narrower one, only the view on screen is named.
const LEFT_COLS: usize = 24;

/// The ways to see the flow on screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewNames {
    /// Each view with its name, in the order the user goes through them.
    pub views: Vec<(FlowLayout, String)>,
    /// The one on screen.
    pub shown: FlowLayout,
    /// The user's key that goes to the next one; empty when they have none.
    pub key: String,
}

/// The cards that wait for the user, on every map of the flow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaitingCards {
    /// How many.
    pub count: usize,
    /// The user's key that goes to the next one; empty when they have none.
    pub key: String,
}

fn cells(text: &str) -> usize {
    text.width()
}

impl ViewNames {
    /// Columns a name takes: its bar and an empty one after it.
    fn wide(name: &str) -> usize {
        cells(BAR) + cells(name) + 1
    }

    /// The columns of the views `names`, with the key after them.
    fn total(&self, names: &[&(FlowLayout, String)]) -> usize {
        let views: usize = names.iter().map(|(_, name)| Self::wide(name) + 1).sum();
        views + cells(&self.key)
    }

    /// Where each view is in the first row of `area`, from the left: its
    /// first column and its width. The key comes after the last one.
    fn places(&self, area: Rect) -> Vec<(FlowLayout, &str, u16, u16)> {
        let room = usize::from(area.width.saturating_sub(EDGE));
        let mut names: Vec<_> = self.views.iter().collect();
        if self.total(&names) + LEFT_COLS > room {
            names.retain(|(layout, _)| *layout == self.shown);
        }
        let Some(mut at) = room.checked_sub(self.total(&names)) else {
            return Vec::new();
        };
        let col = |at: usize| area.col + u16::try_from(at).unwrap_or(area.width);
        let mut places = Vec::new();
        for (layout, name) in names {
            let wide = Self::wide(name);
            let width = u16::try_from(wide).unwrap_or(area.width);
            places.push((*layout, name.as_str(), col(at), width));
            at += wide + 1;
        }
        places
    }
}

/// The view whose name is at screen `(col, row)`.
#[must_use]
pub fn hit_test_views(names: &ViewNames, area: Rect, (col, row): (u16, u16)) -> Option<FlowLayout> {
    let mut places = names.places(area).into_iter();
    let hit = places.find(|(_, _, start, wide)| (*start..start + wide).contains(&col));
    hit.filter(|_| row == area.row).map(|(layout, ..)| layout)
}

/// Draws the names at the right end of the first row. Returns the first
/// column they take.
fn draw_names(names: &ViewNames, area: Rect, grid: &mut CellGrid, theme: &UiTheme) -> u16 {
    let places = names.places(area);
    for (layout, name, start, wide) in &places {
        let (bg, fg, bar, weight) = if *layout == names.shown {
            let weight = CellModifiers::BOLD | CellModifiers::MARKED;
            if theme.map.blocks {
                (theme.cursorline_bg, theme.fg, " ", weight)
            } else {
                (theme.map.selected_bg, theme.fg, BAR, weight)
            }
        } else {
            let muted = theme.plugin_fg(PluginRole::Muted);
            (theme.bg, muted, " ", CellModifiers::NONE)
        };
        let accent = text_color(FlowStyle::Info, theme);
        let mut col = *start;
        for (text, fg, weight) in [
            (bar, accent, CellModifiers::NONE),
            (name, fg, weight),
            (" ", fg, CellModifiers::NONE),
        ] {
            let left = (start + wide).saturating_sub(col);
            col += put(grid, (area.row, col), text, left, (fg, bg, weight));
        }
    }
    let end = area.col + area.width;
    if let Some((_, _, start, wide)) = places.last() {
        let col = start + wide + 1;
        let key = theme.plugin_fg(PluginRole::Key);
        let style = (key, theme.bg, CellModifiers::NONE);
        let _ = put(
            grid,
            (area.row, col),
            &names.key,
            end.saturating_sub(col),
            style,
        );
    }
    places.first().map_or(end, |place| place.2)
}

/// [`put_text`], as columns of the screen.
fn put(
    grid: &mut CellGrid,
    at: (u16, u16),
    text: &str,
    max: u16,
    style: (Color, Color, CellModifiers),
) -> u16 {
    u16::try_from(put_text(grid, at, text, max, style)).unwrap_or(max)
}

/// The cards that wait as the most that fits in `room` columns: with words
/// and the key, without the key, or only the mark and the number.
fn waiting_text(waiting: &WaitingCards, in_block: bool, room: usize) -> Option<(String, &str)> {
    // A block has an empty column at both ends.
    let (before, after) = if in_block { (" ", " ") } else { ("", "") };
    let short = format!("{before}{WAITS} {}{after}", waiting.count);
    let verb = if waiting.count == 1 { "needs" } else { "need" };
    let long = format!("{before}{WAITS} {} {verb} you{after}", waiting.count);
    let key = waiting.key.as_str();
    let with_key = [(long.clone(), key), (long, ""), (short, "")];
    with_key.into_iter().find(|(text, key)| {
        let key = if key.is_empty() { 0 } else { cells(key) + 1 };
        cells(text) + key <= room
    })
}

/// Draws the first row of `area`.
pub(super) fn draw_first_row(
    map: &MapLayout,
    frame: CardsFrame<'_>,
    area: Rect,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let end = frame.views.map_or(area.col + area.width, |names| {
        draw_names(names, area, grid, theme)
    });
    let start = area.col + EDGE;
    let room = usize::from(end.saturating_sub(EDGE).saturating_sub(start));
    let runs = path(map, frame, theme);
    let wide: usize = runs.iter().map(|(text, _)| cells(text)).sum();
    // The way here gives up its room before the cards that wait do.
    let waiting = frame.waiting.filter(|waiting| waiting.count > 0);
    let after = room.saturating_sub(wide + GAP);
    let notice = waiting.and_then(|w| {
        let text = |room| waiting_text(w, theme.map.blocks, room);
        text(after).or_else(|| text(room))
    });
    let taken = notice.as_ref().map_or(0, |(text, key)| {
        cells(text) + GAP + if key.is_empty() { 0 } else { cells(key) + 1 }
    });
    let path_end = start + u16::try_from(room.saturating_sub(taken)).unwrap_or(0);
    let mut col = start;
    for (text, fg) in runs {
        let style = (fg, theme.bg, CellModifiers::NONE);
        col += put(
            grid,
            (area.row, col),
            text,
            path_end.saturating_sub(col),
            style,
        );
    }
    let Some((text, key)) = notice else {
        return;
    };
    if col > start {
        col += u16::try_from(GAP).unwrap_or(0);
    }
    let (fg, bg) = if theme.map.blocks {
        theme.waiting_block()
    } else {
        (text_color(FlowStyle::Warn, theme), theme.bg)
    };
    let style = (fg, bg, CellModifiers::BOLD);
    col += put(grid, (area.row, col), &text, end.saturating_sub(col), style);
    let key_fg = theme.plugin_fg(PluginRole::Key);
    let style = (key_fg, theme.bg, CellModifiers::NONE);
    let _ = put(
        grid,
        (area.row, col + 1),
        key,
        end.saturating_sub(col + 1),
        style,
    );
}

/// The summary, or the way to the map on screen. On a map of a program's
/// parts, the summary names the program and the way goes on to the card.
fn path<'a>(map: &'a MapLayout, frame: CardsFrame<'a>, theme: &UiTheme) -> Vec<(&'a str, Color)> {
    let summary = frame.summary.iter();
    let summary = summary.map(|s| (s.text.as_str(), text_color(s.style, theme)));
    if map.shape.is_code() {
        let before = (TRAIL_SEPARATOR, theme.plugin_fg(PluginRole::Muted));
        let steps = map.trail.iter().map(|step| (step.as_str(), theme.fg));
        return summary
            .chain(steps.flat_map(|step| [before, step]))
            .collect();
    }
    if map.trail.len() > 1 {
        return trail_runs(&map.trail, theme);
    }
    if let Some(level) = &map.level {
        let muted = theme.plugin_fg(PluginRole::Muted);
        let title = [(frame.title, muted), (TRAIL_SEPARATOR, muted)];
        return title
            .into_iter()
            .chain([(level.as_str(), theme.fg)])
            .collect();
    }
    summary.collect()
}

#[cfg(test)]
#[path = "views_tests.rs"]
mod tests;
