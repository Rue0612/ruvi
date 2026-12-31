use ruvi_protocols::plugin::UiFlowOpenParams;
use serde_json::{Value, json};

use super::super::flow::FlowOutgoing;
use super::super::map_actions::{TOGGLE_MAP, UP, WHOLE};
use super::super::views::{self, PluginViews, ViewSizes};
use super::*;
use crate::app::plugin_ui::{draw_layers, draw_tab};
use crate::plugin::PluginHost;

/// A map as the harness sends it: `projects`, each with that many agents.
fn open(ui: &mut PluginUi, editor: &mut EditorState, projects: &[usize]) -> u64 {
    let (mut nodes, mut edges) = (Vec::new(), Vec::new());
    for (p, agents) in projects.iter().enumerate() {
        let new = json!([{ "id": "new", "label": "new agent", "key": "n" }]);
        nodes.push(
            json!({ "id": format!("p{p}"), "title": format!("p{p}"), "actions": new,
            "card": { "label": "PROJECT", "border": "double", "style": "info" } }),
        );
        for a in 0..*agents {
            let id = format!("p{p}/a{a}");
            nodes.push(json!({ "id": id, "title": id, "card": { "label": "AGENT" },
                "actions": [{ "id": "open", "label": "open" },
                            { "id": "new", "label": "new agent", "key": "n" },
                            { "id": "sort", "label": "sort", "key": "o" },
                            { "id": "bad", "label": "steal", "key": "j" }] }));
            edges.push(json!({ "from": format!("p{p}"), "to": id }));
        }
    }
    let params = json!({ "title": "Harness map", "layout": "around", "nodes": nodes,
        "edges": edges, "summary": [{ "text": "3 agents", "style": "muted" }] });
    let params: UiFlowOpenParams = serde_json::from_value(params).unwrap();
    let (opened, jump) = ui.flows.handle_open("harness", params).unwrap();
    assert!(jump.is_none());
    let _ = ui.sync_maps(editor);
    opened.flow.0
}

fn with_map(projects: &[usize]) -> (PluginUi, EditorState) {
    let mut editor = EditorState::new();
    editor.open_text("mine\n", None);
    let mut ui = PluginUi::default();
    let _ = open(&mut ui, &mut editor, projects);
    (ui, editor)
}

fn registry() -> KeymapRegistry {
    let mut registry = KeymapRegistry::new();
    let features = crate::keymaps::Features {
        file_tree: None,
        terminal: false,
    };
    crate::keymaps::register_feature_defaults(&mut registry, features);
    registry
}

fn selected(ui: &mut PluginUi, editor: &EditorState) -> String {
    let (_, _, map) = layout_here(&mut ui.maps, &mut ui.flows, editor).unwrap();
    map.selected().unwrap().id.clone()
}

fn actions(ui: &mut PluginUi) -> Vec<(String, String)> {
    let sent = ui.flows.take_outgoing().into_iter();
    sent.filter_map(|out| match out {
        FlowOutgoing::Action { params, .. } => Some((params.node.unwrap(), params.action)),
        FlowOutgoing::Closed { .. } => None,
    })
    .collect()
}

fn press(ui: &mut PluginUi, editor: &EditorState, ch: char) -> bool {
    ui.card_key(KeyPress::char(ch), editor, &registry())
}

#[test]
fn the_map_opens_in_its_own_tab_and_shows_no_step_card() {
    let (ui, mut editor) = with_map(&[2]);
    assert!(ui.in_map_tab(&editor));
    let _ = editor.prev_tab();
    assert!(!ui.step_card_here(&editor));
}

#[test]
fn enter_opens_the_card_and_keys_run_its_actions() {
    let (mut ui, mut editor) = with_map(&[2]);
    let _ = ui.map_command(ENTER, &mut editor);
    assert_eq!(actions(&mut ui), [("p0".to_owned(), "new".to_owned())]);
    let _ = ui.map_command(SELECT_UP, &mut editor);
    assert_eq!(selected(&mut ui, &editor), "p0/a0");
    let _ = ui.map_command(ENTER, &mut editor);
    assert!(press(&mut ui, &editor, 'n'));
    let agent = "p0/a0".to_owned();
    let wanted = [
        (agent.clone(), "open".to_owned()),
        (agent, "new".to_owned()),
    ];
    assert_eq!(actions(&mut ui), wanted);
}

