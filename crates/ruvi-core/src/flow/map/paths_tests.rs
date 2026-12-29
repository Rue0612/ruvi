//! Tests of the map of a flow with paths (decision 0093).

use super::*;
use crate::flow::{FlowJoint, FlowNodeState, FlowOpenSpec, FlowStore, HOST_NODE_PREFIX};

const SIZES: MapSizes = MapSizes {
    textwidth: 80,
    view: (100, 26),
    line_detour: 30,
};

fn node(id: &str) -> FlowNodeState {
    FlowNodeState {
        id: id.to_owned(),
        title: id.to_owned(),
        body: "What it is about.".to_owned(),
        kind: FlowNodeKind::Explain,
        target: crate::flow::FlowTarget::None,
        actions: Vec::new(),
        group: None,
        tags: Vec::new(),
        card: None,
    }
}

fn id(name: &str) -> String {
    format!("{HOST_NODE_PREFIX}{name}")
}

fn line(mark: FlowMark, text: &str) -> FlowJoint {
    FlowJoint {
        mark,
        text: text.to_owned(),
    }
}

fn step(name: &str, nodes: &[&str], before: Vec<FlowJoint>) -> FlowStep {
    FlowStep {
        title: name.to_owned(),
        text: "Why it is here.".to_owned(),
        nodes: nodes.iter().map(|node| id(node)).collect(),
        before,
        ..FlowStep::default()
    }
}

/// `a`, a branch `side`, and `b`, which has two nodes; then a path of `c`.
fn flow() -> FlowSession {
    let mut store = FlowStore::new();
    let spec = FlowOpenSpec {
        nodes: vec![node("root")],
        ..FlowOpenSpec::default()
    };
    let flow = store.open("ruvi:", spec).unwrap();
    let mut session = store.get(flow).unwrap().clone();
    let nodes = [
        ("a", "One"),
        ("side", "One"),
        ("b", "One"),
        ("b2", "One"),
        ("c", "Two"),
    ];
    let nodes = nodes.map(|(name, path)| FlowNodeState {
        group: Some(path.to_owned()),
        ..node(&id(name))
    });
    let one = vec![
        step("a", &["a"], Vec::new()),
        FlowStep {
            is_side: true,
            ..step("side", &["side"], vec![line(FlowMark::Fork, "if off")])
        },
        step("b", &["b", "b2"], vec![line(FlowMark::Next, "calls b")]),
    ];
    let path = |label: &str, steps, end| FlowPath {
        label: label.to_owned(),
        note: Vec::new(),
        steps,
        end,
    };
    let paths = vec![
        path("One", one, Vec::new()),
        path(
            "Two",
            vec![step("c", &["c"], Vec::new())],
            vec![line(FlowMark::Next, "then b")],
        ),
    ];
    assert!(session.set_host_paths(nodes.to_vec(), Some(FlowPaths { paths })));
    session
}

fn selecting(name: &str) -> MapView {
    MapView {
        zoom: MapZoom::Part,
        selected: Some(name.to_owned()),
        ..MapView::default()
    }
}

fn titles(map: &MapLayout) -> Vec<&str> {
    map.boxes.iter().map(|b| b.title.as_str()).collect()
}

#[test]
fn the_steps_of_the_selected_path_show() {
    let session = flow();
    let map = selecting("root").layout(&session, SIZES);
    assert_eq!(titles(&map), ["root", "One", "Two", "a", "side", "b"]);
    let map = selecting(&id("c")).layout(&session, SIZES);
    assert_eq!(titles(&map), ["root", "One", "Two", "c"]);
    assert_eq!(map.selected().unwrap().title, "c");
    assert_eq!(map.joints[0].text, "then b");
    let far = MapView {
        zoom: MapZoom::Groups,
        ..selecting("root")
    };
    assert_eq!(titles(&far.layout(&session, SIZES)), ["root", "One", "Two"]);
}

/// The branch is one level in, and the main way goes on beside it.
#[test]
fn a_branch_is_beside_the_way() {
    let session = flow();
    let map = selecting("root").layout(&session, SIZES);
    let at = |title: &str| map.boxes.iter().find(|b| b.title == title).unwrap();
    let (a, side, b) = (at("a"), at("side"), at("b"));
    assert_eq!((a.x, side.x), (b.x, a.x + SIDE_INDENT));
    assert!(a.y < side.y && side.y < b.y);
    let marks: Vec<_> = map.joints.iter().map(|j| (j.mark, j.y, &*j.text)).collect();
    let expected = [
        (MapMark::Path(FlowMark::Fork), side.y - 1, "if off"),
        (MapMark::Way, side.y, ""),
        (MapMark::Path(FlowMark::Next), b.y - 1, "calls b"),
    ];
    assert_eq!(marks, expected);
    // No line is over a box.
    for joint in &map.joints {
        assert_eq!(map.hit_test(joint.x, joint.y), None);
    }
}

/// Nothing goes on after the last branch.
#[test]
fn a_branch_at_the_end_has_no_line_beside_it() {
    let mut session = flow();
    let mut paths = session.paths.clone().unwrap();
    paths.paths[0].steps.truncate(2);
    let nodes = session.nodes[1..].to_vec();
    assert!(session.set_host_paths(nodes, Some(paths)));
    let map = selecting("root").layout(&session, SIZES);
    let marks: Vec<_> = map.joints.iter().map(|j| j.mark).collect();
    assert_eq!(marks, [MapMark::LastFork]);
}

/// A step is one box, whichever of its nodes is selected.
#[test]
fn a_box_stands_for_all_the_nodes_of_its_step() {
    let session = flow();
    let map = selecting(&id("b2")).layout(&session, SIZES);
    let selected = map.selected().unwrap();
    assert_eq!((&*selected.title, &*selected.id), ("b", &*id("b2")));
    assert_eq!(selected.body, ["Why it is here."]);
}

#[test]
fn the_arrows_go_between_the_columns_and_along_the_path() {
    let mut session = flow();
    let mut view = selecting("root");
    let one = format!("{GROUP_ID_PREFIX}One");
    let two = format!("{GROUP_ID_PREFIX}Two");
    let moves = [
        (MapDirection::Right, &one),
        (MapDirection::Right, &id("a")),
        (MapDirection::Down, &id("side")),
        (MapDirection::Down, &id("b")),
        (MapDirection::Left, &one),
        (MapDirection::Down, &two),
        (MapDirection::Right, &id("c")),
        (MapDirection::Left, &two),
        (MapDirection::Left, &"root".to_owned()),
    ];
    for (direction, to) in moves {
        assert!(view.select_toward(&mut session, SIZES, direction));
        assert_eq!(view.selected.as_ref(), Some(to));
    }
    assert!(!view.select_toward(&mut session, SIZES, MapDirection::Down));
}

#[test]
fn a_minimap_has_only_the_steps() {
    let session = flow();
    let map = selecting(&id("side")).minimap(&session, SIZES, false);
    assert_eq!(titles(&map), ["a", "side", "b"]);
    assert!(map.joints.iter().all(|joint| joint.text.is_empty()));
}
