//! Tests of the map tab (decision 0031, 2026-12-22 amendment): it opens
//! with its flow next to the review's tab, follows the flow's mode, closes
//! with the flow, and its keys move around the map.

use std::path::PathBuf;

use ruvi_core::editor::EditorState;
use ruvi_core::flow::FlowViewMode;
use ruvi_core::review::{ReviewFile, ReviewSession};
use ruvi_protocols::plugin::UiFlowOpenParams;
use serde_json::json;

use super::super::flow::FlowOutgoing;
use super::super::host_ui::{CallScope, PluginUi};
use super::super::map_actions::{NEXT_NODE, SELECT_RIGHT, TOGGLE_MAP};
use super::super::roots::Root;

/// A plugin UI with one review open in its tab, from a buffer tab.
fn with_review() -> (PluginUi, EditorState, u64) {
    let mut editor = EditorState::new();
    editor.open_text("mine\n", None);
    let mut ui = PluginUi::default();
    let review = ui.reviews.store.insert(ReviewSession {
        plugin: "agent".to_owned(),
        title: "Turn".to_owned(),
        files: vec![ReviewFile::from_texts(
            PathBuf::from("src/lib.rs"),
            None,
            None,
            "one\n",
            "ONE\n",
        )],
        ..ReviewSession::default()
    });
    ui.reviews.open_view(&mut editor, review);
    let _ = ui.sync_reviews(&mut editor);
    (ui, editor, review)
}

/// A walkthrough as ruvi-harness opens it: a summary, then nodes with
/// cohort labels pointing into the review.
fn open_walkthrough(ui: &mut PluginUi, review: u64, mode: &str) -> u64 {
    let params: UiFlowOpenParams = serde_json::from_value(json!({
        "title": "Walkthrough",
        "mode": mode,
        "nodes": [
            { "id": "summary", "title": "Walkthrough", "body": "One change." },
            { "id": "one", "title": "ONE", "body": "Upper case.", "group": "Core",
              "target": { "kind": "review", "review": review, "file": "src/lib.rs" } },
        ],
    }))
    .unwrap();
    ui.flows.handle_open("agent", params).unwrap().0.flow.0
}

/// The user opens the review from the chat, as `<CR>` on its block does.
fn open_review(ui: &mut PluginUi, editor: &mut EditorState, review: u64) {
    let params = serde_json::from_value(json!({ "review": review })).unwrap();
    ui.focus_review("agent", &params, editor).unwrap();
    let _ = ui.sync_maps(editor);
}

/// A flow in map mode opens its map tab right after the review's tab,
/// named after the flow, without leaving the tab the user is in; opening
/// the review shows it each time (decision 0061).
#[test]
fn a_map_flow_opens_its_tab_after_the_review() {
    let (mut ui, mut editor, review) = with_review();
    let review_tab = ui.reviews.tab_of(review).unwrap();
    let here = editor.tab_order()[0];
    let _ = editor.switch_tab(here);
    let flow = open_walkthrough(&mut ui, review, "map");
    assert!(ui.sync_maps(&mut editor));
    let map_tab = ui.maps.tab_of(flow).unwrap();
    assert_eq!(editor.active_tab_id(), here);
    open_review(&mut ui, &mut editor, review);
    assert_eq!(editor.active_tab_id(), map_tab);
    let order = editor.tab_order();
    let at = |tab| order.iter().position(|&t| t == tab).unwrap();
    assert_eq!(at(map_tab), at(review_tab) + 1);
    assert!(ui.in_map_tab(&editor));
    let _ = editor.switch_tab(here);
    open_review(&mut ui, &mut editor, review);
    assert_eq!(editor.active_tab_id(), map_tab);
}

// Why: a walkthrough arrives by itself, so neither its first node, nor the
// review ending, may move the user (decision 0047).
#[test]
fn a_walkthrough_never_moves_the_user() {
    let (mut ui, mut editor, review) = with_review();
    let here = editor.tab_order()[0];
    let _ = editor.switch_tab(here);
    let params = serde_json::from_value(json!({
        "title": "Walkthrough",
        "mode": "step",
        "active": "one",
        "nodes": [
            { "id": "one", "title": "ONE",
              "target": { "kind": "review", "review": review, "file": "src/lib.rs" } },
        ],
    }))
    .unwrap();
    let scope = CallScope {
        project_root: Root::at_real("/work".into()),
        data_dir: Root::at_real("/data".into()),
        reads_project: false,
    };
    let jump = ui.flows.handle_open("agent", params).unwrap().1;
    assert!(jump.is_some());
    let _ = ui.jump(&mut editor, "agent", jump, &scope);
    assert_eq!(editor.active_tab_id(), here);

    let _ = ui.reviews.cancel(review, &mut editor);
    assert_eq!(editor.active_tab_id(), here);
}

