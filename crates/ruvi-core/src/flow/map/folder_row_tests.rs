use super::super::super::{FlowError, FlowNodeState, FlowOpenSpec, FlowSpan, FlowStore};
use super::super::super::{FlowNodeKind, FlowTarget, FlowUpdateSpec};
use super::super::MapDirection::{Down, Left, Right, Up};
use super::*;
use crate::flow::FlowCardState;

/// The cards' part of a 100x27 terminal.
const SIZES: MapSizes = sizes(100, 22);

const fn sizes(cols: usize, rows: usize) -> MapSizes {
    MapSizes {
        textwidth: 80,
        view: (cols, rows),
        line_detour: 30,
    }
}

fn node(id: &str, border: FlowBorder, map: &str, lines: usize) -> FlowNodeState {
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
            map: (!map.is_empty()).then(|| map.to_owned()),
            lines: vec![vec![FlowSpan::default()]; lines],
            ..FlowCardState::default()
        }),
    }
}

fn spec(projects: &[&str]) -> FlowOpenSpec {
    let mut nodes = Vec::new();
    for (at, id) in projects.iter().enumerate() {
        // The first one is the outer map.
        let map = if at == 0 { "" } else { id };
        nodes.push(node(id, FlowBorder::OpenFolder, map, 2));
        nodes.push(node(&format!("{id}.a"), FlowBorder::None, map, 2));
        nodes.push(node(&format!("{id}.b"), FlowBorder::None, map, 2));
    }
    FlowOpenSpec {
        nodes,
        layout: FlowLayout::Around,
        map_folders: projects.iter().map(|id| (*id).to_owned()).collect(),
        ..FlowOpenSpec::default()
    }
}

fn open(spec: FlowOpenSpec) -> Result<FlowSession, FlowError> {
    let mut store = FlowStore::new();
    let id = store.open("p", spec)?;
    Ok(store.get(id).unwrap().clone())
}

/// Three projects. The second one has a team, a folder of its own.
fn projects() -> (FlowSession, MapView) {
    let mut spec = spec(&["one", "two", "three"]);
    let mut team = node("two.team", FlowBorder::Folder, "two", 2);
    team.card.as_mut().unwrap().opens = Some("team".to_owned());
    spec.nodes.extend([
        team,
        node("team", FlowBorder::OpenFolder, "team", 0),
        node("deep", FlowBorder::None, "team", 2),
    ]);
    (open(spec).unwrap(), MapView::default())
}

fn side() -> MapView {
    MapView {
        folders: MapFoldersLayout::Side,
        ..MapView::default()
    }
}

fn selected(session: &FlowSession, view: &MapView) -> String {
    let map = view.layout(session, SIZES);
    map.selected().unwrap().id.clone()
}

fn walk(session: &mut FlowSession, view: &mut MapView, ways: &[MapDirection]) -> Vec<String> {
    let mut seen = Vec::new();
    for way in ways {
        let _ = view.select_toward(session, SIZES, *way);
        seen.push(selected(session, view));
    }
    seen
}

/// Where the folders on screen are: `(id, x, y, width, height)`.
fn places(map: &MapLayout) -> Vec<(&str, usize, usize, usize, usize)> {
    let boxes = map.folders.boxes.iter();
    boxes
        .map(|b| (b.id.as_str(), b.x, b.y, b.width, b.height))
        .collect()
}

#[test]
fn one_folder_alone_has_nothing_around_it() {
    let session = open(spec(&["one"])).unwrap();
    let map = MapView::default().layout(&session, SIZES);
    assert_eq!(places(&map), []);
    assert_eq!(map.open_folder().unwrap().y, 1);
}

#[test]
fn the_folders_are_tabs_over_the_open_one() {
    let (session, view) = projects();
    let map = view.layout(&session, SIZES);
    assert_eq!(map.folders.place, FoldersPlace::Tabs);
    assert_eq!(
        places(&map),
        [
            ("one", 1, 1, 26, 2),
            ("two", 29, 1, 26, 2),
            ("three", 57, 1, 26, 2)
        ]
    );
    assert_eq!(map.folders.open().unwrap().id, "one");
    // Its own first row is under the second one of the tabs.
    let folder = map.open_folder().unwrap();
    assert_eq!((folder.x, folder.y, folder.width), (1, 2, 98));
    assert_eq!((map.width, map.height), SIZES.view);
    assert_eq!(map.folders.rows(), 4);
    assert_eq!(map.find("one.a").unwrap().y, 4);
}

