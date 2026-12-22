//! Tests of the map tab's layout and moves (decision 0031 amendment): group
//! boxes between the root and their nodes, collapsed groups, growing boxes,
//! moving by position and in the lesson order.

use super::super::{FlowNodeState, FlowOpenSpec, FlowStore, FlowTarget, FlowViewMode};
use super::*;
use crate::flow::{FlowEdgeState, FlowNodeKind, FlowSession};

const SIZES: MapSizes = MapSizes { textwidth: 40 };
/// A view large enough for every map here.
const BIG_VIEW: (usize, usize) = (200, 60);

fn node(id: &str, group: Option<&str>, body: &str) -> FlowNodeState {
    FlowNodeState {
        id: id.to_owned(),
        title: id.to_owned(),
        body: body.to_owned(),
        kind: FlowNodeKind::Explain,
        target: FlowTarget::None,
        actions: Vec::new(),
        group: group.map(str::to_owned),
        tags: Vec::new(),
    }
}

fn edge(from: &str, to: &str) -> FlowEdgeState {
    FlowEdgeState {
        from: from.to_owned(),
        to: to.to_owned(),
        label: None,
        tags: Vec::new(),
        style: crate::flow::FlowStyle::Default,
    }
}

/// A walkthrough as ruvi-harness sends it: a summary first, then nodes
/// with cohort labels, and an edge between two of them.
fn walkthrough() -> FlowSession {
    let mut store = FlowStore::new();
    store
        .open(
            "harness",
            FlowOpenSpec {
                title: Some("Walkthrough".to_owned()),
                nodes: vec![
                    node("summary", None, "Seven changes in three files."),
                    node("max_words", Some("Data"), "The new limit."),
                    node("count_words", Some("Core"), "Stops at the limit."),
                    node("is_blank", Some("Core"), "Uses count_words."),
                    node("answer", None, "Because blank text has no words."),
                ],
                edges: vec![edge("count_words", "is_blank"), edge("is_blank", "answer")],
                mode: FlowViewMode::Map,
                ..FlowOpenSpec::default()
            },
        )
        .unwrap();
    store.active().unwrap().clone()
}

fn group_id(label: &str) -> String {
    format!("{GROUP_ID_PREFIX}{label}")
}

/// Ruvi draws one box per group label in the column after the root, and
/// the group's nodes in the column after it, as in the approved stills.
#[test]
fn groups_sit_between_the_root_and_their_nodes() {
    let session = walkthrough();
    let map = MapView::default().layout(&session, SIZES);
    let x = |id: &str| map.find(id).unwrap().x;
    assert_eq!(x("summary"), 0);
    assert_eq!(x(&group_id("Data")), x(&group_id("Core")));
    assert!(x(&group_id("Core")) > x("summary"));
    assert!(x("count_words") > x(&group_id("Core")));
    assert_eq!(x("count_words"), x("is_blank"));
    assert!(map.find(&group_id("Data")).unwrap().y < map.find(&group_id("Core")).unwrap().y);
}

/// A node without a group (an answer) hangs from the source of its first
/// incoming edge; the edge between two nodes of a group is drawn over the
/// tree, not as a tree link.
#[test]
fn an_answer_hangs_from_its_question() {
    let session = walkthrough();
    let map = MapView::default().layout(&session, SIZES);
    assert!(map.find("answer").unwrap().x > map.find("is_blank").unwrap().x);
    let index = |id: &str| map.boxes.iter().position(|b| b.id == id).unwrap();
    let link = |from: &str, to: &str| {
        map.links
            .iter()
            .find(|l| l.from == index(from) && l.to == index(to))
            .map(|l| l.tree)
    };
    assert_eq!(link("is_blank", "answer"), Some(true));
    assert_eq!(link("count_words", "is_blank"), Some(false));
}

