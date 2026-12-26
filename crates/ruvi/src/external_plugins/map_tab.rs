//! The map tab of each open flow (decision 0031, 2026-12-22 amendment): a
//! tab next to the review's, opened with the flow, where the flow's map is
//! drawn. Its one window shows an empty scratch buffer of filetype
//! [`MAP_FILETYPE`], so the map's keys are ordinary `[keymaps]` of the
//! `map` context (`:help map-tab`).
//!
//! The flow's mode says which tab the flow wants on screen: `map` moves to
//! the map tab, and the mode follows the tab the user is in, so the step
//! card's `m` and a plugin's `ui/flow/focus` both bring the map up.
//!
//! A code node's code shows in the same window, in place of the map
//! ([`super::map_code`]), with a bar under it.

use std::sync::Arc;

use compact_str::CompactString;
use ruvi_core::editor::{BufferId, EditorState, TabId, WindowId};
use ruvi_core::flow::map::{MapLayout, MapSizes, MapView};
use ruvi_core::flow::{FlowSession, FlowViewMode};
use ruvi_core::layout::Rect;
use ruvi_modal::keymap_spec::MAP_FILETYPE;
use ruvi_tui::ui::flow::{FlowMapHit, cards_canvas, hit_test_map_tab, map_canvas, render_map_tab};
use ruvi_tui::ui::review::{MapCodeBar, render_map_code_bar};
use ruvi_tui::ui::{CellGrid, UiTheme};

use super::arrivals::review_of;
use super::flow::PluginFlows;
use super::map_cards::{self, CardKeys, is_cards};
use super::map_code::{self, CODE_BAR_ROWS, MapCode};
use super::map_minimap::{MinimapOptions, MinimapScope, render_minimaps};
use super::review::PluginReviews;

/// What the label of a map tab starts with, before the review's title.
const TAB_LABEL_PREFIX: &str = "map: ";

/// The map tab of one flow.
#[derive(Clone, Debug)]
pub(super) struct MapTab {
    pub(super) flow: u64,
    pub(super) tab: TabId,
    /// The tab's one window.
    win: WindowId,
    buffer: BufferId,
    view: MapView,
    /// The code shown in place of the map, if any.
    code: Option<MapCode>,
    /// The mode the flow had when last synced.
    mode: FlowViewMode,
    /// The tab the user was in when it opened.
    pub(super) came_from: TabId,
    /// The review whose map this is, until the user is taken to it.
    pub(super) waiting: Option<u64>,
}

/// The map tabs of the open flows.
#[derive(Clone, Debug, Default)]
pub(crate) struct MapTabs {
    pub(super) tabs: Vec<MapTab>,
    /// The minimap settings of `config.toml`.
    options: MinimapOptions,
    /// The minimap shown first now (`<leader>hto` switches it).
    minimap: MinimapScope,
    /// The keys shown under a map of cards.
    pub(super) card_keys: CardKeys,
    /// Active card-map tab and keymap registry revision last synced into `card_keys`.
    pub(super) card_keys_sync: Option<(TabId, u64)>,
}

impl MapTabs {
    /// Opens a map tab for each new flow (after its review's tab), closes
    /// the tab of each flow that closed, closes the flow of each map tab
    /// the user closed, and moves to a flow's map tab when the flow
    /// switched to map mode. Returns whether anything changed.
    pub(crate) fn sync(
        &mut self,
        flows: &mut PluginFlows,
        reviews: &PluginReviews,
        editor: &mut EditorState,
    ) -> bool {
        let mut changed = false;
        let open: Vec<TabId> = editor.tab_order().to_vec();
        for gone in self.tabs.iter().filter(|t| !open.contains(&t.tab)) {
            flows.close_from_user(gone.flow);
            if let Some(code) = &gone.code {
                map_code::drop_copy(editor, code);
            }
            changed = true;
        }
        self.tabs.retain(|t| open.contains(&t.tab));
        let live: Vec<u64> = flows.sessions().iter().map(|s| s.id).collect();
        for closed in self.tabs.iter().filter(|t| !live.contains(&t.flow)) {
            close_tab(editor, closed);
            changed = true;
        }
        self.tabs.retain(|t| live.contains(&t.flow));
        for session in flows.sessions() {
            if !self.tabs.iter().any(|t| t.flow == session.id) {
                let tab = super::arrivals::open_map(editor, session, reviews);
                self.tabs.push(tab);
                changed = true;
            }
        }
        for tab in &mut self.tabs {
            changed |= follow_mode(tab, flows, editor);
            let session = flows.sessions().iter().find(|s| s.id == tab.flow);
            if let (Some(code), Some(session)) = (&mut tab.code, session) {
                changed |= map_code::refresh(editor, tab.win, session, code, reviews);
            }
        }
        changed
    }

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

