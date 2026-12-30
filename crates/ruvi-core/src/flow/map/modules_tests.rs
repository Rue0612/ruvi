use super::super::super::test_parts::{code, linked};
use super::super::{MapDirection, MapLayout, MapSizes, MapView};
use crate::flow::{FlowBorder, FlowLayout, FlowSession};

const VIEW: (usize, usize) = (100, 26);
const SIZES: MapSizes = MapSizes {
    textwidth: 80,
    view: VIEW,
    line_detour: 0,
};

fn ids(map: &MapLayout) -> Vec<&str> {
    map.boxes.iter().map(|b| b.id.as_str()).collect()
}

fn open() -> (FlowSession, MapView) {
    let session = code(
        &["net", "disk"],
        &[
            ("net/", "", 0),
            ("disk/", "", 0),
            ("socket", "net", 1),
            ("peer", "net", 2),
            ("files", "disk", 3),
            ("main", "", 4),
        ],
        &[("main", "socket"), ("socket", "files")],
    );
    let view = MapView::opening(&session);
    (session, view)
}

fn enter(view: &mut MapView, session: &mut FlowSession) -> bool {
    let map = view.layout(session, SIZES);
    view.enter_group(session, &map)
}

#[test]
fn the_folders_show_first_with_the_parts_in_none() {
    let (session, view) = open();
    let map = view.layout(&session, SIZES);
    assert_eq!(ids(&map), ["net", "disk", "main"]);
    let border = |id: &str| map.find(id).unwrap().card.as_ref().unwrap().border;
    assert_eq!(border("net"), FlowBorder::Folder);
    assert_eq!(border("main"), FlowBorder::None);
    assert_eq!(map.trail, ["net/"]);
    assert_eq!(map.selected().unwrap().id, "net");
    assert_eq!(map.links.len(), 0);
}

#[test]
fn enter_goes_into_a_folder_then_a_part_and_up_comes_back() {
    let (mut session, mut view) = open();
    assert!(enter(&mut view, &mut session));
    let map = view.layout(&session, SIZES);
    assert_eq!(ids(&map), ["socket", "peer"]);
    assert_eq!(map.block.as_ref().unwrap().title, "net/");
    assert_eq!(map.trail, ["net/", "socket"]);
    assert!(enter(&mut view, &mut session));
    let map = view.layout(&session, SIZES);
    assert_eq!(ids(&map), ["socket", "main", "files"]);
    assert!(map.block.is_none());
    assert!(!map.goes_in(&session), "the part is open already");
    assert!(!enter(&mut view, &mut session));

    assert!(view.leave_group(&mut session));
    let map = view.layout(&session, SIZES);
    assert_eq!(map.selected().unwrap().id, "socket");
    assert!(view.leave_group(&mut session));
    let map = view.layout(&session, SIZES);
    assert_eq!(map.selected().unwrap().id, "net");
    assert!(!view.leave_group(&mut session));
}

#[test]
fn up_from_a_part_in_no_folder_goes_to_the_folders() {
    let (mut session, mut view) = open();
    let _ = view.select(&mut session, "main");
    assert!(enter(&mut view, &mut session));
    assert!(view.leave_group(&mut session));
    let map = view.layout(&session, SIZES);
    assert_eq!(map.selected().unwrap().id, "main");
    assert_eq!(ids(&map).len(), 3);
}

#[test]
fn a_program_without_folders_starts_with_its_parts() {
    let session = code(&[], &[("a", "", 0), ("b", "", 1)], &[]);
    let view = MapView::opening(&session);
    let map = view.layout(&session, SIZES);
    assert_eq!(ids(&map), ["a", "b"]);
    assert_eq!(map.trail, ["a"]);
}

#[test]
fn tab_keeps_the_part_and_the_kind_of_screen() {
    let (mut session, mut view) = open();
    assert_eq!(session.views(), [FlowLayout::Modules, FlowLayout::Grid]);
    let turn = |view: &mut MapView, session: &mut FlowSession| {
        let next = session.next_view(true).unwrap();
        assert!(view.show_as(session, next, SIZES, VIEW));
        let map = view.layout(session, SIZES);
        map.selected().unwrap().id.clone()
    };
    // From the folders: the first part of the one chosen, and back to them.
    assert_eq!(turn(&mut view, &mut session), "socket");
    let above = view.layout(&session, SIZES);
    assert_eq!(ids(&above).len(), 4, "no folders there");
    assert_eq!(turn(&mut view, &mut session), "net");
    // From one part, another one chosen there is the one part after.
    let _ = view.select(&mut session, "main");
    assert!(enter(&mut view, &mut session));
    assert_eq!(turn(&mut view, &mut session), "main");
    let _ = view.select(&mut session, "files");
    assert_eq!(turn(&mut view, &mut session), "files");
    let map = view.layout(&session, SIZES);
    assert_eq!(ids(&map), ["files", "socket"]);
}

