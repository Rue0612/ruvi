use super::*;
use crate::flow::{
    FlowCardState, FlowColumnState, FlowEdgeState, FlowError, FlowNodeKind, FlowNodeState,
    FlowOpenSpec, FlowPlace, FlowStore, FlowStyle, FlowTarget, FlowUpdateSpec, MAX_FLOW_FOLDERS,
};
use FlowLayout::{Around, Columns, Stages};

const SIZES: MapSizes = MapSizes {
    textwidth: 80,
    view: (88, 22),
    line_detour: 30,
};

fn node(id: &str, card: FlowCardState) -> FlowNodeState {
    FlowNodeState {
        id: id.to_owned(),
        title: format!("title of {id}"),
        body: String::new(),
        kind: FlowNodeKind::Explain,
        target: FlowTarget::None,
        actions: Vec::new(),
        group: None,
        tags: Vec::new(),
        card: Some(card),
    }
}

fn folder(id: &str) -> FlowNodeState {
    let lines = vec![Vec::new(), Vec::new()];
    node(
        id,
        FlowCardState {
            label: id.to_owned(),
            lines,
            ..FlowCardState::default()
        },
    )
}

/// A card in `folder`; a task of the project's map when it has a `stage`.
fn card(id: &str, folder: &str, stage: &str, after: &[&str]) -> FlowNodeState {
    let task = !stage.is_empty();
    let state = FlowCardState {
        folder: Some(folder.to_owned()),
        stage: task.then(|| stage.to_owned()),
        after: after.iter().map(|id| (*id).to_owned()).collect(),
        place: task.then(FlowPlace::default),
        lines: vec![Vec::new()],
        ..FlowCardState::default()
    };
    let mut node = node(id, state);
    node.group = task.then(|| "Free".to_owned());
    node
}

fn headings(labels: &[&str]) -> Vec<FlowColumnState> {
    let heading = |label: &&str| FlowColumnState {
        label: (*label).to_owned(),
        style: FlowStyle::Default,
    };
    labels.iter().map(heading).collect()
}

fn edge(from: &str, to: &str) -> FlowEdgeState {
    FlowEdgeState {
        from: from.to_owned(),
        to: to.to_owned(),
        label: None,
        tags: Vec::new(),
        style: FlowStyle::Default,
    }
}

/// A project with a version that is done, two that are not, and its
/// decisions. `old` is a task of v1 that is done.
fn spec() -> FlowOpenSpec {
    let mut old = card("old", "v1", "", &[]);
    old.group = Some("Done".to_owned());
    FlowOpenSpec {
        nodes: vec![
            node("project", FlowCardState::default()),
            folder("v0"),
            folder("v1"),
            folder("v2"),
            folder("adrs"),
            card("first", "v0", "", &[]),
            card("second", "v0", "", &[]),
            old,
            card("sort", "v1", "After", &["filter"]),
            card("filter", "v1", "After", &["accents"]),
            card("icons", "v1", "After", &[]),
            card("accents", "v1", "Now", &[]),
            card("history", "v2", "After", &["filter"]),
            card("0001", "adrs", "", &[]),
        ],
        edges: vec![edge("v0", "v1"), edge("v2", "v1")],
        layout: Around,
        columns: headings(&["Free", "Done"]),
        stages: headings(&["Now", "After"]),
        folders: ["v0", "v1", "v2", "adrs"].map(str::to_owned).to_vec(),
        ..FlowOpenSpec::default()
    }
}

fn open(spec: FlowOpenSpec, layout: FlowLayout) -> (FlowSession, MapView) {
    let mut store = FlowStore::new();
    let id = store.open("plan", spec).expect("opens");
    let mut session = store.get(id).expect("is there").clone();
    let mut view = MapView::opening(&session);
    let _ = view.show_as(&mut session, layout, SIZES, SIZES.view);
    (session, view)
}

fn timeline() -> (FlowSession, MapView) {
    open(spec(), Stages)
}

fn ids(boxes: &[MapBox]) -> Vec<&str> {
    boxes.iter().map(|b| b.id.as_str()).collect()
}

