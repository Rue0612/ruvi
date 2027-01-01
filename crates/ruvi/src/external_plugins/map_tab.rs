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

use std::cell::RefCell;
use std::sync::Arc;

use ruvi_core::editor::{BufferId, EditorState, TabId, WindowId};
use ruvi_core::flow::map::{MapFoldersLayout, MapLayout, MapSizes, MapView};
use ruvi_core::flow::{FlowSession, FlowViewMode};
use ruvi_core::layout::Rect;
use ruvi_modal::keymap_spec::MAP_FILETYPE;
use ruvi_tui::ui::flow::{cards_canvas, map_canvas, render_map_tab};
use ruvi_tui::ui::review::{CodeMode, MapCodeBar, render_map_code_bar};
use ruvi_tui::ui::{CellGrid, UiTheme};

use super::arrivals::review_of;
use super::flow::PluginFlows;
use super::map_answers::{self, MarkedAt};
use super::map_cards::{self, CardKeys, is_cards};
use super::map_code::{self, CODE_BAR_ROWS, MapCode};
use super::map_minimap::{MinimapOptions, MinimapScope, render_minimaps};
use super::map_owners::Answered;
use super::map_pointer::Motion;
use super::map_read::Reading;
use super::map_review;
use super::map_typing::OverCard;
use super::review::PluginReviews;
use super::review_runs::BuildFiles;

/// What the label of a map tab starts with, before the review's title.
const TAB_LABEL_PREFIX: &str = "map: ";

/// The map tab of one flow.
#[derive(Clone, Debug)]
pub(super) struct MapTab {
    pub(super) flow: u64,
    pub(super) tab: TabId,
    /// The tab's one window.
    pub(super) win: WindowId,
    pub(super) buffer: BufferId,
    pub(super) view: MapView,
    /// The code shown in place of the map, if any.
    pub(super) code: Option<MapCode>,
    /// The nodes of a review's map that were told yes, and to what.
    pub(super) answered: Answered,
    /// What the marks on its nodes were made from.
    pub(super) marked: Option<MarkedAt>,
    /// What the project's manifests named for a build when the first marks
    /// were made. The question before a review is applied reads them again.
    pub(super) build_files: Option<BuildFiles>,
    /// What of the shown code was on the screen.
    pub(super) read: RefCell<Reading>,
    /// What is open over the map, for one of its cards.
    pub(super) over: Option<OverCard>,
    /// The mode the flow had when last synced.
    mode: FlowViewMode,
    /// The tab the user was in when it opened.
    pub(super) came_from: TabId,
    /// The review whose map this is, when opening the review shows the map.
    pub(super) opens: Option<u64>,
}