#[test]
fn enter_from_above_opens_the_part_by_module() {
    let (mut session, mut view) = open();
    assert!(view.show_as(&mut session, FlowLayout::Grid, SIZES, VIEW));
    assert!(!view.leave_group(&mut session));
    let _ = view.select(&mut session, "files");
    assert!(enter(&mut view, &mut session));
    assert_eq!(session.layout, FlowLayout::Modules);
    assert_eq!(ids(&view.layout(&session, SIZES)), ["files", "socket"]);
    assert!(view.leave_group(&mut session));
    let map = view.layout(&session, SIZES);
    assert_eq!(map.block.as_ref().unwrap().title, "disk/");
}

#[test]
fn a_plugin_goes_to_a_part_on_the_screen_the_user_is_on() {
    let (mut session, mut view) = open();
    session.asked = Some("files".to_owned());
    assert!(view.follow(&mut session, SIZES, VIEW));
    let map = view.layout(&session, SIZES);
    assert_eq!(map.block.as_ref().unwrap().title, "disk/");
    assert!(enter(&mut view, &mut session));
    session.asked = Some("main".to_owned());
    assert!(view.follow(&mut session, SIZES, VIEW));
    assert_eq!(ids(&view.layout(&session, SIZES)), ["main", "socket"]);
}

#[test]
fn a_part_that_is_gone_shows_the_folders() {
    let (session, mut view) = open();
    view.level = Some("gone".to_owned());
    assert_eq!(ids(&view.layout(&session, SIZES)).len(), 3);
}

#[test]
fn cards_never_touch_and_stay_in_the_open_folder() {
    let names: Vec<_> = (0..11).map(|n| format!("p{n}")).collect();
    let mut parts = vec![("f/", "", 0)];
    parts.extend(names.iter().map(|name| (name.as_str(), "f", 1)));
    let mut session = code(&["f"], &parts, &[]);
    let mut view = MapView::opening(&session);
    assert!(enter(&mut view, &mut session));
    for cols in [40, 100, 200] {
        let sizes = MapSizes {
            view: (cols, 20),
            ..SIZES
        };
        let map = view.layout(&session, sizes);
        let block = map.block.as_ref().unwrap();
        for (at, b) in map.boxes.iter().enumerate() {
            assert!(b.x > block.x && b.x + b.width < block.x + block.width);
            assert!(b.y > block.y && b.y + b.height < block.y + block.height);
            let apart = map.boxes[at + 1..]
                .iter()
                .all(|other| other.x >= b.x + b.width || other.y >= b.y + b.height);
            assert!(apart, "{cols}");
        }
    }
    // Further down than the screen, the view follows.
    let _ = view.select(&mut session, "p10");
    let map = view.layout(&session, SIZES);
    view.center_selected(&map, (100, 15));
    let at = view.placement(&map, (100, 15));
    let b = map.selected().unwrap();
    assert!(at.scroll_y > 0 && b.y >= at.scroll_y && b.y + b.height <= at.scroll_y + 15);
}

#[test]
fn a_click_tells_the_two_cards_of_a_part_linked_both_ways_apart() {
    let mut session = linked(&["a"], &["a"]);
    let mut view = MapView::opening(&session);
    assert!(enter(&mut view, &mut session));
    let map = view.layout(&session, SIZES);
    let (over, under) = (map.boxes[1].y, map.boxes[2].y);
    let _ = view.select(&mut session, "a");
    for (row, chosen) in [(under, 2), (over, 1)] {
        view.choose_row(&map, row);
        let map = view.layout(&session, SIZES);
        let selected: Vec<_> = map.boxes.iter().map(|b| b.selected).collect();
        let wanted: Vec<_> = (0..3).map(|at| at == chosen).collect();
        assert_eq!(selected, wanted);
    }
    assert!(!view.select_toward(&mut session, SIZES, MapDirection::Up));
}

/// A folder's tab right under the first line looked like part of it.
#[test]
fn a_row_stays_free_over_the_card_the_view_goes_up_to() {
    let folders: Vec<String> = (0..13).map(|at| format!("f{at}")).collect();
    let ids: Vec<&str> = folders.iter().map(String::as_str).collect();
    let titles: Vec<String> = ids.iter().map(|id| format!("{id}/")).collect();
    let nodes: Vec<_> = titles.iter().map(|title| (title.as_str(), "", 0)).collect();
    let screen = (100, 23);
    for shown in [12, 13] {
        let mut session = code(&ids[..shown], &nodes[..shown], &[]);
        let mut view = MapView::opening(&session);
        let over = |view: &MapView, session: &FlowSession| {
            let map = view.layout(session, SIZES);
            let y = map.selected().unwrap().y.cast_signed();
            y - view.placement(&map, screen).origin().1
        };
        assert_eq!(over(&view, &session), 1);
        for at in (0..shown).chain((0..shown).rev()) {
            let _ = view.select(&mut session, ids[at]);
            view.center_selected(&view.layout(&session, SIZES), screen);
            assert!(over(&view, &session) >= 1, "{shown} folders, on {at}");
        }
        assert_eq!(over(&view, &session), 1);
    }
}