#[test]
fn the_closed_folders_stand_beside_the_open_one() {
    let (mut session, _) = projects();
    let mut view = side();
    let map = view.layout(&session, SIZES);
    assert_eq!(map.folders.place, FoldersPlace::Side);
    assert_eq!(map.folders.rows(), 0);
    assert!(map.folders.open().is_none());
    assert_eq!(
        places(&map),
        [("two", 73, 1, 26, 4), ("three", 73, 6, 26, 4)]
    );
    let folder = map.open_folder().unwrap();
    assert_eq!((folder.x, folder.y, folder.width), (1, 1, 70));
    // The first folder goes to the left of the others.
    assert!(view.select(&mut session, "two"));
    let map = view.layout(&session, SIZES);
    assert_eq!(places(&map), [("one", 1, 1, 26, 4), ("three", 1, 6, 26, 4)]);
    let folder = map.open_folder().unwrap();
    assert_eq!((folder.x, folder.width), (29, 70));
    assert_eq!(map.width, 100);
    let ends = map.boxes.iter().map(|b| b.x + b.width);
    assert!(ends.max().unwrap() <= 97);
    assert!(map.boxes.iter().all(|b| b.x >= 31));
}

#[test]
fn a_narrow_view_has_tabs_and_not_a_column() {
    let (session, _) = projects();
    let place = |cols| side().layout(&session, sizes(cols, 22)).folders.place;
    assert_eq!(place(79), FoldersPlace::Tabs);
    assert_eq!(place(80), FoldersPlace::Side);
}

#[test]
fn the_folders_that_do_not_fit_are_named() {
    let ids = ["one", "two", "three", "four", "five", "six"];
    let mut session = open(spec(&ids)).unwrap();
    let mut view = MapView::default();
    assert!(view.select(&mut session, "four"));
    let map = view.layout(&session, sizes(60, 22));
    let shown: Vec<_> = places(&map).iter().map(|p| p.0).collect();
    assert_eq!(shown, ["three", "four", "five"]);
    assert_eq!(map.folders.open().unwrap().id, "four");
    assert_eq!(map.folders.before, ["title of one", "title of two"]);
    assert_eq!(map.folders.after, ["title of six"]);
    let mut view = side();
    assert!(view.select(&mut session, "four"));
    let map = view.layout(&session, sizes(100, 10));
    let shown: Vec<_> = places(&map).iter().map(|p| p.0).collect();
    assert_eq!(shown, ["three", "five"]);
    assert_eq!(map.folders.after, ["title of six"]);
}

#[test]
fn a_tiny_view_still_has_the_open_folder() {
    let (mut session, _) = projects();
    for (cols, rows) in [(1, 1), (5, 3), (17, 4), (80, 1)] {
        for mut view in [MapView::default(), side()] {
            let _ = view.select(&mut session, "three.a");
            let map = view.layout(&session, sizes(cols, rows));
            assert!(map.open_folder().is_some());
            let _ = view.placement(&map, (cols, rows));
            view.keep_visible(&map, (cols, rows));
        }
    }
}

#[test]
fn the_keys_go_from_the_open_folder_to_the_ones_around_it() {
    for mut view in [MapView::default(), side()] {
        let (mut session, _) = projects();
        assert!(view.select(&mut session, "one.a"));
        let ways = [Up, Left, Right, Down, Up, Right, Right, Left];
        assert_eq!(
            walk(&mut session, &mut view, &ways),
            ["one", "one", "two", "two.a", "two", "three", "three", "two"]
        );
        // From a card they stay in the folder.
        assert_eq!(
            walk(&mut session, &mut view, &[Down, Left, Left]),
            ["two.a"; 3]
        );
        assert_eq!(view.level.as_deref(), Some("two"));
    }
}

#[test]
fn enter_goes_to_the_first_card_and_back_to_the_folder() {
    let (mut session, mut view) = projects();
    assert!(view.select(&mut session, "two"));
    let at = session.node_index("two.b").unwrap();
    session.nodes[at].card.as_mut().unwrap().waits = true;
    session.bump_revision();
    let map = view.layout(&session, SIZES);
    assert!(map.goes_in(&session));
    assert!(view.enter_group(&mut session, &map));
    assert_eq!(selected(&session, &view), "two.b");
    assert!(view.leave_group(&mut session));
    assert_eq!(selected(&session, &view), "two");
    // From there it goes out as from any outer map: there is nothing around.
    assert!(!view.leave_group(&mut session));
    assert_eq!(selected(&session, &view), "two");
}

