use super::*;
use crate::flow::{
    FlowActionState, FlowError, FlowNodeKind, FlowNodeState, FlowOpenSpec, FlowSession, FlowSpan,
    FlowStore, FlowTarget,
};

/// The cards' part of a 100x27 terminal.
const SIZES: MapSizes = sizes(100, 22);

const fn sizes(cols: usize, rows: usize) -> MapSizes {
    MapSizes {
        textwidth: 80,
        view: (cols, rows),
        line_detour: 30,
    }
}

fn node(id: &str, border: FlowBorder, map: &str, under: &str) -> FlowNodeState {
    let named = |name: &str| (!name.is_empty()).then(|| name.to_owned());
    let lines = match border {
        FlowBorder::None => vec![vec![FlowSpan::default()], vec![FlowSpan::default()]],
        _ => Vec::new(),
    };
    FlowNodeState {
        id: id.to_owned(),
        title: format!("title of {id}"),
        body: String::new(),
        kind: FlowNodeKind::Explain,
        target: FlowTarget::None,
        actions: Vec::new(),
        group: None,
        tags: Vec::new(),
        card: Some(FlowCardState {
            border,
            map: named(map),
            under: named(under),
            lines,
            ..FlowCardState::default()
        }),
    }
}

fn with_action(mut node: FlowNodeState) -> FlowNodeState {
    node.actions = vec![FlowActionState {
        id: "talk".to_owned(),
        label: "talk about it".to_owned(),
        key: None,
        input: false,
        placeholder: None,
        section: None,
    }];
    node
}

fn agent(id: &str, under: &str) -> FlowNodeState {
    node(id, FlowBorder::None, "team", under)
}

fn goal(id: &str) -> FlowNodeState {
    with_action(node(id, FlowBorder::Heading, "team", ""))
}

fn open(nodes: Vec<FlowNodeState>) -> Result<FlowSession, FlowError> {
    let mut store = FlowStore::new();
    let spec = FlowOpenSpec {
        nodes,
        layout: FlowLayout::Around,
        ..FlowOpenSpec::default()
    };
    let id = store.open("p", spec)?;
    Ok(store.get(id).unwrap().clone())
}

/// A project with a team: two goals with agents, and one agent without a
/// goal. The agents aren't in the order of their goals.
fn team() -> (FlowSession, MapView) {
    let mut project = node("project", FlowBorder::Folder, "", "");
    project.card.as_mut().unwrap().opens = Some("team".to_owned());
    let session = open(vec![
        project,
        node("folder", FlowBorder::OpenFolder, "team", ""),
        goal("save"),
        goal("undo"),
        node("none", FlowBorder::Heading, "team", ""),
        agent("a", "save"),
        agent("free", "none"),
        agent("c", "undo"),
        agent("b", "save"),
    ])
    .unwrap();
    let view = MapView {
        level: Some("team".to_owned()),
        ..MapView::default()
    };
    (session, view)
}

fn ids(map: &MapLayout) -> Vec<&str> {
    map.boxes.iter().map(|b| b.id.as_str()).collect()
}

fn at(map: &MapLayout, id: &str) -> (usize, usize) {
    let b = map.find(id).unwrap();
    (b.x, b.y)
}

fn selected(session: &FlowSession, view: &MapView) -> Option<String> {
    let map = view.layout(session, SIZES);
    map.selected().map(|b| b.id.clone())
}

/// Goes `ways` one after the other, and says where each ends.
fn walk(session: &mut FlowSession, view: &mut MapView, ways: &[MapDirection]) -> Vec<String> {
    let mut steps = ways.iter().map(|way| {
        let _ = view.select_toward(session, SIZES, *way);
        selected(session, view).unwrap()
    });
    steps.by_ref().collect()
}

#[test]
fn a_folder_fills_the_view_with_its_cards_in_rows() {
    let agents = ["a", "b", "c", "d"].map(|id| node(id, FlowBorder::None, "", ""));
    let mut nodes = vec![node("project", FlowBorder::OpenFolder, "", "")];
    nodes.extend(agents);
    let session = open(nodes).unwrap();
    let map = MapView::default().layout(&session, SIZES);
    assert_eq!((map.width, map.height), SIZES.view);
    let folder = map.open_folder().unwrap();
    assert_eq!((folder.x, folder.y), (1, 1));
    assert_eq!((folder.width, folder.height), (98, 20));
    assert_eq!(ids(&map), ["a", "b", "c", "d"]);
    let places = ["a", "b", "c", "d"].map(|id| at(&map, id));
    assert_eq!(places, [(3, 3), (35, 3), (67, 3), (3, 8)]);
    assert_eq!(map.links.len(), 0);
    assert_eq!(selected(&session, &MapView::default()).unwrap(), "a");
}

