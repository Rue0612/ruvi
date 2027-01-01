use ruvi_core::flow::FlowNodeKind;
use ruvi_core::flow::map::MapBoxKind;

use super::super::card_links::Rank;
use super::super::map::{PIPE_LEFT, PIPE_RIGHT};
use super::*;

/// A map as the harness draws one: the project, six teams around it and six
/// goals, each linked to two of the teams.
fn crowded() -> (MapLayout, [(usize, [usize; 2]); 6]) {
    let card = |id: usize, (x, y, height)| MapBox {
        id: id.to_string(),
        title: String::new(),
        note: Vec::new(),
        body: Vec::new(),
        kind: MapBoxKind::Node(FlowNodeKind::Explain),
        x,
        y,
        width: 28,
        height,
        selected: false,
        dimmed: false,
        row_end: None,
        is_label: false,
        mark: None,
        style: ruvi_core::flow::FlowStyle::Default,
        card: None,
    };
    let places = [
        // The project, then the teams.
        (36, 39, 5),
        (36, 29, 4),
        (4, 39, 4),
        (68, 39, 4),
        (36, 49, 4),
        (68, 29, 4),
        (68, 49, 4),
        // The goals.
        (68, 8, 7),
        (4, 18, 7),
        (68, 18, 7),
        (4, 28, 7),
        (4, 48, 7),
        (68, 58, 7),
    ];
    let boxes = places.into_iter().enumerate().map(|(id, p)| card(id, p));
    let map = MapLayout {
        width: 100,
        height: 70,
        boxes: boxes.collect(),
        line_detour: 30,
        ..MapLayout::default()
    };
    let goals = [
        (7, [3, 6]),
        (8, [1, 2]),
        (9, [2, 5]),
        (10, [1, 3]),
        (11, [3, 4]),
        (12, [1, 4]),
    ];
    (map, goals)
}

#[test]
fn a_goal_beside_its_team_links_straight_and_only_long_ways_round_are_left_out() {
    let (map, goals) = crowded();
    let mut pipes = Pipes::new(&map);
    for team in 1..7 {
        pipes.link(&map.boxes[0], &map.boxes[team], Rank::Plain, Color::Reset);
    }
    let link = |a: usize, b: usize| (&map.boxes[a], &map.boxes[b], Color::Reset);
    let groups: Vec<_> = goals
        .iter()
        .map(|&(goal, teams)| teams.iter().map(|&t| link(goal, t)).collect())
        .collect();

    let found = pipes.all_apart(&groups);

    let mut left_out: Vec<_> = found
        .left_out
        .iter()
        .map(|&(g, at)| (goals[g].0, goals[g].1[at]))
        .collect();
    left_out.sort_unstable();
    assert_eq!(left_out, [(9, 2), (12, 1)]);
    // The goal at card 10 and the team beside it, at the columns between them.
    let row = map.boxes[1].middle_row();
    for x in 32..36 {
        let cell = found.cells.get(&(x, row));
        let arms = cell.map(|p| p.arms);
        assert_eq!(arms, Some(PIPE_LEFT | PIPE_RIGHT), "column {x}");
    }
}

/// Hundreds of cards linked to each other take only so much searching. What
/// is left out shows on the card under the cursor, and looks the same when
/// the lines were just searched for and when they were kept.
#[test]
fn a_map_full_of_links_stops_searching_and_draws_the_same_again() {
    let (mut map, _) = crowded();
    let card = map.boxes[0].clone();
    let place = |id: usize| MapBox {
        id: id.to_string(),
        x: 4 + id % 20 * 32,
        y: 2 + id / 20 * 9,
        ..card.clone()
    };
    map.boxes = (0..400).map(place).collect();
    (map.width, map.height) = (650, 190);
    let link = |from: usize, step: usize| MapLink {
        from,
        to: (from + step) % 400,
        tree: false,
        label: None,
        style: ruvi_core::flow::FlowStyle::Accent,
        dimmed: false,
    };
    let links: Vec<_> = (0..400).map(|n| [link(n, 187), link(n, 61)]).collect();
    let groups: Vec<Vec<_>> = links
        .iter()
        .map(|two| {
            let ends = |l: &MapLink| (&map.boxes[l.from], &map.boxes[l.to], Color::Reset);
            two.iter().map(ends).collect()
        })
        .collect();
    let mut pipes = Pipes::new(&map);
    let found = pipes.all_apart(&groups);
    assert_eq!(pipes.looks, 0);
    let (group, _) = found.left_out[0];

    map.boxes[group].selected = true;
    let draw = || {
        let mut pipes = Pipes::new(&map);
        let beside = links.iter().map(|two| two.iter().collect()).collect();
        draw_beside(&mut pipes, &map, beside, &UiTheme::default());
        pipes.cells
    };
    let (searched, kept) = (draw(), draw());
    assert!(searched == kept);
}

/// A link that would only fit a long way round is given up without looking
/// at the whole map.
#[test]
fn a_link_with_only_long_ways_round_is_given_up_early() {
    let (mut map, _) = crowded();
    let place = |(id, (x, y, width, height)): (usize, (usize, usize, usize, usize))| MapBox {
        id: id.to_string(),
        x,
        y,
        width,
        height,
        ..map.boxes[0].clone()
    };
    // Two cards with a wall between them that goes on past the window.
    let places = [(100, 50, 28, 5), (180, 50, 28, 5), (150, 0, 10, 110)];
    map.boxes = places.into_iter().enumerate().map(place).collect();
    (map.width, map.height) = (300, 110);
    let mut pipes = Pipes::new(&map);
    let all = pipes.looks;
    let link = (&map.boxes[0], &map.boxes[1], Color::Reset);
    let drawn = pipes.route(link, (&mut BTreeSet::new(), true));
    assert_eq!(drawn, None);
    // Every cell on that side of the wall takes more than 11,000.
    let used = all - pipes.looks;
    assert!(used < 8_000, "{used}");
}