/// A flow in step mode opens its map tab without leaving the tab the user
/// is in; when the flow switches to map mode (the step card's `m`, or the
/// plugin), the map tab comes up, and leaving it puts the flow back in step
/// mode.
#[test]
fn the_map_tab_follows_the_flows_mode() {
    let (mut ui, mut editor, review) = with_review();
    let here = editor.active_tab_id();
    let flow = open_walkthrough(&mut ui, review, "step");
    let _ = ui.sync_maps(&mut editor);
    assert_eq!(editor.active_tab_id(), here);
    ui.flows.session_mut(flow).unwrap().mode = FlowViewMode::Map;
    let _ = ui.sync_maps(&mut editor);
    assert_eq!(Some(editor.active_tab_id()), ui.maps.tab_of(flow));
    let _ = editor.switch_tab(here);
    let _ = ui.sync_maps(&mut editor);
    assert_eq!(ui.flows.sessions()[0].mode, FlowViewMode::Step);
}

/// `<leader>htm` goes from the map to the review's tab and back.
#[test]
fn toggle_map_switches_between_the_map_and_the_review() {
    let (mut ui, mut editor, review) = with_review();
    let flow = open_walkthrough(&mut ui, review, "map");
    let _ = ui.sync_maps(&mut editor);
    open_review(&mut ui, &mut editor, review);
    assert_eq!(ui.map_command(TOGGLE_MAP, &mut editor), None);
    assert_eq!(Some(editor.active_tab_id()), ui.reviews.tab_of(review));
    assert_eq!(ui.map_command(TOGGLE_MAP, &mut editor), None);
    assert_eq!(Some(editor.active_tab_id()), ui.maps.tab_of(flow));
}

/// The plugin closing its flow closes the map tab; the user closing the
/// map tab closes the flow and tells the plugin.
#[test]
fn the_map_tab_and_its_flow_close_together() {
    let (mut ui, mut editor, review) = with_review();
    let flow = open_walkthrough(&mut ui, review, "map");
    let _ = ui.sync_maps(&mut editor);
    open_review(&mut ui, &mut editor, review);
    let tabs = editor.tab_order().len();
    let map = editor.active_buffer_id();
    let _ = editor.close_tab();
    let _ = ui.sync_maps(&mut editor);
    assert_eq!(ui.flows.sessions(), []);
    assert!(editor.buffer(map).is_none(), "its buffer stays");
    let closed = ui.flows.take_outgoing();
    assert!(matches!(closed.as_slice(), [FlowOutgoing::Closed { .. }]));

    let flow_again = open_walkthrough(&mut ui, review, "map");
    let _ = ui.sync_maps(&mut editor);
    open_review(&mut ui, &mut editor, review);
    assert_ne!(flow_again, flow);
    ui.flows
        .handle_close(
            "agent",
            serde_json::from_value(json!({ "flow": flow_again })).unwrap(),
        )
        .unwrap();
    let _ = ui.sync_maps(&mut editor);
    assert_eq!(editor.tab_order().len(), tabs - 1);
    assert!(ui.maps.tab_of(flow_again).is_none());
}

/// The map keys move the selection and make the node the flow's active one.
#[test]
fn map_keys_move_around_the_map() {
    let (mut ui, mut editor, review) = with_review();
    let flow = open_walkthrough(&mut ui, review, "map");
    let _ = ui.sync_maps(&mut editor);
    open_review(&mut ui, &mut editor, review);
    assert_eq!(ui.map_command(SELECT_RIGHT, &mut editor), None);
    assert_eq!(ui.map_command(NEXT_NODE, &mut editor), None);
    let session = ui.flows.sessions().iter().find(|s| s.id == flow).unwrap();
    assert_eq!(session.active_node, "one");
}

