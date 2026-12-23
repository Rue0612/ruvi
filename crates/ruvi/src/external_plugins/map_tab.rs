//! The map tab of each open flow (decision 0031, 2026-12-22 amendment): a
//! tab next to the review's, opened with the flow, where the flow's map is
//! drawn. Its one window shows an empty scratch buffer of filetype
//! [`MAP_FILETYPE`], so the map's keys are ordinary `[keymaps]` of the
//! `map` context (`:help map-tab`).
//!
//! The flow's mode says which tab the flow wants on screen: `map` moves to
//! the map tab, and the mode follows the tab the user is in, so the step
//! card's `m` and a plugin's `ui/flow/focus` both bring the map up.

use compact_str::CompactString;
use ruvi_core::editor::{BufferId, EditorState, TabId};
use ruvi_core::flow::map::{MapLayout, MapSizes, MapView};
use ruvi_core::flow::{FlowSession, FlowTarget, FlowViewMode};
use ruvi_core::layout::Rect;
use ruvi_modal::keymap_spec::MAP_FILETYPE;
use ruvi_tui::ui::flow::{FlowMapHit, hit_test_map_tab, map_canvas, render_map_tab};
use ruvi_tui::ui::{CellGrid, UiTheme};

use super::flow::PluginFlows;
use super::review::PluginReviews;

/// What the label of a map tab starts with, before the review's title.
const TAB_LABEL_PREFIX: &str = "map: ";

/// The map tab of one flow.
#[derive(Clone, Debug)]
struct MapTab {
    flow: u64,
    tab: TabId,
    buffer: BufferId,
    view: MapView,
    /// The mode the flow had when last synced.
    mode: FlowViewMode,
}

/// The map tabs of the open flows.
#[derive(Clone, Debug, Default)]
pub(crate) struct MapTabs {
    tabs: Vec<MapTab>,
}

/// The review a flow points into: the one its first review target names.
fn review_of(session: &FlowSession) -> Option<u64> {
    session.nodes.iter().find_map(|n| match n.target {
        FlowTarget::Review { review, .. } => Some(review),
        _ => None,
    })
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
                let tab = open_tab(editor, session, reviews);
                self.tabs.push(tab);
                changed = true;
            }
        }
        for tab in &mut self.tabs {
            changed |= follow_mode(tab, flows, editor);
        }
        changed
    }

    /// The flow whose map tab is `tab`.
    pub(crate) fn flow_in(&self, tab: TabId) -> Option<u64> {
        self.tabs.iter().find(|t| t.tab == tab).map(|t| t.flow)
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
    /// window's statusline, and hides the editor's cursor.
    pub(crate) fn render(
        &self,
        flows: &PluginFlows,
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
        let map = tab.view.layout(session, sizes(editor));
        let placement = tab.view.placement(&map, canvas_size(area));
        let theme = theme.for_plugin(&session.plugin);
        render_map_tab(&session.snapshot(), &map, placement, area, grid, &theme);
        grid.set_cursor(None, grid.cursor_shape());
    }

    /// A click at screen `(col, row)` in the map tab of the active tab:
    /// selects the box or the filter under it. Returns whether the click
    /// was in a map tab.
    pub(crate) fn click(
        &mut self,
        flows: &mut PluginFlows,
        editor: &EditorState,
        at: (u16, u16),
    ) -> bool {
        let area = map_area(editor);
        let tab = editor.active_tab_id();
        let Some((flow, view)) = self.view_mut(tab) else {
            return false;
        };
        let Some(session) = flows.session_mut(flow) else {
            return true;
        };
        let map = view.layout(session, sizes(editor));
        let placement = view.placement(&map, canvas_size(area));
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

/// The size, in cells, of the map under the tab's header in `area`.
pub(crate) fn canvas_size(area: Rect) -> (usize, usize) {
    let canvas = map_canvas(area);
    (usize::from(canvas.width), usize::from(canvas.height))
}

/// The layout of the map in the active tab, with its flow, when it is a map
/// tab.
pub(crate) fn layout_here<'a>(
    tabs: &'a mut MapTabs,
    flows: &'a mut PluginFlows,
    editor: &EditorState,
) -> Option<(&'a mut MapView, &'a mut FlowSession, MapLayout)> {
    let (flow, view) = tabs.view_mut(editor.active_tab_id())?;
    let session = flows.session_mut(flow)?;
    let map = view.layout(session, sizes(editor));
    Some((view, session, map))
}

fn open_tab(editor: &mut EditorState, session: &FlowSession, reviews: &PluginReviews) -> MapTab {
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
    let buffer = editor.active_buffer_id();
    let _ = editor.set_scratch(buffer);
    if let Some(buf) = editor.buffer_mut(buffer) {
        buf.set_filetype(Some(CompactString::new(MAP_FILETYPE)));
    }
    let _ = editor.set_tab_label(tab, Some(format!("{TAB_LABEL_PREFIX}{name}")));
    let mode = if session.mode == FlowViewMode::Map {
        FlowViewMode::Map
    } else {
        let _ = editor.switch_tab(came_from);
        FlowViewMode::Step
    };
    MapTab {
        flow: session.id,
        tab,
        buffer,
        view: MapView::default(),
        mode,
    }
}

fn close_tab(editor: &mut EditorState, tab: &MapTab) {
    let back = editor.active_tab_id();
    if editor.switch_tab(tab.tab) {
        let _ = editor.close_tab();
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
