use ruvi_protocols::plugin::UiFlowOpenParams;
use serde_json::{Value, json};

use super::super::flow::FlowOutgoing;
use super::super::map_actions::WHOLE;
use super::*;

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
        FlowOutgoing::Action { params, .. } => Some((params.node, params.action)),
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
    let hub = "hjkl move   <CR> go in   n new agent   q back";
    assert!(all.contains(hub), "{all}");
    let _ = ui.map_command(ENTER, &mut editor);
    let inside = draw(&ui, &editor);
    let hub = "hjkl move   n new agent   - out   q back";
    assert!(inside.contains(hub), "{inside}");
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