    /// The code shown in place of the map in tab `tab`, if any.
    pub(crate) fn code_in(&self, tab: TabId) -> Option<&MapCode> {
        self.tabs.iter().find(|t| t.tab == tab)?.code.as_ref()
    }

    /// Shows the code of the selected node of the map in the active tab in
    /// place of the map. Returns whether the node has code to show.
    pub(crate) fn show_code(
        &mut self,
        flows: &PluginFlows,
        reviews: &PluginReviews,
        editor: &mut EditorState,
    ) -> bool {
        let here = editor.active_tab_id();
        let Some(tab) = self.tabs.iter_mut().find(|t| t.tab == here) else {
            return false;
        };
        let (Some(session), Some(node)) = (
            flows.sessions().iter().find(|s| s.id == tab.flow),
            tab.view.selected.clone(),
        ) else {
            return false;
        };
        if tab.code.as_ref().is_some_and(|c| c.node == node) {
            return true;
        }
        let Some(code) = map_code::show(editor, tab.win, session, &node, reviews) else {
            return false;
        };
        if let Some(old) = tab.code.replace(code) {
            map_code::drop_copy(editor, &old);
        }
        let _ = editor.set_tab_dock_rows(tab.tab, CODE_BAR_ROWS);
        true
    }

    /// Puts the map back in the active tab in place of its code. Returns
    /// whether code was shown.
    pub(crate) fn hide_code(&mut self, editor: &mut EditorState) -> bool {
        let here = editor.active_tab_id();
        let Some(tab) = self.tabs.iter_mut().find(|t| t.tab == here) else {
            return false;
        };
        let Some(code) = tab.code.take() else {
            return false;
        };
        map_code::hide(editor, tab.win, tab.buffer, &code);
        let _ = editor.set_tab_dock_rows(tab.tab, 0);
        true
    }

    /// After the selection moved while code shows: shows the code of the
    /// new node, or the map when that node has none.
    pub(crate) fn follow_selection(
        &mut self,
        flows: &PluginFlows,
        reviews: &PluginReviews,
        editor: &mut EditorState,
    ) {
        if !self.show_code(flows, reviews, editor) {
            let _ = self.hide_code(editor);
        }
    }

    /// `zz` while code shows in the active tab: frames its first change.
    pub(crate) fn frame_code(&self, reviews: &PluginReviews, editor: &mut EditorState) {
        let here = editor.active_tab_id();
        if let Some(tab) = self.tabs.iter().find(|t| t.tab == here)
            && let Some(code) = &tab.code
        {
            map_code::frame(editor, tab.win, code, reviews);
        }
    }

    /// Swaps the code in the active tab between browsing (a read-only copy
    /// that keeps the map's keys) and editing the proposal with Vim keys.
    /// Returns whether code was shown.
    pub(crate) fn toggle_editing(
        &mut self,
        flows: &PluginFlows,
        reviews: &PluginReviews,
        editor: &mut EditorState,
    ) -> bool {
        let here = editor.active_tab_id();
        let Some(tab) = self.tabs.iter_mut().find(|t| t.tab == here) else {
            return false;
        };
        let (Some(code), Some(session)) = (
            tab.code.as_mut(),
            flows.sessions().iter().find(|s| s.id == tab.flow),
        ) else {
            return false;
        };
        map_code::toggle_editing(editor, tab.win, session, code, reviews);
        true
    }

    /// The flow whose map tab is `tab`.
    pub(crate) fn flow_in(&self, tab: TabId) -> Option<u64> {
        self.tabs.iter().find(|t| t.tab == tab).map(|t| t.flow)
    }

    /// Whether tab `tab` shows a map of cards.
    pub(crate) fn shows_cards(&self, tab: TabId, flows: &PluginFlows) -> bool {
        let flow = self.flow_in(tab);
        let mut sessions = flows.sessions().iter();
        sessions.any(|s| Some(s.id) == flow && is_cards(s))
    }