#[test]
fn each_heading_has_its_cards_under_it() {
    let (session, view) = team();
    let map = view.layout(&session, SIZES);
    let order = ["save", "a", "b", "undo", "c", "none", "free"];
    assert_eq!(ids(&map), order);
    // The bar of a heading is beside its cards.
    let places = order.map(|id| at(&map, id));
    let rows = [(2, 3), (3, 4), (35, 4), (2, 8), (3, 9), (2, 13), (3, 14)];
    assert_eq!(places, rows);
    assert_eq!(map.find("save").unwrap().width, 96);
    assert_eq!(map.trail, ["title of folder"]);
}

#[test]
fn a_card_under_no_known_heading_comes_first() {
    let (mut session, view) = team();
    session.nodes.push(agent("lost", "gone"));
    // A card is no heading.
    session.nodes.push(agent("odd", "a"));
    let map = view.layout(&session, SIZES);
    assert_eq!(ids(&map)[..3], ["lost", "odd", "save"]);
}

#[test]
fn cards_beside_each_other_keep_room_for_their_first_row() {
    let counts = [30, 44, 60, 80, 100, 110, 120, 200].map(|cols| {
        let (count, width) = columns(cols - 6);
        assert!(count == 1 || width >= CARD_WIDTH, "{width} of {cols}");
        assert!(count * (width + COLUMN_GAP) - COLUMN_GAP <= cols - 6);
        count
    });
    assert_eq!(counts, [1, 1, 1, 2, 3, 3, 3, 6]);
    assert_eq!(columns(94), (3, 30));
}

#[test]
fn the_keys_go_along_a_row_and_from_line_to_line() {
    use MapDirection::{Down, Left, Right, Up};
    let (mut session, mut view) = team();
    let _ = view.select(&mut session, "a");
    let ways = [Right, Right, Up, Down, Down, Down, Down, Down, Left];
    assert_eq!(
        walk(&mut session, &mut view, &ways),
        // Not past the end of a row, and over `none`, which has no actions.
        ["b", "b", "save", "a", "undo", "c", "free", "free", "free"]
    );
    let ups = walk(&mut session, &mut view, &[Up, Up, Up, Up, Up]);
    assert_eq!(ups, ["c", "undo", "a", "save", "save"]);
}

#[test]
fn next_and_previous_follow_the_screen_and_not_the_order_sent() {
    let (mut session, mut view) = team();
    let _ = view.select(&mut session, "a");
    let mut seen = Vec::new();
    while view.select_in_lesson(&mut session, SIZES, true) {
        seen.push(selected(&session, &view).unwrap());
    }
    assert_eq!(seen, ["b", "undo", "c", "free"]);
}

#[test]
fn a_folder_with_actions_is_over_its_first_card() {
    let mut nodes = vec![with_action(node("project", FlowBorder::OpenFolder, "", ""))];
    let empty = open(nodes.clone()).unwrap();
    let map = MapView::default().layout(&empty, SIZES);
    assert_eq!(map.selected().unwrap().id, "project");
    nodes.push(node("a", FlowBorder::None, "", ""));
    let mut session = open(nodes).unwrap();
    let mut view = MapView::default();
    let _ = view.select(&mut session, "a");
    let ways = [MapDirection::Up, MapDirection::Up, MapDirection::Down];
    assert_eq!(
        walk(&mut session, &mut view, &ways),
        ["project", "project", "a"]
    );
    // Only its first row is the folder: the user drags the rest.
    let map = view.layout(&session, SIZES);
    assert_eq!(map.hit_test(50, 1), Some("project"));
    assert_eq!(map.hit_test(50, 10), None);
    assert_eq!(map.hit_test(5, 4), Some("a"));
}

#[test]
fn what_the_cursor_skips_takes_no_click_and_gives_way_to_what_is_after_it() {
    let (mut session, mut view) = team();
    let map = view.layout(&session, SIZES);
    assert_eq!(map.hit_test(5, 13), None);
    assert_eq!(map.hit_test(5, 1), None);
    assert_eq!(map.hit_test(90, 3), Some("save"));
    let _ = view.select(&mut session, "none");
    assert_eq!(selected(&session, &view).unwrap(), "free");
    // One that waits is there to be answered.
    session.nodes[4].card.as_mut().unwrap().waits = true;
    session.bump_revision();
    assert_eq!(selected(&session, &view).unwrap(), "none");
}

#[test]
fn entering_starts_on_what_waits_and_going_out_on_the_card_that_opened_it() {
    let (mut session, _) = team();
    let enter = |session: &mut FlowSession| {
        let mut view = MapView::default();
        let map = view.layout(session, SIZES);
        assert!(map.open_folder().is_none());
        assert!(view.enter_group(session, &map));
        view
    };
    let mut view = enter(&mut session);
    assert_eq!(selected(&session, &view).unwrap(), "a");
    assert!(view.leave_group(&mut session));
    assert_eq!(selected(&session, &view).unwrap(), "project");
    session.nodes[7].card.as_mut().unwrap().waits = true;
    let view = enter(&mut session);
    assert_eq!(selected(&session, &view).unwrap(), "c");
}

