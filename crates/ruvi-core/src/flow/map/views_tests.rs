use super::*;
use crate::flow::{
    FlowCardState, FlowColumnState, FlowError, FlowNodeKind, FlowNodeState, FlowOpenSpec,
    FlowPlace, FlowStore, FlowStyle, FlowTarget, MAX_CARD_AFTER,
};

const SIZES: MapSizes = MapSizes {
    textwidth: 80,
    view: (100, 23),
    line_detour: 30,
};

fn columns(labels: &[&str]) -> Vec<FlowColumnState> {
    let column = |label: &&str| FlowColumnState {
        label: (*label).to_owned(),
        style: FlowStyle::Default,
    };
    labels.iter().map(column).collect()
}

fn card(id: &str, map: &str, at: (i16, i16), opens: &str) -> FlowNodeState {
    let named = |name: &str| (!name.is_empty()).then(|| name.to_owned());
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
            map: named(map),
            place: Some(FlowPlace {
                column: at.0,
                row: at.1,
            }),
            opens: named(opens),
            ..FlowCardState::default()
        }),
    }
}

/// A task of a team, in a column and a stage.
fn task(id: &str, (team, column): (&str, i16), group: &str, stage: &str) -> FlowNodeState {
    let mut node = card(id, team, (column, 0), "");
    node.group = Some(group.to_owned());
    let state = node.card.as_mut().unwrap();
    state.stage = Some(stage.to_owned());
    state.waits = group == "Needs you";
    node
}

/// A project of two teams. A whole group of agents works on `accents`.
fn spec() -> FlowOpenSpec {
    let mut accents = task("accents", ("search", 1), "Working", "Now");
    accents.card.as_mut().unwrap().opens = Some("goal".to_owned());
    let mut filter = task("filter", ("search", -1), "Free", "Next");
    filter.card.as_mut().unwrap().after = vec!["accents".to_owned(), "gone".to_owned()];
    FlowOpenSpec {
        nodes: vec![
            card("ruvi", "", (0, 0), ""),
            card("search", "", (-1, 0), "search"),
            card("screens", "", (1, 0), "screens"),
            card("search.hub", "search", (0, 0), ""),
            card("screens.hub", "screens", (0, 0), ""),
            card("goal.hub", "goal", (0, 0), ""),
            card("agent", "goal", (1, 0), ""),
            filter,
            accents,
            task("keys", ("screens", 1), "Needs you", "Now"),
        ],
        layout: FlowLayout::Around,
        columns: columns(&["Free", "Working", "Needs you"]),
        stages: columns(&["Now", "Next"]),
        map_name: Some("Teams".to_owned()),
        ..FlowOpenSpec::default()
    }
}

fn open(spec: FlowOpenSpec) -> (FlowSession, MapView) {
    let mut store = FlowStore::new();
    let id = store.open("plan", spec).expect("opens");
    let session = store.get(id).expect("is there").clone();
    let view = MapView::opening(&session);
    (session, view)
}

/// The view, the map the user is in and the selected card.
fn here(session: &FlowSession, view: &MapView) -> (FlowLayout, Option<String>, String) {
    let map = view.layout(session, SIZES);
    let card = map.selected().expect("one is selected").id.clone();
    (map.shape, view.level.clone(), card)
}

fn at(layout: FlowLayout, level: &str, card: &str) -> (FlowLayout, Option<String>, String) {
    let level = (!level.is_empty()).then(|| level.to_owned());
    (layout, level, card.to_owned())
}

fn tab(session: &mut FlowSession, view: &mut MapView) {
    let next = session.next_view(true).expect("several views");
    assert!(view.show_as(session, next, SIZES, SIZES.view));
}

fn enter(session: &mut FlowSession, view: &mut MapView) -> bool {
    let map = view.layout(session, SIZES);
    view.enter_group(session, &map)
}

fn boxes(session: &FlowSession, view: &MapView) -> Vec<String> {
    let map = view.layout(session, SIZES);
    map.boxes.iter().map(|b| b.id.clone()).collect()
}

use FlowLayout::{Around, Columns, Stages};

#[test]
fn a_flow_has_the_views_it_has_something_for() {
    let (session, _) = open(spec());
    assert_eq!(session.views(), [Around, Columns, Stages]);
    let names = session.views().into_iter().map(|v| session.view_name(v));
    assert_eq!(names.collect::<Vec<_>>(), ["Teams", "Board", "Timeline"]);
    assert_eq!(session.next_view(false), Some(Stages));
    let (session, _) = open(FlowOpenSpec {
        columns: Vec::new(),
        stages: Vec::new(),
        ..spec()
    });
    assert_eq!((session.views(), session.next_view(true)), (vec![], None));
}

#[test]
fn a_task_stays_selected_through_the_views_of_its_team() {
    let (mut session, mut view) = open(spec());
    let _ = view.select(&mut session, "search");
    assert!(enter(&mut session, &mut view));
    let _ = view.select(&mut session, "accents");
    for layout in [Columns, Stages, Around] {
        tab(&mut session, &mut view);
        assert_eq!(here(&session, &view), at(layout, "search", "accents"));
        let map = view.layout(&session, SIZES);
        assert_eq!(map.trail, ["title of ruvi", "title of search.hub"]);
    }
}