#[test]
fn a_folder_with_no_cards_has_nothing_to_enter() {
    let mut spec = spec(&["one", "two"]);
    spec.nodes.retain(|node| !node.id.starts_with("two."));
    let mut session = open(spec).unwrap();
    let mut view = MapView::default();
    assert!(view.select(&mut session, "two"));
    let map = view.layout(&session, SIZES);
    assert!(!map.goes_in(&session));
    assert!(!view.enter_group(&mut session, &map));
    assert_eq!(selected(&session, &view), "two");
}

#[test]
fn a_team_of_any_folder_fills_the_tab() {
    for mut view in [MapView::default(), side()] {
        let (mut session, _) = projects();
        assert!(view.select(&mut session, "two"));
        assert!(view.select(&mut session, "two.team"));
        let map = view.layout(&session, SIZES);
        assert_eq!(map.trail, [""; 0]);
        assert!(view.enter_group(&mut session, &map));
        let map = view.layout(&session, SIZES);
        assert_eq!(map.selected().unwrap().id, "deep");
        assert_eq!(places(&map), []);
        assert_eq!(map.open_folder().unwrap().width, 98);
        assert!(view.leave_group(&mut session));
        assert_eq!(selected(&session, &view), "two.team");
        assert_eq!(view.level.as_deref(), Some("two"));
    }
}

#[test]
fn a_card_of_another_folder_is_found() {
    let (mut session, mut view) = projects();
    session.asked = Some("deep".to_owned());
    assert!(view.follow(&mut session, SIZES, SIZES.view));
    assert_eq!(view.level.as_deref(), Some("team"));
    assert!(view.leave_group(&mut session));
    assert_eq!(selected(&session, &view), "two.team");
}

#[test]
fn a_folder_that_closes_leaves_the_user_in_the_first_one() {
    let (mut session, mut view) = projects();
    assert!(view.select(&mut session, "three"));
    session.nodes.retain(|n| !n.id.starts_with("three"));
    session.bump_revision();
    let map = view.layout(&session, SIZES);
    assert_eq!(map.open_folder().unwrap().id, "one");
    let shown: Vec<_> = places(&map).iter().map(|p| p.0).collect();
    assert_eq!(shown, ["one", "two"]);
    assert_eq!(map.folders.open().unwrap().id, "one");
}

#[test]
fn what_scrolls_never_shows_the_card_under_the_tabs() {
    let mut spec = spec(&["one", "two"]);
    let more = (0..12).map(|at| node(&format!("c{at}"), FlowBorder::None, "", 2));
    spec.nodes.extend(more);
    let mut session = open(spec).unwrap();
    let low = sizes(100, 12);
    let mut view = MapView::default();
    for id in ["c11", "c5", "c0", "c8", "c1"] {
        assert!(view.select(&mut session, id));
        let map = view.layout(&session, low);
        view.center_selected(&map, low.view);
        let b = map.selected().unwrap();
        let scroll = view.placement(&map, low.view).scroll_y;
        assert!(b.y >= scroll + map.folders.rows(), "{id} is under the tabs");
        assert!(b.y + b.height <= scroll + low.view.1, "{id} is too low");
    }
}

#[test]
fn an_update_changes_the_folders_and_a_bad_one_is_refused() {
    let mut store = FlowStore::new();
    let id = store.open("p", spec(&["one", "two"])).unwrap();
    let update = |folders: &[&str]| FlowUpdateSpec {
        map_folders: Some(folders.iter().map(|id| (*id).to_owned()).collect()),
        ..FlowUpdateSpec::default()
    };
    store.update("p", id, update(&["two"])).unwrap();
    assert_eq!(store.get(id).unwrap().map_folders, ["two"]);
    store.update("p", id, FlowUpdateSpec::default()).unwrap();
    assert_eq!(store.get(id).unwrap().map_folders, ["two"]);
    assert!(store.update("p", id, update(&["two", "two"])).is_err());
    assert_eq!(store.get(id).unwrap().map_folders, ["two"]);
}

#[test]
fn a_card_that_is_no_open_folder_is_not_one_of_them() {
    let mut spec = spec(&["one", "two"]);
    spec.map_folders = ["gone", "one.a", "two", "one"].map(str::to_owned).to_vec();
    let session = open(spec).unwrap();
    let map = MapView::default().layout(&session, SIZES);
    let shown: Vec<_> = places(&map).iter().map(|p| p.0).collect();
    assert_eq!(shown, ["two", "one"]);
}
