//! The minimaps over a code node's code in the map tab (decision 0031,
//! 2026-12-22 amendment): in the bottom-right corner, the map of the
//! current level or the whole map, titles only, with the node whose code
//! shows selected and its place in the lesson order on top.
//!
//! `default_minimap` picks the one shown first and `<leader>hto` (or `o`
//! on the map) switches; with `max_minimaps` of 2 or more, both show, one
//! above the other.

use ruvi_core::editor::EditorState;
use ruvi_core::flow::FlowSession;
use ruvi_core::flow::map::{MapLayout, MapView};
use ruvi_core::layout::Rect;
use ruvi_tui::ui::flow::{MAP_HEADER_ROWS, render_minimap};
use ruvi_tui::ui::{CellGrid, UiTheme};

use super::map_tab::{MapTabs, map_area, sizes};
use crate::config::{DefaultMinimap, RuviConfig};

/// How much of the window's width and height a minimap takes at most:
/// one part in this many.
const MINIMAP_SHARE: u16 = 3;
/// Columns of blank padding on each side of a minimap's boxes.
const MINIMAP_PAD_COLS: u16 = 1;

/// Which map a minimap shows (`default_minimap` in `config.toml`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum MinimapScope {
    /// The map of the level the user is in.
    #[default]
    CurrentLevel,
    /// The whole flow's map.
    WholeMap,
}

impl MinimapScope {
    /// The other one.
    #[must_use]
    pub(crate) const fn toggled(self) -> Self {
        match self {
            Self::CurrentLevel => Self::WholeMap,
            Self::WholeMap => Self::CurrentLevel,
        }
    }
}

/// The minimap settings of `config.toml`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MinimapOptions {
    /// The minimap shown first.
    pub(crate) first: MinimapScope,
    /// How many minimaps may show at once (0: none).
    pub(crate) max: u8,
}

impl MinimapOptions {
    /// The minimap settings of `config`.
    #[must_use]
    pub(crate) fn of(config: &RuviConfig) -> Self {
        Self {
            first: match config.default_minimap {
                DefaultMinimap::CurrentLevel => MinimapScope::CurrentLevel,
                DefaultMinimap::WholeMap => MinimapScope::WholeMap,
            },
            max: config.max_minimaps,
        }
    }
}

impl Default for MinimapOptions {
    fn default() -> Self {
        Self {
            first: MinimapScope::CurrentLevel,
            max: 1,
        }
    }
}

/// The minimaps to draw, nearest the corner first: the one `shown` first,
/// then the other while `max` allows and it differs.
fn scopes(shown: MinimapScope, max: u8, in_level: bool) -> Vec<MinimapScope> {
    let mut out = Vec::new();
    if max == 0 {
        return out;
    }
    out.push(shown);
    if max > 1 && in_level {
        out.push(shown.toggled());
    }
    out
}

/// The top line of a minimap: the node's place in the lesson order and
/// which map it is.
fn header(session: &FlowSession, scope: MinimapScope, view: &MapView) -> String {
    if let Some(paths) = &session.paths {
        let place = paths.place_of(&session.active_node);
        let at = place.map_or(0, |place| paths.steps_before(place) + 1);
        let path = &paths.paths.get(place.map_or(0, |(path, _)| path));
        let label = path.map_or("", |path| path.label.as_str());
        return format!(" {at}/{} {label}", paths.len());
    }
    let at = session
        .nodes
        .iter()
        .position(|n| n.id == session.active_node)
        .map_or(0, |i| i + 1);
    let name = match (scope, &view.level) {
        (MinimapScope::CurrentLevel, Some(level)) => level.as_str(),
        _ => session.title.as_str(),
    };
    format!(" {at}/{} {name}", session.nodes.len())
}

/// The corner rectangle for a minimap of `map`, `stacked` minimaps above
/// the corner already taken.
fn corner(area: Rect, map: &MapLayout, above: u16) -> Option<Rect> {
    let width = u16::try_from(map.width)
        .unwrap_or(u16::MAX)
        .saturating_add(2 * MINIMAP_PAD_COLS)
        .min(area.width / MINIMAP_SHARE);
    let height = u16::try_from(map.height)
        .unwrap_or(u16::MAX)
        .saturating_add(MAP_HEADER_ROWS)
        .min(area.height / MINIMAP_SHARE);
    let bottom = area.row.checked_add(area.height)?.checked_sub(above)?;
    let row = bottom.checked_sub(height)?;
    (width > 0 && height > MAP_HEADER_ROWS && row >= area.row).then_some(Rect {
        row,
        col: area.col + area.width - width,
        width,
        height,
    })
}

impl MapTabs {
    /// Takes the minimap settings of `config.toml`, and shows the minimap
    /// they pick first.
    pub(crate) fn set_minimap_options(&mut self, options: MinimapOptions) {
        self.options = options;
        self.minimap = options.first;
    }

    /// `<leader>hto`: switches which minimap shows first.
    pub(crate) fn toggle_minimap(&mut self) {
        self.minimap = self.minimap.toggled();
    }

    /// Draws the same minimaps over a chat, from the `map` its plugin sent.
    /// One that would hide text goes: it could be of a call that waits for
    /// the user's yes.
    pub(crate) fn render_over_chat(
        &self,
        map: (&MapView, &FlowSession),
        editor: &EditorState,
        grid: &mut CellGrid,
        theme: &UiTheme,
    ) {
        let shown = (self.minimap, self.options.max);
        let theme = theme.for_plugin(&map.1.plugin);
        let free = |grid: &CellGrid, rect: Rect| is_blank(grid, rect);
        render_where(map, (shown, &free), editor, grid, &theme);
    }
}

/// Whether `grid` has no text in `rect`.
fn is_blank(grid: &CellGrid, rect: Rect) -> bool {
    let cell = |row, col| {
        let cell = grid.get(row, col);
        cell.is_none_or(|cell| {
            let text = grid.resolve_grapheme(&cell.grapheme);
            text.trim().is_empty() && !cell.is_continuation
        })
    };
    (rect.row..rect.row + rect.height)
        .all(|row| (rect.col..rect.col + rect.width).all(|col| cell(row, col)))
}

/// Draws the minimaps over the code of the map tab. One that would hide
/// code goes: it could be of a change that waits for the user's yes.
pub(crate) fn render_minimaps(
    (view, session): (&MapView, &FlowSession),
    shown: (MinimapScope, u8),
    editor: &EditorState,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    render_where((view, session), (shown, &is_blank), editor, grid, theme);
}

/// Which minimaps show, and whether one may be drawn in a place.
type Shown<'a> = ((MinimapScope, u8), &'a dyn Fn(&CellGrid, Rect) -> bool);

/// Draws the minimaps up to the first that may not be where it goes.
fn render_where(
    (view, session): (&MapView, &FlowSession),
    ((shown, max), may_draw): Shown<'_>,
    editor: &EditorState,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let area = map_area(editor);
    let mut above = 0;
    for scope in scopes(shown, max, view.level.is_some()) {
        let map = view.minimap(session, sizes(editor), scope == MinimapScope::WholeMap);
        let Some(rect) = corner(area, &map, above) else {
            return;
        };
        if !may_draw(grid, rect) {
            return;
        }
        render_minimap(&map, rect, &header(session, scope, view), grid, theme);
        above += rect.height;
    }
}

#[cfg(test)]
#[path = "map_minimap_tests.rs"]
mod tests;
