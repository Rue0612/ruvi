//! Tests of the map of a flow with paths (decision 0093).

use super::*;
use crate::flow::map::path_steps::JOINT_INSET;
use crate::flow::map::{MapJoint, MapMark};
use crate::flow::{
    FlowJoint, FlowMark, FlowNodeKind, FlowNodeState, FlowOpenSpec, FlowStep, FlowStore,
    HOST_NODE_PREFIX, JointMark,
};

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

fn line(mark: JointMark, text: &str) -> FlowJoint {
    FlowJoint {
        mark,
        text: text.to_owned(),
    }
}

fn words(text: &str) -> FlowSpan {
    FlowSpan {
        text: text.to_owned(),
        ..FlowSpan::default()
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
            ..step("side", &["side"], vec![line(JointMark::Fork, "if off")])
        },
        step("b", &["b", "b2"], vec![line(JointMark::Next, "calls b")]),
    ];
    let path = |label: &str, steps, end| FlowPath {
        label: label.to_owned(),
        is_start: label == "One",
        style: FlowStyle::Default,
        steps,
        end,
    };
    let paths = vec![
        path("One", one, Vec::new()),
        path(
            "Two",
            vec![step("c", &["c"], Vec::new())],
            vec![line(JointMark::Next, "then b")],
        ),
    ];
    let paths = FlowPaths {
        paths,
        over: (words("into main"), words("nothing runs")),
    };
    assert!(session.set_host_paths(nodes.to_vec(), Some(paths)));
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

fn one() -> String {
    format!("{GROUP_ID_PREFIX}One")
}

/// The boxes of the map, without the words that have none.
fn boxes(map: &MapLayout) -> Vec<&str> {
    let boxes = map.boxes.iter().filter(|b| !b.is_label);
    boxes.map(|b| b.title.as_str()).collect()
}

fn headings(map: &MapLayout) -> Vec<&str> {
    let words = map.boxes.iter().filter(|b| b.is_label);
    words.map(|b| b.title.as_str()).collect()
}

#[test]
fn the_steps_of_the_selected_path_show() {
    let session = flow();
    let map = selecting(&one()).layout(&session, SIZES);
    assert_eq!(boxes(&map), ["One", "Two", "root", "a", "side", "b"]);
    let over = ["into main", "nothing runs"];
    assert_eq!(headings(&map), [&[WHEN, OTHERS, THEN][..], &over].concat());
    let map = selecting(&id("c")).layout(&session, SIZES);
    assert_eq!(boxes(&map), ["One", "Two", "root", "c"]);
    assert!(headings(&map).contains(&CHANGES));
    assert_eq!(map.selected().unwrap().title, "c");
    assert_eq!(map.joints[0].text, "then b");
    let far = MapView {
        zoom: MapZoom::Groups,
        ..selecting(&one())
    };
    let far = far.layout(&session, SIZES);
    assert_eq!(boxes(&far), ["One", "Two", "root"]);
}

/// What it is about is a row like the others, and its text is on the right.
#[test]
fn what_the_flow_is_about_has_the_place_of_the_steps() {
    let map = selecting("root").layout(&flow(), SIZES);
    assert_eq!(boxes(&map), ["One", "Two", "root"]);
    let text = map.boxes.iter().find(|b| !b.body.is_empty()).unwrap();
    assert!(text.is_label && text.x > map.selected().unwrap().x);
    assert_eq!(text.body, ["What it is about."]);
}

/// Everything fits in the view, and nothing moves between two paths.
#[test]
fn the_columns_fill_the_view_and_stay() {
    let session = flow();
    let (one, two) = (one(), id("c"));
    let maps = [&*one, &two, "root"].map(|name| selecting(name).layout(&session, SIZES));
    for map in &maps {
        assert_eq!((map.width, map.height), SIZES.view);
        let list: Vec<_> = map.boxes.iter().filter(|b| b.x == 0).collect();
        let first: Vec<_> = maps[0].boxes.iter().filter(|b| b.x == 0).collect();
        assert!(
            list.iter()
                .zip(first)
                .all(|(a, b)| (a.y, a.width) == (b.y, b.width))
        );
    }
}

/// The branch is one level in, and the main way goes on beside it.
#[test]
fn a_branch_is_beside_the_way() {
    let session = flow();
    let map = selecting(&one()).layout(&session, SIZES);
    let at = |title: &str| map.boxes.iter().find(|b| b.title == title).unwrap();
    let (a, side, b) = (at("a"), at("side"), at("b"));
    assert_eq!((a.x, a.y + 1), (b.x, side.y));
    assert!(side.x > a.x && side.y < b.y);
    let marks: Vec<_> = map.joints.iter().map(|j| (j.mark, j.y, &*j.text)).collect();
    let expected = [
        (MapMark::Path(JointMark::Fork), side.y, "if off ──▸"),
        (MapMark::Path(JointMark::Next), b.y - 1, "calls b"),
    ];
    assert_eq!(marks, expected);
    // No line is over a box.
    for joint in &map.joints {
        assert_eq!(map.hit_test(joint.x, joint.y), None);
    }
}