#[test]
fn a_card_cannot_take_the_keys_of_the_map_or_of_vim() {
    let (mut ui, mut editor) = with_map(&[2]);
    let _ = ui.map_command(SELECT_UP, &mut editor);
    for key in ['j', ':', ' ', 'x'] {
        assert!(!press(&mut ui, &editor, key), "{key:?}");
    }
    assert_eq!(actions(&mut ui), []);
    let _ = editor.prev_tab();
    assert!(!press(&mut ui, &editor, 'n'), "only in the map's tab");
}

/// The minimap is over a review's code and over a chat, never over cards.
#[test]
fn the_key_of_the_minimap_is_free_on_a_map_of_cards() {
    let (mut ui, mut editor) = with_map(&[2]);
    let _ = ui.map_command(SELECT_UP, &mut editor);
    assert!(press(&mut ui, &editor, 'o'));
    assert_eq!(actions(&mut ui)[0].1, "sort");
}

#[test]
fn a_project_opens_its_own_map_and_past_its_edge_is_the_way_out() {
    let (mut ui, mut editor) = with_map(&[1, 1]);
    let _ = ui.map_command(SELECT_RIGHT, &mut editor);
    assert_eq!(selected(&mut ui, &editor), "p1");
    let _ = ui.map_command(ENTER, &mut editor);
    assert_eq!(actions(&mut ui), [], "going in is no action");
    let level = |ui: &mut PluginUi, editor: &EditorState| {
        let (_, _, map) = layout_here(&mut ui.maps, &mut ui.flows, editor).unwrap();
        map.level.clone()
    };
    assert_eq!(level(&mut ui, &editor).as_deref(), Some("p1"));
    for out in [SELECT_LEFT, UP, WHOLE] {
        let _ = ui.map_command(ENTER, &mut editor);
        assert!(level(&mut ui, &editor).is_some(), "{out}");
        let _ = ui.map_command(out, &mut editor);
        assert_eq!(level(&mut ui, &editor), None, "{out}");
        assert_eq!(selected(&mut ui, &editor), "p1", "{out}");
    }
}

#[test]
fn back_closes_the_map_and_tells_the_plugin() {
    let mut editor = EditorState::new();
    editor.open_text("one\n", None);
    let here = editor.active_tab_id();
    let _ = editor.new_tab();
    let _ = editor.switch_tab(here);
    let mut ui = PluginUi::default();
    let _ = open(&mut ui, &mut editor, &[1]);
    let _ = ui.map_command(BACK, &mut editor);
    assert_eq!(editor.active_tab_id(), here);
    let _ = ui.sync_maps(&mut editor);
    assert_eq!(ui.flows.sessions(), []);
    let sent = ui.flows.take_outgoing();
    assert!(matches!(sent[..], [FlowOutgoing::Closed { .. }]));
}

/// The map of `projects`, opened by a plugin that asks for `back`.
fn with_way_back(projects: &[usize]) -> (PluginUi, EditorState) {
    let (mut ui, editor) = with_map(projects);
    let flow = ui.maps.flow_in(editor.active_tab_id()).unwrap();
    assert!(!ui.flows.session_mut(flow).unwrap().back);
    ui.flows.session_mut(flow).unwrap().back = true;
    (ui, editor)
}

#[test]
fn up_from_the_outer_map_closes_a_map_that_has_a_way_back() {
    let (mut ui, mut editor) = with_way_back(&[1, 1]);
    let map = editor.active_tab_id();
    let _ = ui.map_command(ENTER, &mut editor);
    let _ = ui.map_command(UP, &mut editor);
    assert_eq!(editor.active_tab_id(), map, "out of the inner map only");
    let _ = ui.map_command(UP, &mut editor);
    assert_ne!(editor.active_tab_id(), map);
    let _ = ui.sync_maps(&mut editor);
    let sent = ui.flows.take_outgoing();
    assert!(matches!(sent[..], [FlowOutgoing::Closed { .. }]));
}

