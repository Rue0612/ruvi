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