#[test]
fn inside_a_team_the_board_has_only_its_tasks() {
    let (mut session, mut view) = open(spec());
    let _ = view.select(&mut session, "search");
    assert!(enter(&mut session, &mut view));
    tab(&mut session, &mut view);
    assert_eq!(boxes(&session, &view), ["filter", "accents"]);
    let selected = here(&session, &view).2;
    assert!(view.leave_group(&mut session));
    assert_eq!(boxes(&session, &view), ["filter", "accents", "keys"]);
    assert_eq!(here(&session, &view), at(Columns, "", &selected));
    assert!(!view.leave_group(&mut session));
}

#[test]
fn a_task_gives_way_to_its_team_and_comes_back() {
    let (mut session, mut view) = open(spec());
    tab(&mut session, &mut view);
    let _ = view.select(&mut session, "keys");
    tab(&mut session, &mut view);
    tab(&mut session, &mut view);
    assert_eq!(here(&session, &view), at(Around, "", "screens"));
    tab(&mut session, &mut view);
    assert_eq!(here(&session, &view), at(Columns, "", "keys"));
    // Another team stands for its own first task.
    tab(&mut session, &mut view);
    tab(&mut session, &mut view);
    let _ = view.select(&mut session, "search");
    tab(&mut session, &mut view);
    assert_eq!(here(&session, &view), at(Columns, "", "filter"));
}

#[test]
fn the_agents_of_a_task_give_way_to_it() {
    let (mut session, mut view) = open(spec());
    tab(&mut session, &mut view);
    let _ = view.select(&mut session, "accents");
    // From the board, a task with a map of its own opens it.
    assert!(view.layout(&session, SIZES).goes_in(&session));
    assert!(enter(&mut session, &mut view));
    assert_eq!(here(&session, &view).1.as_deref(), Some("goal"));
    let _ = view.select(&mut session, "agent");
    tab(&mut session, &mut view);
    assert_eq!(here(&session, &view), at(Columns, "search", "accents"));
}

#[test]
fn a_timeline_has_an_arrow_from_what_has_to_end_first() {
    let (mut session, mut view) = open(spec());
    assert!(view.show_as(&mut session, Stages, SIZES, SIZES.view));
    let map = view.layout(&session, SIZES);
    let stages: Vec<_> = map.columns.iter().map(|c| (&*c.label, c.cards)).collect();
    assert_eq!(stages, [("Now", 2), ("Next", 1)]);
    // One it names is not there, and draws nothing.
    let ends =
        |l: &super::super::MapLink| (map.boxes[l.from].id.clone(), map.boxes[l.to].id.clone());
    let arrows: Vec<_> = map.links.iter().map(ends).collect();
    assert_eq!(arrows, [("accents".to_owned(), "filter".to_owned())]);
}

#[test]
fn the_next_card_that_waits_is_found_in_another_team() {
    let (mut session, mut view) = open(spec());
    assert_eq!(session.waiting(), 1);
    let _ = view.select(&mut session, "search");
    assert!(enter(&mut session, &mut view));
    assert!(view.next_waiting(&mut session, SIZES, SIZES.view));
    assert_eq!(here(&session, &view), at(Around, "screens", "keys"));
    let map = view.layout(&session, SIZES);
    assert_eq!(map.trail, ["title of ruvi", "title of screens.hub"]);
    // It is the only one, so it stays there.
    assert!(view.next_waiting(&mut session, SIZES, SIZES.view));
    assert_eq!(here(&session, &view), at(Around, "screens", "keys"));
}

#[test]
fn on_a_board_the_next_card_that_waits_changes_the_team_only_inside_one() {
    let (mut session, mut view) = open(spec());
    tab(&mut session, &mut view);
    assert!(view.next_waiting(&mut session, SIZES, SIZES.view));
    assert_eq!(here(&session, &view), at(Columns, "", "keys"));
    let (mut session, mut view) = open(spec());
    let _ = view.select(&mut session, "search");
    assert!(enter(&mut session, &mut view));
    tab(&mut session, &mut view);
    assert!(view.next_waiting(&mut session, SIZES, SIZES.view));
    assert_eq!(here(&session, &view), at(Columns, "screens", "keys"));
}

#[test]
fn a_waiting_card_that_is_on_no_board_shows_on_the_map() {
    let mut spec = spec();
    spec.nodes[6].card.as_mut().unwrap().waits = true;
    let (mut session, mut view) = open(spec);
    tab(&mut session, &mut view);
    let _ = view.select(&mut session, "keys");
    assert!(view.next_waiting(&mut session, SIZES, SIZES.view));
    assert_eq!(here(&session, &view), at(Around, "goal", "agent"));
}

#[test]
fn nothing_waits_on_a_flow_with_no_such_card() {
    let mut spec = spec();
    spec.nodes.pop();
    let (mut session, mut view) = open(spec);
    assert!(!view.next_waiting(&mut session, SIZES, SIZES.view));
}

#[test]
fn maps_that_open_each_other_do_not_hold_for_ever() {
    let mut spec = spec();
    spec.nodes = vec![
        card("a", "one", (0, 0), "two"),
        card("b", "two", (0, 0), "one"),
    ];
    let (session, _) = open(spec);
    assert_eq!(session.holders(0).count(), 2);
}

#[test]
fn a_card_comes_after_a_few_others_at_most() {
    let mut spec = spec();
    let after = vec!["accents".to_owned(); MAX_CARD_AFTER + 1];
    spec.nodes[7].card.as_mut().unwrap().after = after;
    let opened = FlowStore::new().open("plan", spec);
    assert_eq!(opened, Err(FlowError::TooManyBefore));
}