#[test]
fn up_from_the_outer_map_stays_without_a_way_back() {
    let (mut ui, mut editor) = with_map(&[1]);
    let map = editor.active_tab_id();
    let _ = ui.map_command(UP, &mut editor);
    assert_eq!(editor.active_tab_id(), map);
}

#[test]
fn the_keys_under_the_cards_are_the_users() {
    let (mut ui, editor) = with_map(&[1, 1]);
    ui.sync_card_keys(&editor, &registry());
    let mut grid = CellGrid::new(100, 28);
    let theme = UiTheme::default();
    let mut draw = |ui: &PluginUi, editor: &EditorState| {
        ui.maps
            .render(&ui.flows, &ui.reviews, editor, &mut grid, &theme);
        let rows: Vec<_> = (0..28).map(|r| grid.row_text(r)).collect();
        rows.join("\n")
    };
    let mut editor = editor;
    editor.sync_visible_viewports(100, 28, |_, _| 0);
    let all = draw(&ui, &editor);
    let hub = "hjkl move   Enter go in   n new agent   q back";
    assert!(all.contains(hub), "{all}");
    let _ = ui.map_command(ENTER, &mut editor);
    let inside = draw(&ui, &editor);
    let hub = "hjkl move   n new agent   - out   q back";
    assert!(inside.contains(hub), "{inside}");
    let (mut ui, mut editor) = with_way_back(&[1]);
    ui.sync_card_keys(&editor, &registry());
    editor.sync_visible_viewports(100, 28, |_, _| 0);
    let outer = draw(&ui, &editor);
    assert!(outer.contains("n new agent   - out   q back"), "{outer}");
}

#[test]
fn an_older_plugin_still_gets_the_tree() {
    let params: Value = json!({ "nodes": [{ "id": "a", "title": "A" }] });
    let params: UiFlowOpenParams = serde_json::from_value(params).unwrap();
    let mut ui = PluginUi::default();
    let _ = ui.flows.handle_open("tour", params).unwrap();
    assert!(!is_cards(&ui.flows.sessions()[0]));
    assert!(ui.flows.active().is_some());
}

#[test]
fn asking_for_an_open_map_goes_to_it_and_back_returns() {
    let (mut ui, mut editor) = with_map(&[1]);
    let map = editor.active_tab_id();
    let flow = ui.maps.flow_in(map).unwrap();
    let elsewhere = editor.new_tab();
    ui.maps.show_cards(flow, &ui.flows, &mut editor);
    assert_eq!(editor.active_tab_id(), map);
    let _ = ui.map_command(BACK, &mut editor);
    assert_eq!(editor.active_tab_id(), elsewhere);
}

#[test]
fn m_on_a_map_of_cards_goes_to_the_last_chat_of_its_plugin() {
    let (mut ui, mut editor) = with_map(&[1]);
    let map = editor.active_tab_id();
    let told = ui.map_command(TOGGLE_MAP, &mut editor);
    assert_eq!(told.as_deref(), Some("No chat open yet"));
    assert_eq!(editor.active_tab_id(), map);
    let plugin = ui.flows.sessions()[0].plugin.clone();
    let mut chat = |editor: &mut EditorState, plugin: &str| {
        let tab = editor.new_tab();
        ui.chats.open(editor, tab, plugin, None);
        tab
    };
    let older = chat(&mut editor, &plugin);
    let newer = chat(&mut editor, &plugin);
    let _ = chat(&mut editor, "another");
    for wanted in [newer, older] {
        let _ = editor.switch_tab(wanted);
        let _ = editor.switch_tab(map);
        assert_eq!(ui.map_command(TOGGLE_MAP, &mut editor), None);
        assert_eq!(editor.active_tab_id(), wanted);
    }
}