    /// Closes the map tab the user is in and goes back to the tab they came
    /// from. The next [`Self::sync`] closes its flow.
    pub(crate) fn close_here(&mut self, editor: &mut EditorState) {
        let here = editor.active_tab_id();
        let Some(tab) = self.tabs.iter().find(|t| t.tab == here) else {
            return;
        };
        if editor.tab_order() == [here] {
            let _ = editor.new_tab();
        } else if editor.tab_order().contains(&tab.came_from) {
            let _ = editor.switch_tab(tab.came_from);
        }
        let _ = editor.close_tab_by_id(here);
        let _ = editor.delete_buffer(tab.buffer, true);
    }

    /// The map tab of flow `flow`.
    pub(crate) fn tab_of(&self, flow: u64) -> Option<TabId> {
        self.tabs.iter().find(|t| t.flow == flow).map(|t| t.tab)
    }

    /// The view of the map in tab `tab`, to change it.
    pub(crate) fn view_mut(&mut self, tab: TabId) -> Option<(u64, &mut MapView)> {
        self.tabs
            .iter_mut()
            .find(|t| t.tab == tab)
            .map(|t| (t.flow, &mut t.view))
    }

    /// Draws the map of the active tab, when it is a map tab, above the
    /// window's statusline, and hides the editor's cursor; or, when code
    /// shows in place of the map, the bar under the code.
    pub(crate) fn render(
        &self,
        flows: &PluginFlows,
        reviews: &PluginReviews,
        editor: &EditorState,
        grid: &mut CellGrid,
        theme: &UiTheme,
    ) {
        let area = map_area(editor);
        let Some(tab) = self.tabs.iter().find(|t| t.tab == editor.active_tab_id()) else {
            return;
        };
        let Some(session) = flows.sessions().iter().find(|s| s.id == tab.flow) else {
            return;
        };
        if let Some(code) = &tab.code {
            render_code_bar(code, session, reviews, editor, grid, theme);
            let shown = (self.minimap, self.options.max);
            render_minimaps((&tab.view, session), shown, editor, grid, theme);
            return;
        }
        let map = tab.view.layout_cached(session, sizes(editor));
        let placement = tab.view.placement(&map, canvas_size(area, session));
        let theme = theme.for_plugin(&session.plugin);
        if is_cards(session) {
            let keys = &self.card_keys;
            map_cards::render((session, &map), placement, keys, editor, grid, &theme);
        } else {
            render_map_tab(&session.snapshot(), &map, placement, area, grid, &theme);
        }
        grid.set_cursor(None, grid.cursor_shape());
    }

    /// A click at screen `(col, row)` in the map tab of the active tab:
    /// selects the box or the filter under it. Returns whether the click
    /// was taken by the map, which it is not while code shows.
    pub(crate) fn click(
        &mut self,
        flows: &mut PluginFlows,
        editor: &EditorState,
        at: (u16, u16),
    ) -> bool {
        let area = map_area(editor);
        let tab = editor.active_tab_id();
        if self.code_in(tab).is_some() {
            return false;
        }
        let Some((flow, view)) = self.view_mut(tab) else {
            return false;
        };
        let Some(session) = flows.session_mut(flow) else {
            return true;
        };
        let map = view.layout_cached(session, sizes(editor));
        let placement = view.placement(&map, canvas_size(area, session));
        if is_cards(session) {
            if let Some(id) = map_cards::card_at(&map, placement, editor, at) {
                let _ = view.select(session, &id);
            }
            return true;
        }
        let snapshot = session.snapshot();
        match hit_test_map_tab(&snapshot, &map, placement, area, at) {
            Some(FlowMapHit::Node(id)) => {
                let id = id.to_owned();
                let _ = view.select(session, &id);
            }
            Some(FlowMapHit::Filter(filter)) => {
                let filter = filter.map(str::to_owned);
                let _ = session.set_filter(filter.as_deref());
            }
            None => {}
        }
        true
    }
}

/// The map's sizes from the options of the active window.
pub(crate) fn sizes(editor: &EditorState) -> MapSizes {
    MapSizes {
        textwidth: usize::from(editor.active_window().options.textwidth),
        view: cells(cards_canvas(map_area(editor))),
    }
}

/// Rows the window's statusline takes at the bottom of the windows' area.
const STATUSLINE_ROWS: u16 = 1;

/// Where the map tab draws: the windows' area without the statusline row
/// of the tab's one window.
pub(crate) fn map_area(editor: &EditorState) -> Rect {
    let area = editor.last_layout_area();
    Rect {
        height: area.height.saturating_sub(STATUSLINE_ROWS),
        ..area
    }
}

