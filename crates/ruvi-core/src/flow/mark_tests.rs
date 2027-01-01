//! Tests of where Ruvi's marks show on a tree map.

use super::*;
use crate::flow::map::{GROUP_ID_PREFIX, MapSizes, MapView, MapZoom, text_width};
use crate::flow::{
    FlowCardState, FlowNodeKind, FlowNodeState, FlowOpenSpec, FlowSpan, FlowStore, FlowTarget,
};

const SIZES: MapSizes = MapSizes {
    textwidth: 80,
    view: (120, 40),
    line_detour: 30,
};
const GROUP: &str = "Build";

fn session() -> FlowSession {
    let node = |id: &str, line: Option<&str>| FlowNodeState {
        id: id.to_owned(),
        title: id.to_owned(),
        body: String::new(),
        kind: FlowNodeKind::Explain,
        target: FlowTarget::None,
        actions: Vec::new(),
        group: (id != "root").then(|| GROUP.to_owned()),
        tags: Vec::new(),
        card: line.map(|text| FlowCardState {
            lines: vec![vec![FlowSpan {
                text: text.to_owned(),
                ..FlowSpan::default()
            }]],
            ..FlowCardState::default()
        }),
    };
    let mut store = FlowStore::new();
    let nodes = vec![
        node("root", None),
        node("script", Some("~ changed")),
        node("silent", None),
    ];
    let spec = FlowOpenSpec {
        nodes,
        ..FlowOpenSpec::default()
    };
    let id = store.open("p", spec).unwrap();
    store.get(id).unwrap().clone()
}

fn marks(of: &[(&str, FlowMark)]) -> BTreeMap<String, FlowMark> {
    of.iter().map(|(id, m)| ((*id).to_owned(), *m)).collect()
}

fn mark(session: &FlowSession, zoom: MapZoom, id: &str) -> Option<BoxMark> {
    let view = MapView {
        zoom,
        ..MapView::default()
    };
    let map = view.layout(session, SIZES);
    map.find(id).unwrap().mark.clone()
}

#[test]
fn a_mark_goes_on_with_the_second_line() {
    let mut session = session();
    let marks = marks(&[("script", FlowMark::CanRun), ("silent", FlowMark::Accepted)]);
    assert!(session.set_marks(marks.clone()));
    assert!(!session.set_marks(marks), "the same again changes nothing");

    let view = MapView {
        zoom: MapZoom::Part,
        ..MapView::default()
    };
    let map = view.layout(&session, SIZES);
    let script = map.find("script").unwrap();
    let mark = script.mark.as_ref().unwrap();
    assert_eq!((mark.lead, mark.text.as_str()), (" · ", "▲ can run"));
    assert!(script.width > text_width("~ changed · ▲ can run"));
    let silent = map.find("silent").unwrap();
    let mark = silent.mark.as_ref().unwrap();
    assert_eq!((mark.lead, mark.text.as_str()), ("", " ✓ accepted "));
    assert_eq!(silent.height, 2, "the mark has a line of its own");
}

/// Reading accepts and rejects nothing, so its marks don't say it.
#[test]
fn code_that_is_only_read_has_its_own_words() {
    let mut session = session();
    for (mark_of, words) in [
        (FlowMark::Accepted, " ✓ looks good "),
        (FlowMark::Rejected, " ✗ needs a change "),
        (FlowMark::CanRun, "▲ can run"),
    ] {
        let _ = session.set_marks(marks(&[("script", mark_of.as_read())]));
        let shown = mark(&session, MapZoom::Part, "script").unwrap();
        assert_eq!(shown.text, words);
    }
}

#[test]
fn from_afar_a_mark_is_its_sign_after_the_title() {
    let mut session = session();
    let before = MapView::default().layout(&session, SIZES);
    let _ = session.set_marks(marks(&[("script", FlowMark::Rejected)]));
    let shown = mark(&session, MapZoom::Titles, "script").unwrap();
    assert_eq!((shown.text.as_str(), shown.place), ("✗", MarkPlace::Title));
    let map = MapView::default().layout(&session, SIZES);
    let width = |map: &crate::flow::map::MapLayout| map.find("script").unwrap().width;
    assert_eq!(width(&map), width(&before) + shown.cells());
}

/// Whatever is closed, the user sees that something in it can run.
#[test]
fn a_closed_group_says_that_it_hides_one_that_can_run() {
    let group = format!("{GROUP_ID_PREFIX}{GROUP}");
    let mut session = session();
    let _ = session.set_marks(marks(&[
        ("silent", FlowMark::CanRun),
        ("script", FlowMark::Accepted),
    ]));
    let shown = mark(&session, MapZoom::Groups, &group).map(|m| m.mark);
    assert_eq!(shown, Some(FlowMark::CanRun));
    assert_eq!(mark(&session, MapZoom::Titles, &group), None, "it is open");

    let _ = session.set_marks(marks(&[("script", FlowMark::Accepted)]));
    assert_eq!(mark(&session, MapZoom::Groups, &group), None);
}
