//! Tests of a review whose plugin told its steps: the same answers, in
//! either look.

use ruvi_core::flow::map::MapView;
use ruvi_protocols::plugin::UiFlowUpdateParams;

use super::*;

/// Two changes, whose steps are in the other order. `three` has no step.
fn told() -> Value {
    json!([{ "title": "You press a key", "steps": [
        { "title": "Ruvi asks", "nodes": ["two"] },
        { "title": "Ruvi waits", "nodes": ["one"] },
    ]}])
}

fn three_changes() -> Rig {
    let nodes = [node("one", 0, 0), node("two", 2, 2), node("three", 4, 4)];
    rig("a\nb\nc\nd\ne\n", "A\nb\nC\nd\nE\n", &nodes)
}

fn tell(rig: &mut Rig) {
    let flow = rig.ui.flows.sessions()[0].id;
    let params: UiFlowUpdateParams =
        serde_json::from_value(json!({ "flow": flow, "paths": told() })).unwrap();
    let _ = rig.ui.flows.handle_update("agent", params).unwrap();
    let _ = rig.ui.sync_maps(&mut rig.editor);
}

fn labels(rig: &Rig) -> Vec<String> {
    let paths = rig.ui.flows.sessions()[0].paths.as_ref();
    let paths = paths.iter().flat_map(|paths| &paths.paths);
    paths.map(|path| path.label.clone()).collect()
}

fn view(rig: &mut Rig) -> MapView {
    let here = rig.editor.active_tab_id();
    rig.ui.maps.view_mut(here).unwrap().1.clone()
}

/// `y` follows the steps, and what has no step still waits for an answer:
/// nothing applies before it.
#[test]
fn the_review_goes_along_the_steps_and_then_what_has_none() {
    let mut rig = three_changes();
    tell(&mut rig);
    assert_eq!(labels(&rig), ["You press a key", "Not explained"]);
    let _ = rig.ui.map_command(ENTER, &mut rig.editor);
    for (node, more) in [("two", true), ("one", true), ("three", false)] {
        assert_eq!(rig.node(), Some(node));
        rig.read();
        let done = rig.key(ACCEPT_HUNK);
        assert_eq!(done == ReviewCommand::Done(None), more, "{node}");
    }
}

/// A switch keeps the change and the answers, and needs the code read again.
#[test]
fn a_switch_keeps_the_answers_and_gives_none() {
    let mut rig = three_changes();
    tell(&mut rig);
    let _ = rig.ui.map_command(ENTER, &mut rig.editor);
    rig.read();
    let _ = rig.key(ACCEPT_HUNK);
    let before = rig.decisions();
    assert_eq!(rig.key(TOGGLE_VIEW), ReviewCommand::Done(None));
    assert_eq!(labels(&rig), Vec::<String>::new());
    assert_eq!(rig.node(), Some("one"));
    assert!(matches!(rig.key(ACCEPT_HUNK), ReviewCommand::Done(Some(_))));
    assert_eq!(rig.decisions(), before);
    assert_eq!(rig.key(TOGGLE_VIEW), ReviewCommand::Done(None));
    assert_eq!(labels(&rig).len(), 2);
    assert_eq!(rig.node(), Some("one"));
}

/// The steps come after the map. They don't move a map that is in use.
#[test]
fn steps_that_come_late_wait_for_the_key() {
    let mut rig = three_changes();
    let _ = rig.ui.map_command(ENTER, &mut rig.editor);
    let before = view(&mut rig);
    tell(&mut rig);
    assert_eq!(labels(&rig), Vec::<String>::new());
    assert_eq!(view(&mut rig).selected, before.selected);
    assert_eq!(rig.key(TOGGLE_VIEW), ReviewCommand::Done(None));
    assert_eq!(labels(&rig).len(), 2);
}

#[test]
fn a_review_without_steps_has_one_look() {
    let mut rig = three_changes();
    let ReviewCommand::Done(Some(said)) = rig.key(TOGGLE_VIEW) else {
        panic!("it says why");
    };
    assert!(said.contains("Nobody told it"), "{said}");
}