/// The map tab draws the boxes; clicking a box selects it, and clicking
/// the `[All]` pill clears the layer filter that `<Tab>` chose.
#[test]
fn clicks_select_boxes_and_filters() {
    use ruvi_core::layout::Rect;
    use ruvi_tui::ui::{CellGrid, UiTheme};

    let (mut ui, mut editor, review) = with_review();
    let params: UiFlowOpenParams = serde_json::from_value(json!({
        "title": "Layers",
        "mode": "map",
        "nodes": [
            { "id": "summary", "title": "Summary" },
            { "id": "one", "title": "First change", "tags": ["t0"],
              "target": { "kind": "review", "review": review, "file": "src/lib.rs" } },
        ],
        "filters": [{ "id": "t0", "label": "Tier 0" }],
    }))
    .unwrap();
    let flow = ui.flows.handle_open("agent", params).unwrap().0.flow.0;
    let _ = ui.sync_maps(&mut editor);
    open_review(&mut ui, &mut editor, review);
    assert_eq!(
        ui.map_command(super::super::map_actions::NEXT_FILTER, &mut editor),
        None
    );
    let filter = |ui: &PluginUi| ui.flows.sessions()[0].active_filter.clone();
    assert_eq!(filter(&ui).as_deref(), Some("t0"));

    editor.set_last_layout_area(Rect {
        row: 1,
        col: 0,
        width: 100,
        height: 20,
    });
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(100, 22);
    ui.maps
        .render(&ui.flows, &ui.reviews, &editor, &mut grid, &theme);
    let find = |grid: &CellGrid, text: &str| {
        (0..grid.height()).find_map(|r| {
            let line = grid.row_text(r);
            line.find(text)
                .map(|c| (u16::try_from(line[..c].chars().count()).unwrap(), r))
        })
    };
    let (col, row) = find(&grid, "First change").expect("box drawn");
    assert!(ui.maps.click(&mut ui.flows, &editor, (col, row)));
    let session = ui.flows.sessions().iter().find(|s| s.id == flow).unwrap();
    assert_eq!(session.active_node, "one");
    let (col, row) = find(&grid, "[All]").expect("pill drawn");
    assert!(ui.maps.click(&mut ui.flows, &editor, (col + 1, row)));
    assert_eq!(filter(&ui), None);
}

/// The step card of a flow that walks through a review shows, and takes its
/// keys, only in that review's tab: not over the chat or a buffer's tab,
/// and not in the map tab.
#[test]
fn the_step_card_shows_only_in_its_reviews_tab() {
    let (mut ui, mut editor, review) = with_review();
    let elsewhere = editor.tab_order()[0];
    let flow = open_walkthrough(&mut ui, review, "step");
    let _ = ui.sync_maps(&mut editor);
    let review_tab = ui.reviews.tab_of(review).unwrap();
    let _ = editor.switch_tab(review_tab);
    assert!(ui.step_card_here(&editor));
    let _ = editor.switch_tab(elsewhere);
    assert!(!ui.step_card_here(&editor));
    let _ = editor.switch_tab(ui.maps.tab_of(flow).unwrap());
    assert!(!ui.step_card_here(&editor));
}

/// `<CR>` on a group box opens the group's own map, with the breadcrumb on
/// top, and `-` goes back up.
#[test]
fn enter_opens_a_group_and_up_comes_back() {
    use ruvi_core::flow::map::GROUP_ID_PREFIX;
    use ruvi_core::layout::Rect;
    use ruvi_tui::ui::{CellGrid, UiTheme};

    use super::super::map_actions::{ENTER, UP};

    let (mut ui, mut editor, review) = with_review();
    let flow = open_walkthrough(&mut ui, review, "map");
    let _ = ui.sync_maps(&mut editor);
    open_review(&mut ui, &mut editor, review);
    let tab = editor.active_tab_id();
    let (_, view) = ui.maps.view_mut(tab).unwrap();
    let group = format!("{GROUP_ID_PREFIX}Core");
    assert!(view.select(ui.flows.session_mut(flow).unwrap(), &group));
    assert_eq!(ui.map_command(ENTER, &mut editor), None);
    let level = |ui: &mut PluginUi| ui.maps.view_mut(tab).unwrap().1.level.clone();
    assert_eq!(level(&mut ui).as_deref(), Some("Core"));
    assert!(ui.maps.code_in(tab).is_none());

    editor.set_last_layout_area(Rect {
        row: 1,
        col: 0,
        width: 100,
        height: 20,
    });
    let mut grid = CellGrid::new(100, 22);
    ui.maps.render(
        &ui.flows,
        &ui.reviews,
        &editor,
        &mut grid,
        &UiTheme::default(),
    );
    assert!(
        grid.row_text(1).contains("Walkthrough › Core"),
        "{}",
        grid.row_text(1)
    );

    assert_eq!(ui.map_command(UP, &mut editor), None);
    assert_eq!(level(&mut ui), None);
}
