use super::super::super::test_parts::linked;
use super::super::{MapView, MapZoom};
use super::*;
use crate::flow::FlowSession;

fn sizes(rows: usize) -> MapSizes {
    MapSizes {
        textwidth: 80,
        view: (100, rows),
        line_detour: 0,
    }
}

const SIZES: MapSizes = MapSizes {
    textwidth: 80,
    view: (100, 26),
    line_detour: 0,
};

fn names(prefix: &str, count: usize) -> Vec<String> {
    (0..count).map(|n| format!("{prefix}{n}")).collect()
}

fn strs(names: &[String]) -> Vec<&str> {
    names.iter().map(String::as_str).collect()
}

/// The map of part `it`, which `users` use and which uses `used`.
fn open(users: &[&str], used: &[&str]) -> (FlowSession, MapView) {
    let mut session = linked(users, used);
    let mut view = MapView {
        zoom: MapZoom::default(),
        ..MapView::opening(&session)
    };
    let map = view.layout(&session, SIZES);
    assert!(view.enter_group(&mut session, &map));
    (session, view)
}

fn titles(map: &MapLayout) -> Vec<&str> {
    map.boxes.iter().map(|b| b.title.as_str()).collect()
}

#[test]
fn users_are_over_the_part_and_what_it_uses_under() {
    let (session, view) = open(&["a", "b"], &["c"]);
    let map = view.layout(&session, SIZES);
    assert_eq!(titles(&map), ["it", "a", "b", "c"]);
    let (it, detail) = (&map.boxes[0], map.detail.as_ref().unwrap());
    assert!(it.selected && it.x + it.width < detail.x);
    assert!(detail.y <= it.y && it.y + it.height <= detail.y + detail.height);
    assert!(map.boxes[1].y + map.boxes[1].height < detail.y);
    assert!(map.boxes[3].y > detail.y + detail.height);
    let captions: Vec<_> = map.captions.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(captions, ["2 parts use it", "it uses 1 part"]);
}

#[test]
fn captions_count_none_and_one() {
    let (session, view) = open(&["a"], &[]);
    let map = view.layout(&session, SIZES);
    let captions: Vec<_> = map.captions.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(captions, ["1 part uses it", "it uses no parts"]);
}

#[test]
fn a_long_row_turns_its_pages_and_shows_every_card_once() {
    for count in 0..14 {
        let users = names("u", count);
        let (mut session, mut view) = open(&strs(&users), &[]);
        if count == 0 {
            assert!(!view.select_toward(&mut session, SIZES, MapDirection::Up));
            continue;
        }
        assert!(view.select_toward(&mut session, SIZES, MapDirection::Up));
        for (at, name) in users.iter().enumerate() {
            let map = view.layout(&session, SIZES);
            assert_eq!(map.selected().unwrap().title, *name);
            let row = &map.boxes[1..];
            assert!(row.len() <= COLUMNS);
            // The cards on screen and those the others count are all of them.
            let hidden = row.iter().filter(|b| b.kind == MapBoxKind::More);
            let hidden: usize = hidden
                .map(|b| b.title.split(' ').next().unwrap().parse::<usize>().unwrap())
                .sum();
            let cards = row.iter().filter(|b| b.kind != MapBoxKind::More).count();
            assert_eq!(cards + hidden, count, "{count} at {at}");
            let moved = view.select_toward(&mut session, SIZES, MapDirection::Right);
            assert_eq!(moved, at + 1 < count);
        }
        for _ in 1..count {
            assert!(view.select_toward(&mut session, SIZES, MapDirection::Left));
        }
        assert_eq!(view.selected.as_deref(), Some("u0"));
        assert!(view.select_toward(&mut session, SIZES, MapDirection::Down));
        assert_eq!(view.selected.as_deref(), Some("it"));
    }
}

#[test]
fn a_part_linked_both_ways_is_in_both_rows() {
    let (mut session, mut view) = open(&["a", "both"], &["both", "c"]);
    assert!(view.select_toward(&mut session, SIZES, MapDirection::Down));
    let map = view.layout(&session, SIZES);
    assert_eq!(titles(&map), ["it", "a", "both", "both", "c"]);
    let selected: Vec<_> = map.boxes.iter().map(|b| b.selected).collect();
    assert_eq!(selected, [false, false, false, true, false]);
    assert!(view.select_toward(&mut session, SIZES, MapDirection::Right));
    assert_eq!(view.selected.as_deref(), Some("c"));
}

#[test]
fn nothing_but_the_page_moves_when_the_user_moves() {
    let (mut session, mut view) = open(&["a", "b", "c"], &["d"]);
    let places = |map: &MapLayout| -> Vec<_> { map.boxes.iter().map(|b| (b.x, b.y)).collect() };
    let before = places(&view.layout(&session, SIZES));
    let _ = view.select_toward(&mut session, SIZES, MapDirection::Up);
    let _ = view.select_toward(&mut session, SIZES, MapDirection::Right);
    assert_eq!(places(&view.layout(&session, SIZES)), before);
}

#[test]
fn it_fits_a_small_terminal_and_long_texts_are_cut() {
    let (session, view) = open(&["a"], &["b"]);
    for rows in [15, 20, 26, 60] {
        let map = view.layout(&session, sizes(rows));
        assert!(map.height <= rows, "{} in {rows}", map.height);
        assert!(map.width <= 100);
    }
    let long = FlowDetail {
        text: "word ".repeat(100),
        ..FlowDetail::default()
    };
    let rows = wrapped(&[long], 20, 4);
    assert_eq!(rows.len(), 4);
    assert!(rows[3].text.ends_with(ELLIPSIS));
}
