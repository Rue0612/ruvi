//! Tests of the map tab's layout and moves (decision 0031 amendment): group
//! boxes between the root and their nodes, collapsed groups, growing boxes,
//! moving by position and in the lesson order.

use super::super::{FlowNodeState, FlowOpenSpec, FlowStore, FlowTarget, FlowViewMode};
use super::*;
use crate::flow::{FlowCardState, FlowEdgeState, FlowNodeKind, FlowSession, FlowSpan};

#[path = "box_tests.rs"]
mod boxes;

const SIZES: MapSizes = MapSizes {
    textwidth: 40,
    view: (100, 30),
    line_detour: 30,
};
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
        card: None,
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
    assert_eq!(
        core.kind,
        MapBoxKind::Group {
            hidden: 2,
            tone: GroupTone::Plain
        }
    );
    assert!(core.selected);
}

/// Framing the selected node grows it, and only it, until its explanation
/// fits, wrapped at `textwidth`.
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
    let others = map.boxes.iter().filter(|b| !b.selected);
    assert!(others.map(|b| b.body.len()).all(|lines| lines == 0));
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
    assert!(view.select_in_lesson(&mut session, SIZES, true));
    assert_eq!(view.selected.as_deref(), Some("max_words"));
    assert_eq!(session.active_node, "max_words");
    assert_eq!(view.zoom, MapZoom::Part);
    assert!(view.select_in_lesson(&mut session, SIZES, false));
    assert_eq!(view.selected.as_deref(), Some("summary"));
    assert!(!view.select_in_lesson(&mut session, SIZES, false));
}