#[test]
fn a_low_view_keeps_the_card_with_its_heading_and_an_empty_row() {
    let (mut session, mut view) = team();
    let low = sizes(100, 9);
    let _ = view.select(&mut session, "a");
    let mut tops = Vec::new();
    for id in ["b", "c", "free", "c", "a"] {
        let _ = view.select(&mut session, id);
        let map = view.layout(&session, low);
        assert_eq!(map.height, 19);
        view.center_selected(&map, low.view);
        tops.push(view.placement(&map, low.view).scroll_y);
    }
    // `undo` is on row 8 and its card ends at 12; the folder's tab is back
    // with the first cards.
    assert_eq!(tops, [0, 4, 9, 7, 0]);
}

#[test]
fn a_folder_is_not_seen_from_afar() {
    let (session, mut view) = team();
    assert!(!view.zoom_out(&session));
    let mut outer = MapView::default();
    assert!(outer.zoom_out(&session));
}

#[test]
fn on_another_map_a_heading_is_a_card() {
    let session = open(vec![
        node("a", FlowBorder::Heading, "", ""),
        node("folder", FlowBorder::OpenFolder, "team", ""),
        node("second", FlowBorder::OpenFolder, "team", ""),
    ])
    .unwrap();
    let view = MapView::default();
    let map = view.layout(&session, SIZES);
    let border = |map: &MapLayout, id: &str| map.find(id).unwrap().card.as_ref().unwrap().border;
    assert_eq!(border(&map, "a"), FlowBorder::None);
    assert!(map.open_folder().is_none());
    let view = MapView {
        level: Some("team".to_owned()),
        ..view
    };
    let map = view.layout(&session, SIZES);
    assert_eq!(map.open_folder().unwrap().id, "folder");
    assert_eq!(border(&map, "second"), FlowBorder::None);
    assert_eq!(map.selected().unwrap().id, "second");
}

/// [`team`] on its board, with only its goals there. Each goal opens the
/// folder it stands in.
fn goals_on_a_board() -> (FlowSession, MapView) {
    let (mut session, view) = team();
    for id in ["save", "undo"] {
        let at = session.node_index(id).unwrap();
        session.nodes[at].group = Some("Working".to_owned());
        session.nodes[at].card.as_mut().unwrap().opens = Some("team".to_owned());
    }
    session.columns = vec![crate::flow::FlowColumnState {
        label: "Working".to_owned(),
        style: FlowStyle::Info,
    }];
    session.layout = FlowLayout::Columns;
    (session, view)
}

#[test]
fn a_goal_on_a_board_goes_to_the_cards_under_it() {
    for level in [None, Some("team".to_owned())] {
        let (mut session, _) = goals_on_a_board();
        let mut view = MapView {
            level,
            ..MapView::default()
        };
        assert!(view.select(&mut session, "undo"));
        let map = view.layout(&session, SIZES);
        assert!(map.goes_in(&session));
        assert!(view.enter_group(&mut session, &map));
        assert_eq!(session.layout, FlowLayout::Around);
        assert_eq!(selected(&session, &view).unwrap(), "c");
        // The team holds its agents, and not a goal that is there too.
        assert!(view.leave_group(&mut session));
        assert_eq!(selected(&session, &view).unwrap(), "project");
    }
}

#[test]
fn a_goal_goes_to_the_card_under_it_that_waits() {
    let (mut session, mut view) = goals_on_a_board();
    let at = session.node_index("b").unwrap();
    session.nodes[at].card.as_mut().unwrap().waits = true;
    let _ = view.select(&mut session, "save");
    let map = view.layout(&session, SIZES);
    assert!(view.enter_group(&mut session, &map));
    assert_eq!(selected(&session, &view).unwrap(), "b");
}

#[test]
fn in_its_folder_a_goal_has_nothing_to_enter() {
    let (mut session, mut view) = goals_on_a_board();
    session.layout = FlowLayout::Around;
    let _ = view.select(&mut session, "undo");
    let map = view.layout(&session, SIZES);
    assert!(!map.goes_in(&session));
    assert!(!view.enter_group(&mut session, &map));
    assert_eq!(selected(&session, &view).unwrap(), "undo");
}

#[test]
fn on_the_board_the_goal_stands_for_an_agent_that_is_not_there() {
    let (mut session, mut view) = goals_on_a_board();
    session.layout = FlowLayout::Around;
    let _ = view.select(&mut session, "c");
    assert!(view.show_as(&mut session, FlowLayout::Columns, SIZES, SIZES.view));
    assert_eq!(selected(&session, &view).unwrap(), "undo");
}