/// The open folder and the selected card or folder.
fn here(session: &FlowSession, view: &MapView) -> (String, String) {
    let map = view.layout_cached(session, SIZES);
    let open = map.folders.open().expect("one is open").id.clone();
    (open, map.selected().expect("one is selected").id.clone())
}

fn at(folder: &str, card: &str) -> (String, String) {
    (folder.to_owned(), card.to_owned())
}

fn go(session: &mut FlowSession, view: &mut MapView, direction: MapDirection) -> (String, String) {
    let _ = view.select_toward(session, SIZES, direction);
    here(session, view)
}

#[test]
fn the_timeline_opens_on_the_folder_that_is_being_worked_on() {
    let (session, view) = timeline();
    assert_eq!(here(&session, &view), at("v1", "accents"));
    let map = view.layout_cached(&session, SIZES);
    assert_eq!(ids(&map.folders.boxes), ["v0", "v1", "v2", "adrs"]);
    // Each stands after those it waits for, and the done one is left out.
    assert_eq!(ids(&map.boxes), ["accents", "filter", "icons", "sort"]);
    let x = |id: &str| map.find(id).expect("is there").x;
    assert!(x("accents") < x("filter") && x("filter") < x("sort"));
    assert_eq!(x("filter"), x("icons"));
    let heads = map.columns.iter().map(|c| (c.label.as_str(), c.cards, c.x));
    assert_eq!(
        heads.collect::<Vec<_>>(),
        [("Now", 1, x("accents")), ("After", 3, x("filter"))]
    );
    let sort = map.find("sort").expect("is there");
    assert_eq!(map.columns[1].x + map.columns[1].width, sort.x + sort.width);
    assert!(map.boxes.iter().all(|b| b.y > map.head_rows()));
}

#[test]
fn only_folders_with_an_edge_are_joined() {
    let (session, view) = timeline();
    let map = view.layout_cached(&session, SIZES);
    assert_eq!(map.folders.joined, [true, true, false]);
}

#[test]
fn a_folder_with_no_stages_is_a_list() {
    let (mut session, mut view) = timeline();
    let _ = view.select(&mut session, "v0");
    let map = view.layout_cached(&session, SIZES);
    assert!(map.list && !map.has_top_rows());
    assert_eq!(ids(&map.boxes), ["first", "second"]);
    assert_eq!((map.boxes[0].height, map.boxes[1].height), (1, 1));
    assert_eq!(map.boxes[1].y, map.boxes[0].y + 1);
    assert_eq!(map.columns[0].label, "v0");
}

#[test]
fn keys_go_along_the_folders_and_into_them() {
    use MapDirection::{Down, Left, Right, Up};
    let (mut session, mut view) = timeline();
    let (session, view) = (&mut session, &mut view);
    assert_eq!(go(session, view, Up), at("v1", "v1"));
    assert_eq!(go(session, view, Up), at("v1", "v1"));
    assert_eq!(go(session, view, Right), at("v2", "v2"));
    assert_eq!(go(session, view, Right), at("adrs", "adrs"));
    assert_eq!(go(session, view, Right), at("adrs", "adrs"));
    assert_eq!(go(session, view, Down), at("adrs", "0001"));
    assert_eq!(go(session, view, Up), at("adrs", "adrs"));
    for folder in ["v2", "v1", "v0", "v0"] {
        assert_eq!(go(session, view, Left), at(folder, folder));
    }
}

#[test]
fn enter_goes_into_a_folder_and_leaving_comes_back_to_it() {
    let (mut session, mut view) = timeline();
    let _ = view.select(&mut session, "v2");
    let map = view.layout(&session, SIZES);
    assert!(map.goes_in(&session));
    assert!(view.enter_group(&mut session, &map));
    assert_eq!(here(&session, &view), at("v2", "history"));
    assert!(view.leave_group(&mut session));
    assert_eq!(here(&session, &view), at("v2", "v2"));
    assert!(!view.leave_group(&mut session));
}

#[test]
fn folders_and_what_is_only_in_them_are_not_on_the_map() {
    let (session, view) = open(spec(), Around);
    let map = view.layout_cached(&session, SIZES);
    let mut shown = ids(&map.boxes);
    shown.sort_unstable();
    let tasks = ["accents", "filter", "history", "icons", "project", "sort"];
    assert_eq!(shown, tasks);
    assert_eq!(map.folders.boxes, []);
}