#[test]
fn idle_ticks_skip_layout_and_navigation_runs_layout_at_most_once() {
    use ruvi_core::flow::map::around_layout_calls;
    use ruvi_protocols::plugin::UiFlowUpdateParams;

    let mut editor = EditorState::new();
    editor.open_text("mine\n", None);
    let other_tab = editor.active_tab_id();
    editor.sync_visible_viewports(100, 28, |_, _| 0);
    let mut reg = registry();
    let mut ui = PluginUi::default();
    let flow = open(&mut ui, &mut editor, &[3, 2]);
    let map_tab = editor.active_tab_id();
    assert!(ui.in_map_tab(&editor));

    let mut grid = CellGrid::new(100, 28);
    let theme = UiTheme::default();
    let tick = |ui: &mut PluginUi, editor: &mut EditorState, reg: &KeymapRegistry| {
        let _ = ui.sync_maps(editor);
        ui.sync_card_keys(editor, reg);
    };
    let draw = |ui: &PluginUi, editor: &EditorState, grid: &mut CellGrid| {
        ui.maps.render(&ui.flows, &ui.reviews, editor, grid, &theme);
    };

    // Initial tick + render populates layout cache and reads CardKeys once.
    let layouts_before = around_layout_calls();
    let reads_before = card_keys_reads();
    tick(&mut ui, &mut editor, &reg);
    draw(&ui, &editor, &mut grid);
    assert_eq!(around_layout_calls() - layouts_before, 1);
    assert_eq!(card_keys_reads() - reads_before, 1);

    // Repeated idle ticks + renders must perform zero `around::layout` and zero `CardKeys::read`.
    let layouts_before = around_layout_calls();
    let reads_before = card_keys_reads();
    for _ in 0..5 {
        tick(&mut ui, &mut editor, &reg);
        draw(&ui, &editor, &mut grid);
    }
    assert_eq!(around_layout_calls() - layouts_before, 0);
    assert_eq!(card_keys_reads() - reads_before, 0);

    // One directional keypress + tick + render must run `around::layout` at most once.
    let layouts_before = around_layout_calls();
    let reads_before = card_keys_reads();
    let _ = ui.map_command(SELECT_RIGHT, &mut editor);
    tick(&mut ui, &mut editor, &reg);
    draw(&ui, &editor, &mut grid);
    assert_eq!(selected(&mut ui, &editor), "p1");
    assert_eq!(around_layout_calls() - layouts_before, 1);
    assert_eq!(card_keys_reads() - reads_before, 0);

    // Updating a keymap re-reads CardKeys once on the next tick without recomputing layout.
    let layouts_before = around_layout_calls();
    let reads_before = card_keys_reads();
    reg.bind_notation(
        KeyScope::ModeFiletype {
            mode: Mode::Normal,
            filetype: MAP_FILETYPE.into(),
        },
        "g",
        ruvi_modal::Action::NoOp,
        "test",
    )
    .unwrap();
    tick(&mut ui, &mut editor, &reg);
    assert_eq!(around_layout_calls() - layouts_before, 0);
    assert_eq!(card_keys_reads() - reads_before, 1);

    // Switching away and back re-syncs CardKeys once without recomputing layout.
    let layouts_before = around_layout_calls();
    let reads_before = card_keys_reads();
    assert!(editor.switch_tab(other_tab));
    tick(&mut ui, &mut editor, &reg);
    assert_eq!(card_keys_reads() - reads_before, 0);
    assert!(editor.switch_tab(map_tab));
    tick(&mut ui, &mut editor, &reg);
    assert_eq!(around_layout_calls() - layouts_before, 0);
    assert_eq!(card_keys_reads() - reads_before, 1);

    // Live plugin `ui/flow/update` bumps revision and invalidates cached layout.
    let layouts_before = around_layout_calls();
    let update: UiFlowUpdateParams = serde_json::from_value(json!({
        "flow": flow,
        "upsertNodes": [{
            "id": "p0",
            "title": "p0 updated",
            "card": { "label": "PROJECT", "border": "double", "style": "info" }
        }]
    }))
    .unwrap();
    let _ = ui.flows.handle_update("harness", update).unwrap();
    draw(&ui, &editor, &mut grid);
    assert_eq!(around_layout_calls() - layouts_before, 1);
    let text: String = (0..28)
        .map(|r| grid.row_text(r))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(text.contains("p0 updated"), "{text}");
}

