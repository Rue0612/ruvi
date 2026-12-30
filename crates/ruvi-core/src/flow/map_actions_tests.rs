use super::super::{FlowNodeState, FlowOpenSpec, FlowStore, FlowUpdateSpec};
use super::*;

fn action(id: &str, key: Option<char>) -> FlowMapActionState {
    FlowMapActionState {
        id: id.to_owned(),
        label: format!("Run {id}"),
        hint: None,
        key,
    }
}

fn spec(layout: FlowLayout, map_actions: Vec<FlowMapActionState>) -> FlowOpenSpec {
    let node = FlowNodeState {
        id: "n".to_owned(),
        title: "n".to_owned(),
        body: String::new(),
        kind: super::super::FlowNodeKind::Explain,
        target: super::super::FlowTarget::None,
        actions: Vec::new(),
        group: None,
        tags: Vec::new(),
        card: None,
    };
    FlowOpenSpec {
        nodes: vec![node],
        layout,
        map_actions,
        ..FlowOpenSpec::default()
    }
}

#[test]
fn a_key_runs_the_first_action_that_asked_for_it() {
    let mut store = FlowStore::new();
    let actions = vec![
        action("tests", Some('t')),
        action("again", Some('t')),
        action("odd", Some('\n')),
    ];
    let id = store.open("p", spec(FlowLayout::Tree, actions)).unwrap();
    let session = store.get(id).unwrap();
    assert_eq!(session.map_action_of('t').unwrap().id, "tests");
    assert_eq!(session.map_actions[2].key, None);
    assert!(session.map_action_of('x').is_none());
}

#[test]
fn an_update_replaces_them_and_leaving_them_out_keeps_them() {
    let mut store = FlowStore::new();
    let tests = action("tests", Some('t'));
    let id = store
        .open("p", spec(FlowLayout::Tree, vec![tests]))
        .unwrap();
    let mut running = action("tests", Some('t'));
    running.hint = Some("testing\u{7}…".to_owned());
    let update = FlowUpdateSpec {
        map_actions: Some(vec![running]),
        ..FlowUpdateSpec::default()
    };
    store.update("p", id, update).unwrap();
    store.update("p", id, FlowUpdateSpec::default()).unwrap();
    let session = store.get(id).unwrap();
    assert_eq!(session.map_actions[0].in_bar(), "testing…");
}

#[test]
fn what_a_map_cannot_show_is_refused() {
    let mut store = FlowStore::new();
    let mut open = |layout, actions| store.open("p", spec(layout, actions)).unwrap_err();
    let one = || vec![action("tests", None)];
    assert_eq!(
        open(FlowLayout::Around, one()),
        FlowError::MapActionsOnCards
    );
    assert_eq!(
        open(FlowLayout::Columns, one()),
        FlowError::MapActionsOnCards
    );
    let twice = [one(), one()].concat();
    let same = FlowError::InvalidId("tests".to_owned());
    assert_eq!(open(FlowLayout::Tree, twice), same);
    let many = (0..=MAX_FLOW_ACTIONS).map(|i| action(&i.to_string(), None));
    assert_eq!(
        open(FlowLayout::Tree, many.collect()),
        FlowError::TooManyMapActions
    );
    let mut long = action("tests", None);
    long.hint = Some("x".repeat(MAX_ACTION_LABEL_CHARS + 1));
    assert!(matches!(
        open(FlowLayout::Tree, vec![long]),
        FlowError::TextTooLong {
            field: "actions.hint",
            ..
        }
    ));
}