#[test]
fn a_done_card_gives_way_to_its_folder_and_a_folder_to_a_card_of_it() {
    let (mut session, mut view) = open(spec(), Columns);
    let _ = view.select(&mut session, "old");
    assert!(view.show_as(&mut session, Stages, SIZES, SIZES.view));
    assert_eq!(here(&session, &view), at("v1", "v1"));
    let _ = view.select(&mut session, "v2");
    assert!(view.show_as(&mut session, Columns, SIZES, SIZES.view));
    assert_eq!(view.selected.as_deref(), Some("history"));
}

#[test]
fn the_card_that_waits_opens_its_folder() {
    let mut spec = spec();
    spec.nodes[12].card.as_mut().unwrap().waits = true;
    let (mut session, mut view) = open(spec, Stages);
    assert!(view.next_waiting(&mut session, SIZES, SIZES.view));
    assert_eq!(here(&session, &view), at("v2", "history"));
}

#[test]
fn folders_that_do_not_fit_are_named_and_the_open_one_shows() {
    let narrow = MapSizes {
        view: (32, 22),
        ..SIZES
    };
    let (mut session, mut view) = timeline();
    let _ = view.select(&mut session, "adrs");
    let map = view.layout_cached(&session, narrow);
    assert_eq!(ids(&map.folders.boxes), ["v2", "adrs"]);
    assert_eq!(map.folders.before, ["v0", "v1"]);
    let _ = view.select(&mut session, "v0");
    let map = view.layout_cached(&session, narrow);
    assert_eq!(ids(&map.folders.boxes), ["v0", "v1"]);
    assert_eq!(map.folders.after, ["v2", "adrs"]);
}

#[test]
fn a_short_view_keeps_the_selected_card_under_the_folders() {
    for rows in 12..30 {
        let sizes = MapSizes {
            view: (88, rows),
            ..SIZES
        };
        let (mut session, mut view) = timeline();
        let _ = view.select(&mut session, "icons");
        let map = view.layout_cached(&session, sizes);
        view.center_selected(&map, sizes.view);
        let placement = view.placement(&map, sizes.view);
        let icons = map.find("icons").expect("is there");
        let top = (icons.x, icons.y);
        let (_, row) = placement.to_view(top, sizes.view).expect("on screen");
        assert!(row >= map.head_rows(), "{rows} rows: at {row}");
    }
}

#[test]
fn cards_that_wait_for_each_other_all_show() {
    let mut spec = spec();
    spec.nodes[10].card.as_mut().unwrap().after = vec!["sort".to_owned()];
    spec.nodes[9].card.as_mut().unwrap().after = vec!["icons".to_owned()];
    let (session, view) = open(spec, Stages);
    let map = view.layout_cached(&session, SIZES);
    assert_eq!(map.boxes.len(), 4);
}

#[test]
fn a_task_with_no_folder_is_in_the_first_one() {
    let mut spec = spec();
    spec.nodes[11].card.as_mut().unwrap().folder = Some("gone".to_owned());
    let (session, view) = open(spec, Stages);
    assert_eq!(here(&session, &view), at("v0", "accents"));
}

#[test]
fn folders_are_checked_and_replaced() {
    let mut store = FlowStore::new();
    let id = store.open("plan", spec()).unwrap();
    let mut update = |folders: Vec<String>| {
        let spec = FlowUpdateSpec {
            folders: Some(folders),
            ..FlowUpdateSpec::default()
        };
        store.update("plan", id, spec)
    };
    let twice = vec!["v1".to_owned(), "v1".to_owned()];
    assert_eq!(update(twice), Err(FlowError::InvalidId("v1".to_owned())));
    let many = (0..=MAX_FLOW_FOLDERS).map(|n| n.to_string()).collect();
    assert_eq!(update(many), Err(FlowError::TooManyFolders));
    // One that is not there yet doesn't show.
    assert_eq!(update(vec!["v9".to_owned(), "v2".to_owned()]), Ok(()));
    let mut session = store.get(id).unwrap().clone();
    session.layout = Stages;
    let map = MapView::opening(&session).layout(&session, SIZES);
    assert_eq!(ids(&map.folders.boxes), ["v2"]);
}