/// Without room beside its line, the box of a branch is under it.
#[test]
fn a_narrow_branch_is_under_its_line() {
    let sizes = MapSizes {
        view: (60, 26),
        ..SIZES
    };
    let map = selecting(&one()).layout(&flow(), sizes);
    let side = map.boxes.iter().find(|b| b.title == "side").unwrap();
    let at = |joint: &MapJoint| (joint.mark, joint.y);
    let fork = (MapMark::Path(JointMark::Fork), side.y - 1);
    let marks: Vec<_> = map.joints.iter().take(2).map(at).collect();
    assert_eq!(marks, [fork, (MapMark::Way, side.y)]);
    assert!(side.x > map.joints[0].x + JOINT_INSET);
}

/// Nothing goes on after the last branch.
#[test]
fn a_branch_at_the_end_has_no_line_beside_it() {
    let mut session = flow();
    let mut paths = session.paths.clone().unwrap();
    paths.paths[0].steps.truncate(2);
    let nodes = session.nodes[1..].to_vec();
    assert!(session.set_host_paths(nodes, Some(paths)));
    let map = selecting(&one()).layout(&session, SIZES);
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
    assert_eq!(selected.body, ["   Why it is here."]);
}

#[test]
fn the_arrows_go_between_the_columns_and_along_the_path() {
    let mut session = flow();
    let one = one();
    let mut view = selecting(&one);
    let two = format!("{GROUP_ID_PREFIX}Two");
    let moves = [
        (MapDirection::Right, &id("a")),
        (MapDirection::Down, &id("side")),
        (MapDirection::Down, &id("b")),
        (MapDirection::Left, &one),
        (MapDirection::Down, &two),
        (MapDirection::Right, &id("c")),
        (MapDirection::Left, &two),
        (MapDirection::Down, &"root".to_owned()),
        (MapDirection::Up, &two),
        (MapDirection::Down, &"root".to_owned()),
    ];
    for (direction, to) in moves {
        assert!(view.select_toward(&mut session, SIZES, direction));
        assert_eq!(view.selected.as_ref(), Some(to));
    }
    assert!(view.select_toward(&mut session, SIZES, MapDirection::Down));
    assert_eq!(view.selected.as_ref(), Some(&one), "around to the first");
}

#[test]
fn a_minimap_has_only_the_steps() {
    let session = flow();
    let map = selecting(&id("side")).minimap(&session, SIZES, false);
    assert_eq!(titles(&map), ["a", "side", "b"]);
    assert!(map.joints.iter().all(|joint| joint.text.is_empty()));
}

/// A step is done only when all its places are, and one that can run is
/// never out of sight.
#[test]
fn a_step_has_the_mark_of_all_its_places() {
    let mut session = flow();
    let mut mark_of_b = |marks: &[(&str, FlowMark)]| {
        let marks = marks.iter().map(|(name, mark)| (id(name), *mark));
        let _ = session.set_marks(marks.collect());
        let view = MapView {
            selected: Some(id("a")),
            zoom: MapZoom::Part,
            ..MapView::default()
        };
        let map = view.layout(&session, SIZES);
        map.find(&id("b")).unwrap().mark.as_ref().map(|m| m.mark)
    };
    let (good, bad) = (FlowMark::LooksGood, FlowMark::NeedsChange);
    assert_eq!(mark_of_b(&[("b", good)]), None);
    assert_eq!(mark_of_b(&[("b", good), ("b2", good)]), Some(good));
    assert_eq!(mark_of_b(&[("b2", bad)]), Some(bad));
    let can_run = FlowMark::CanRun;
    assert_eq!(mark_of_b(&[("b", bad), ("b2", can_run)]), Some(can_run));
}

/// That a file can run has its words in any view, and an answer at least its
/// sign. Neither covers the title.
#[test]
fn a_mark_is_at_the_end_of_its_row() {
    let mut session = flow();
    let mut paths = session.paths.clone().unwrap();
    paths.paths[0].steps[0].title = "A title of some length".to_owned();
    paths.paths[0].steps[0].note = vec![words("no test")];
    let nodes = session.nodes[1..].to_vec();
    let _ = session.set_host_paths(nodes, Some(paths));
    for (mark, wide, narrow) in [
        (FlowMark::CanRun, " ▲ can run ", " ▲ can run "),
        (FlowMark::NeedsChange, " ✗ needs a change ", " ✗ "),
    ] {
        let _ = session.set_marks([(id("a"), mark)].into());
        for (cells, text) in [(100, wide), (40, narrow)] {
            let sizes = MapSizes {
                view: (cells, 26),
                ..SIZES
            };
            let map = selecting(&one()).layout(&session, sizes);
            let b = map.find(&id("a")).unwrap();
            let shown = b.mark.as_ref().unwrap();
            assert_eq!(shown.text, text);
            assert!(width(&b.title) + width("no test") + shown.cells() < b.width);
        }
    }
}

/// The row of a path counts its answers, and shows that a step can run.
#[test]
fn a_path_counts_its_answers() {
    let mut session = flow();
    let end = |session: &FlowSession| {
        let map = selecting(&one()).layout(session, SIZES);
        let end = map.find(&one()).unwrap().row_end.clone().unwrap();
        end.iter().map(|span| &*span.text).collect::<String>()
    };
    assert_eq!(end(&session), "0 of 3 ▸");
    let _ = session.set_marks([(id("a"), FlowMark::LooksGood)].into());
    assert_eq!(end(&session), "1 of 3 ▸");
    let _ = session.set_marks([(id("b2"), FlowMark::CanRun)].into());
    assert_eq!(end(&session), "▲ 0 of 3 ▸");
}