/// The size, in cells, of the map of `session` in `area`.
pub(crate) fn canvas_size(area: Rect, session: &FlowSession) -> (usize, usize) {
    cells(if is_cards(session) {
        cards_canvas(area)
    } else {
        map_canvas(area)
    })
}

fn cells(canvas: Rect) -> (usize, usize) {
    (usize::from(canvas.width), usize::from(canvas.height))
}

/// The layout of the map in the active tab, with its flow, when it is a map
/// tab.
pub(crate) fn layout_here<'a>(
    tabs: &'a mut MapTabs,
    flows: &'a mut PluginFlows,
    editor: &EditorState,
) -> Option<(&'a mut MapView, &'a mut FlowSession, Arc<MapLayout>)> {
    let (flow, view) = tabs.view_mut(editor.active_tab_id())?;
    let session = flows.session_mut(flow)?;
    let map = view.layout_cached(session, sizes(editor));
    Some((view, session, map))
}

/// Draws the bar under the code shown in place of the map.
fn render_code_bar(
    code: &MapCode,
    session: &FlowSession,
    reviews: &PluginReviews,
    editor: &EditorState,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let content = editor.last_layout_area();
    let area = Rect {
        row: content.row + content.height,
        height: editor.tab_dock_rows(editor.active_tab_id()),
        ..content
    };
    let (path, node) = map_code::bar_text(code, session, reviews);
    let bar = MapCodeBar {
        node: &node,
        path: &path,
        editing: code.editing,
    };
    render_map_code_bar(bar, area, grid, theme);
}

pub(super) fn open_tab(
    editor: &mut EditorState,
    session: &FlowSession,
    reviews: &PluginReviews,
) -> MapTab {
    let came_from = editor.active_tab_id();
    let review = review_of(session);
    if let Some(review_tab) = review.and_then(|id| reviews.tab_of(id)) {
        let _ = editor.switch_tab(review_tab);
    }
    // Named like the review's tab when the flow walks through a review, so
    // two walkthroughs tell apart; else after the flow.
    let name = review
        .and_then(|id| reviews.store().sessions().iter().find(|s| s.id == id))
        .map_or(session.title.as_str(), |s| s.title.as_str());
    let tab = editor.new_tab();
    let win = editor.active_window().id;
    let buffer = editor.active_buffer_id();
    let _ = editor.set_scratch(buffer);
    let _ = editor.set_unsaved_name(buffer, Some(CompactString::from(&session.title)));
    if let Some(buf) = editor.buffer_mut(buffer) {
        buf.set_filetype(Some(CompactString::new(MAP_FILETYPE)));
    }
    let label = if is_cards(session) {
        name.to_owned()
    } else {
        format!("{TAB_LABEL_PREFIX}{name}")
    };
    let _ = editor.set_tab_label(tab, Some(label));
    let mode = if session.mode == FlowViewMode::Map {
        FlowViewMode::Map
    } else {
        let _ = editor.switch_tab(came_from);
        FlowViewMode::Step
    };
    MapTab {
        flow: session.id,
        tab,
        win,
        buffer,
        view: MapView::default(),
        code: None,
        mode,
        came_from,
        waiting: review.filter(|_| mode == FlowViewMode::Map),
    }
}

fn close_tab(editor: &mut EditorState, tab: &MapTab) {
    let back = editor.active_tab_id();
    if editor.switch_tab(tab.tab) {
        let _ = editor.close_tab();
    }
    if let Some(code) = &tab.code {
        map_code::drop_copy(editor, code);
    }
    let _ = editor.delete_buffer(tab.buffer, true);
    if back != tab.tab {
        let _ = editor.switch_tab(back);
    }
}

/// Moves to the map tab when its flow just switched to map mode, then
/// makes the flow's mode say whether its map tab is the one on screen.
fn follow_mode(tab: &mut MapTab, flows: &mut PluginFlows, editor: &mut EditorState) -> bool {
    let Some(session) = flows.session_mut(tab.flow) else {
        return false;
    };
    let mut changed = false;
    if session.mode == FlowViewMode::Map && tab.mode != FlowViewMode::Map {
        changed |= editor.switch_tab(tab.tab);
    }
    let shown = if editor.active_tab_id() == tab.tab {
        FlowViewMode::Map
    } else {
        FlowViewMode::Step
    };
    session.mode = shown;
    changed |= tab.mode != shown;
    tab.mode = shown;
    changed
}

#[cfg(test)]
#[path = "map_tab_tests.rs"]
mod tests;