/// The map tabs of the open flows.
#[derive(Clone, Debug, Default)]
pub(crate) struct MapTabs {
    pub(super) tabs: Vec<MapTab>,
    /// The minimap settings of `config.toml`.
    pub(super) options: MinimapOptions,
    /// The minimap shown first now (`<leader>hto` switches it).
    pub(super) minimap: MinimapScope,
    /// The keys shown under a map of cards.
    pub(super) card_keys: CardKeys,
    /// Whether a chat is open to go to from the map on screen.
    pub(super) has_chat: bool,
    /// The glide and the drag of the map on screen.
    pub(super) motion: Motion,
    /// Where the closed folders of a map stand (`map_folders_layout`).
    pub(super) folders: MapFoldersLayout,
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
            let _ = editor.delete_buffer(gone.buffer, true);
            changed = true;
        }
        self.tabs.retain(|t| open.contains(&t.tab));
        changed |= map_review::sync_nodes(flows, reviews);
        let live: Vec<u64> = flows.sessions().iter().map(|s| s.id).collect();
        for closed in self.tabs.iter().filter(|t| !live.contains(&t.flow)) {
            close_tab(editor, closed);
            changed = true;
        }
        self.tabs.retain(|t| live.contains(&t.flow));
        for session in flows.sessions() {
            if !self.tabs.iter().any(|t| t.flow == session.id) {
                let mut tab = super::arrivals::open_map(editor, session, reviews);
                tab.view.folders = self.folders;
                self.tabs.push(tab);
                changed = true;
            }
        }
        for tab in &mut self.tabs {
            changed |= follow_mode(tab, flows, editor);
            changed |= map_answers::sync(tab, flows, reviews);
            let session = flows.sessions().iter().find(|s| s.id == tab.flow);
            if let (Some(code), Some(session)) = (&mut tab.code, session) {
                changed |= map_code::refresh(editor, tab.win, session, code, reviews);
            }
        }
        changed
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
        tab.read.get_mut().whole = None;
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

    /// `zz` while code shows in the active tab: frames its node's lines.
    pub(crate) fn frame_code(
        &mut self,
        flows: &PluginFlows,
        reviews: &PluginReviews,
        editor: &mut EditorState,
    ) {
        let here = editor.active_tab_id();
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.tab == here)
            && let Some(code) = &mut tab.code
            && let Some(session) = flows.sessions().iter().find(|s| s.id == tab.flow)
        {
            map_code::frame(editor, tab.win, session, code, reviews);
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
            let keys = &self.card_keys.answers;
            render_code_bar(code, (session, keys), reviews, editor, grid, theme);
            let shown = (self.minimap, self.options.max);
            render_minimaps((&tab.view, session), shown, editor, grid, theme);
            return;
        }
        let map = tab.view.layout_cached(session, sizes(editor));
        let placement = tab.view.placement(&map, canvas_size(area, session));
        let placement = self.motion.shown(placement);
        let theme = theme.for_plugin(&session.plugin);
        grid.set_cursor(None, grid.cursor_shape());
        if is_cards(session) {
            let cards = (session, &*map, tab.over.as_ref());
            let placement = (placement, &self.motion);
            let keys = (&self.card_keys, self.has_chat);
            map_cards::render(cards, placement, keys, editor, grid, &theme);
        } else {
            render_map_tab(&session.snapshot(), &map, placement, area, grid, &theme);
            let keys = &self.card_keys;
            map_review::render_map_bar((session, &map), keys, reviews, editor, grid, &theme);
        }
    }
}

/// The map's sizes from the options of the active window.
pub(crate) fn sizes(editor: &EditorState) -> MapSizes {
    MapSizes {
        textwidth: usize::from(editor.active_window().options.textwidth),
        view: cells(cards_canvas(map_area(editor))),
        line_detour: usize::from(editor.active_window().options.map_line_detour),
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

/// The rows under the windows, for the bar of a review's map.
pub(super) fn bar_area(editor: &EditorState) -> Rect {
    let content = editor.last_layout_area();
    Rect {
        row: content.row + content.height,
        height: editor.tab_dock_rows(editor.active_tab_id()),
        ..content
    }
}

/// Draws the bar under the code shown in place of the map.
fn render_code_bar(
    code: &MapCode,
    (session, keys): (&FlowSession, &[(String, &'static str)]),
    reviews: &PluginReviews,
    editor: &EditorState,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let (path, node) = map_code::bar_text(code, session, reviews);
    let is_read = reviews.is_read_only(code.review);
    let mode = match (code.editing, is_read) {
        (true, _) => CodeMode::Editing,
        (_, true) => CodeMode::Reading,
        _ => CodeMode::Browsing,
    };
    let reading = is_read.then(|| map_review::reading_keys(keys));
    let bar = MapCodeBar {
        node: &node,
        file: Some((&path, mode)),
        counts: map_code::tally(code.review, reviews),
        keys: reading.as_deref().unwrap_or(keys),
    };
    render_map_code_bar(bar, bar_area(editor), grid, theme);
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
    let _ = editor.set_unsaved_name(buffer, Some(String::from(&session.title)));
    if let Some(buf) = editor.buffer_mut(buffer) {
        buf.set_filetype(Some(String::from(MAP_FILETYPE)));
    }
    let label = if is_cards(session) {
        name.to_owned()
    } else {
        format!("{TAB_LABEL_PREFIX}{name}")
    };
    let _ = editor.set_tab_label(tab, Some(label));
    if review.is_some() && !is_cards(session) {
        let _ = editor.set_tab_dock_rows(tab, CODE_BAR_ROWS);
    }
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
        view: MapView::opening(session),
        code: None,
        answered: Answered::new(),
        marked: None,
        build_files: None,
        read: RefCell::default(),
        over: None,
        mode,
        came_from,
        opens: review.filter(|_| mode == FlowViewMode::Map),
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
#[path = "map_projects_tests.rs"]
mod projects_tests;
#[cfg(test)]
#[path = "map_tab_tests.rs"]
mod tests;