/// Sends the map's flow `method` with `params`, as its plugin would.
fn ask(ui: &mut PluginUi, editor: &mut EditorState, update: bool, params: Value) {
    if update {
        let params = serde_json::from_value(params).unwrap();
        let _ = ui.flows.handle_update("harness", params).unwrap();
    } else {
        let params = serde_json::from_value(params).unwrap();
        let _ = ui.flows.handle_focus("harness", &params).unwrap();
    }
    let _ = ui.sync_maps(editor);
}

#[test]
fn an_open_map_goes_to_the_card_its_plugin_asks_for() {
    let (mut ui, mut editor) = with_map(&[2, 1]);
    let flow = ui.maps.flow_in(editor.active_tab_id()).unwrap();
    let _ = ui.map_command(SELECT_RIGHT, &mut editor);
    assert_eq!(selected(&mut ui, &editor), "p1");
    ask(
        &mut ui,
        &mut editor,
        false,
        json!({ "flow": flow, "node": "p0/a1" }),
    );
    assert_eq!(selected(&mut ui, &editor), "p0/a1");
    ask(
        &mut ui,
        &mut editor,
        true,
        json!({ "flow": flow, "active": "p0" }),
    );
    assert_eq!(selected(&mut ui, &editor), "p0");
    let _ = ui.map_command(SELECT_RIGHT, &mut editor);
    ask(
        &mut ui,
        &mut editor,
        true,
        json!({ "flow": flow, "title": "New" }),
    );
    ask(&mut ui, &mut editor, false, json!({ "flow": flow }));
    assert_eq!(selected(&mut ui, &editor), "p1", "the user's card stays");
}

#[test]
fn the_card_asked_for_waits_for_an_open_menu() {
    let (mut ui, mut editor) = with_map(&[1]);
    let flow = ui.maps.flow_in(editor.active_tab_id()).unwrap();
    let _ = ui.map_command(ACTIONS, &mut editor);
    ask(
        &mut ui,
        &mut editor,
        false,
        json!({ "flow": flow, "node": "p0/a0" }),
    );
    assert_eq!(selected(&mut ui, &editor), "p0");
    ui.maps.tabs[0].over = None;
    let _ = ui.sync_maps(&mut editor);
    assert_eq!(selected(&mut ui, &editor), "p0/a0");
}

/// The window had the keys but was drawn under the map, so nobody saw it.
#[test]
fn a_plugin_window_draws_over_the_map() {
    let (ui, editor) = with_map(&[2]);
    let _ = editor.compute_tab_layout(80, 24);
    let mut windows = PluginHost::new();
    windows.register(views::plugin_spec(ViewSizes {
        float_width: 60,
        float_height: 70,
        panel_width: 40,
        panel_height: 40,
    }));
    assert!(windows.load(views::PLUGIN_NAME));
    let view = json!({ "kind": "float", "lines": [[{ "text": "in the window" }]] });
    let view = serde_json::from_value(view).unwrap();
    let open = windows.get_mut::<PluginViews>().unwrap();
    open.open("harness", view).unwrap();
    let mut grid = CellGrid::new(80, 24);
    draw_tab(&ui, &editor, &mut grid, &UiTheme::default());
    draw_layers(Some(&ui), &windows, &editor, &mut grid, &UiTheme::default());
    let screen: String = (0..24).map(|row| grid.row_text(row) + "\n").collect();
    assert!(screen.contains("in the window"), "{screen}");
    assert!(
        screen.contains("3 agents"),
        "the map is behind it: {screen}"
    );
}