/// The whole map shows titles only, and collapses the groups when the
/// titles do not fit the view.
#[test]
fn the_whole_map_falls_back_to_groups_when_it_does_not_fit() {
    let mut session = walkthrough();
    let mut view = MapView {
        zoom: MapZoom::Part,
        ..MapView::default()
    };
    view.whole(&mut session, SIZES, BIG_VIEW);
    assert_eq!(view.zoom, MapZoom::Titles);
    view.whole(&mut session, SIZES, (20, 3));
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

/// `<CR>` on a group box opens the group's own map: the group as the root,
/// only its nodes under it, linked by their edges, and the first one
/// selected; going up comes back with the group selected.
#[test]
fn entering_a_group_shows_its_own_map_and_up_comes_back() {
    let mut session = walkthrough();
    let mut view = MapView::default();
    let core = format!("{GROUP_ID_PREFIX}Core");
    assert!(view.select(&mut session, &core));
    let map = view.layout(&session, SIZES);
    assert!(view.enter_group(&mut session, &map));
    let inside = view.layout(&session, SIZES);
    let ids: Vec<&str> = inside.boxes.iter().map(|b| b.id.as_str()).collect();
    assert_eq!(ids, [core.as_str(), "count_words", "is_blank"]);
    assert_eq!(inside.level.as_deref(), Some("Core"));
    assert_eq!(inside.selected().unwrap().id, "count_words");
    let parent_of = |id: &str| {
        let to = inside.boxes.iter().position(|b| b.id == id).unwrap();
        let link = inside.links.iter().find(|l| l.tree && l.to == to).unwrap();
        inside.boxes[link.from].id.clone()
    };
    assert_eq!(
        parent_of("is_blank"),
        "count_words",
        "edges inside the group"
    );
    assert!(!view.enter_group(&mut session, &inside), "already inside");

    assert!(view.leave_group(&mut session));
    let back = view.layout(&session, SIZES);
    assert_eq!(back.level, None);
    assert_eq!(back.selected().unwrap().id, core);
    assert!(!view.leave_group(&mut session));
}

/// The lesson order goes on past a group's own map: the node after the
/// group's last one is on the whole map.
#[test]
fn the_lesson_order_leaves_a_group_after_its_last_node() {
    let mut session = walkthrough();
    let mut view = MapView::default();
    assert!(view.select(&mut session, &format!("{GROUP_ID_PREFIX}Core")));
    let map = view.layout(&session, SIZES);
    assert!(view.enter_group(&mut session, &map));
    assert!(view.select_in_lesson(&mut session, SIZES, true));
    assert_eq!(view.level.as_deref(), Some("Core"));
    assert!(view.select_in_lesson(&mut session, SIZES, true));
    assert_eq!(view.level, None);
    assert_eq!(
        view.layout(&session, SIZES).selected().unwrap().id,
        "answer"
    );
}

/// A group the plugin no longer sends shows the whole map again.
#[test]
fn a_group_that_is_gone_shows_the_whole_map() {
    let mut session = walkthrough();
    let view = MapView {
        level: Some("Gone".to_owned()),
        ..MapView::default()
    };
    assert_eq!(view.layout(&session, SIZES).level, None);
    session.nodes.truncate(1);
    assert_eq!(view.layout(&session, SIZES).boxes.len(), 1);
}

/// A group box counts its nodes that are not a risk, named by the plugin,
/// and takes its color from them: a risk among them turns it red even when
/// the plugin names nothing to count.
#[test]
fn a_group_counts_and_colors_itself_from_its_nodes() {
    use crate::flow::{FlowGroupState, FlowUpdateSpec};

    let proof = |id: &str, kind: FlowNodeKind| FlowNodeState {
        kind,
        ..node(id, Some("Tests"), "")
    };
    let mut store = FlowStore::new();
    let id = store
        .open(
            "harness",
            FlowOpenSpec {
                nodes: vec![
                    node("summary", None, ""),
                    proof("a", FlowNodeKind::Tip),
                    proof("b", FlowNodeKind::Tip),
                    proof("c", FlowNodeKind::Risk),
                ],
                groups: vec![FlowGroupState {
                    label: "Tests".to_owned(),
                    count_label: "Red→Green".to_owned(),
                }],
                ..FlowOpenSpec::default()
            },
        )
        .unwrap();
    let group = |store: &FlowStore| {
        let map = MapView::default().layout(store.active().unwrap(), SIZES);
        let b = map
            .find(&format!("{GROUP_ID_PREFIX}Tests"))
            .unwrap()
            .clone();
        (b.title, b.kind)
    };
    let (title, kind) = group(&store);
    assert_eq!(title, "Tests · 2/3 Red→Green");
    assert!(matches!(
        kind,
        MapBoxKind::Group {
            tone: GroupTone::Risk,
            ..
        }
    ));

    let fixed = FlowUpdateSpec {
        upsert_nodes: vec![proof("c", FlowNodeKind::Tip)],
        ..FlowUpdateSpec::default()
    };
    store.update("harness", id, fixed).unwrap();
    let (title, kind) = group(&store);
    assert_eq!(title, "Tests · 3/3 Red→Green");
    assert!(matches!(
        kind,
        MapBoxKind::Group {
            tone: GroupTone::Ok,
            ..
        }
    ));

    let unnamed = FlowUpdateSpec {
        groups: Some(Vec::new()),
        upsert_nodes: vec![proof("c", FlowNodeKind::Risk)],
        ..FlowUpdateSpec::default()
    };
    store.update("harness", id, unnamed).unwrap();
    let (title, kind) = group(&store);
    assert_eq!(title, "Tests");
    assert!(matches!(
        kind,
        MapBoxKind::Group {
            tone: GroupTone::Risk,
            ..
        }
    ));
}

/// The same group named twice is refused.
#[test]
fn a_group_named_twice_is_refused() {
    use crate::flow::FlowGroupState;

    let named = || FlowGroupState {
        label: "Tests".to_owned(),
        count_label: "ok".to_owned(),
    };
    let mut store = FlowStore::new();
    let spec = FlowOpenSpec {
        nodes: vec![node("summary", None, "")],
        groups: vec![named(), named()],
        ..FlowOpenSpec::default()
    };
    assert!(store.open("harness", spec).is_err());
}

/// A minimap shows titles only, cut short, keeps the selection, and shows
/// the current level's map or, asked for, the whole map.
#[test]
fn a_minimap_cuts_titles_and_shows_the_level_or_the_whole_map() {
    let mut session = walkthrough();
    session.nodes[2].title = "count_words_up_to_the_limit".to_owned();
    let mut view = MapView::default();
    assert!(view.select(&mut session, &group_id("Core")));
    let map = view.layout(&session, SIZES);
    assert!(view.enter_group(&mut session, &map));

    let level = view.minimap(&session, SIZES, false);
    let ids: Vec<&str> = level.boxes.iter().map(|b| b.id.as_str()).collect();
    assert_eq!(ids, [group_id("Core").as_str(), "count_words", "is_blank"]);
    assert_eq!(level.selected().unwrap().id, "count_words");
    let cut = &level.selected().unwrap().title;
    assert!(cut.ends_with('…'), "{cut}");
    assert!(cut.chars().count() <= 12, "{cut}");
    assert!(level.boxes.iter().all(|b| b.height == 1), "titles only");

    let whole = view.minimap(&session, SIZES, true);
    assert_eq!(whole.level, None);
    assert!(whole.boxes.iter().any(|b| b.id == "summary"));
    assert_eq!(whole.selected().unwrap().id, "count_words");
    assert_eq!(view.level.as_deref(), Some("Core"), "the view stays put");
    let full = view.layout(&session, SIZES);
    assert!(full.width > level.width, "a minimap is narrower");
}

/// A minimap larger than its corner keeps the selected box in view.
#[test]
fn a_minimap_scrolls_to_the_selected_box() {
    let mut session = walkthrough();
    let mut view = MapView::default();
    assert!(view.select(&mut session, "answer"));
    let mini = view.minimap(&session, SIZES, true);
    let corner = (10, 2);
    let placement = MapView::minimap_placement(&mini, corner);
    let b = mini.selected().unwrap();
    let (x, y) = (b.x + b.width / 2, b.middle_row());
    assert!(placement.to_view((x, y), corner).is_some());
}