/// Furthest out, each group is one box that counts its nodes, and a node
/// hidden in it leaves the selection to it.
#[test]
fn zooming_out_collapses_each_group() {
    let mut session = walkthrough();
    let mut view = MapView::default();
    assert!(view.select(&mut session, "is_blank"));
    assert!(view.zoom_out(&session));
    let map = view.layout(&session, SIZES);
    assert!(map.find("is_blank").is_none());
    let core = map.find(&group_id("Core")).unwrap();
    assert_eq!(core.kind, MapBoxKind::Group { hidden: 2 });
    assert!(core.selected);
}

/// Framing the selected node grows it and its neighbors until their
/// explanation fits, wrapped at `textwidth`.
#[test]
fn framing_grows_the_selected_node() {
    let mut session = walkthrough();
    let mut view = MapView::default();
    let _ = view.select(&mut session, "count_words");
    view.frame(&session, SIZES, BIG_VIEW);
    assert_eq!(view.zoom, MapZoom::Part);
    let map = view.layout(&session, SIZES);
    let grown = map.find("count_words").unwrap();
    assert_eq!(grown.body, vec!["Stops at the limit.".to_owned()]);
    assert_eq!(grown.height, 2);
    assert!(grown.width <= SIZES.textwidth);
    assert!(
        map.find("max_words").unwrap().body.is_empty(),
        "not a neighbor"
    );
}

/// `l` moves away from the root and `h` back; `j` moves down the column.
#[test]
fn arrows_move_by_position() {
    let mut session = walkthrough();
    let mut view = MapView::default();
    assert!(view.select_toward(&mut session, SIZES, MapDirection::Right));
    let first = view.selected.clone().unwrap();
    assert!(first.starts_with(GROUP_ID_PREFIX));
    assert!(view.select_toward(&mut session, SIZES, MapDirection::Down));
    assert_ne!(view.selected.as_deref(), Some(first.as_str()));
    assert!(view.select_toward(&mut session, SIZES, MapDirection::Left));
    assert_eq!(view.selected.as_deref(), Some("summary"));
    assert!(!view.select_toward(&mut session, SIZES, MapDirection::Left));
}

/// `]n` follows the order the flow lists its nodes, makes each the flow's
/// active node, and opens the groups when a hidden node comes next.
#[test]
fn the_lesson_order_follows_the_flow() {
    let mut session = walkthrough();
    let mut view = MapView {
        zoom: MapZoom::Groups,
        ..MapView::default()
    };
    assert!(view.select_in_lesson(&mut session, true));
    assert_eq!(view.selected.as_deref(), Some("max_words"));
    assert_eq!(session.active_node, "max_words");
    assert_eq!(view.zoom, MapZoom::Titles);
    assert!(view.select_in_lesson(&mut session, false));
    assert_eq!(view.selected.as_deref(), Some("summary"));
    assert!(!view.select_in_lesson(&mut session, false));
}

/// The whole map shows titles only, and collapses the groups when the
/// titles do not fit the view.
#[test]
fn the_whole_map_falls_back_to_groups_when_it_does_not_fit() {
    let session = walkthrough();
    let mut view = MapView {
        zoom: MapZoom::Part,
        ..MapView::default()
    };
    view.whole(&session, SIZES, BIG_VIEW);
    assert_eq!(view.zoom, MapZoom::Titles);
    view.whole(&session, SIZES, (20, 3));
    assert_eq!(view.zoom, MapZoom::Groups);
}

/// A map smaller than the view sits centered; a larger one scrolls so the
/// selected box shows.
#[test]
fn the_view_centers_or_scrolls() {
    let mut session = walkthrough();
    let mut view = MapView::default();
    let map = view.layout(&session, SIZES);
    let placed = view.placement(&map, BIG_VIEW);
    assert_eq!(placed.pad_cols, (BIG_VIEW.0 - map.width) / 2);
    let _ = view.select(&mut session, "answer");
    let map = view.layout(&session, SIZES);
    view.keep_visible(&map, (10, 3));
    let placed = view.placement(&map, (10, 3));
    let answer = map.find("answer").unwrap();
    assert!(placed.to_view((answer.x, answer.y), (10, 3)).is_some());
}
