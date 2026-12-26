use super::*;
use ruvi_core::flow::map::{MapLayout, MapSizes, MapView};
use ruvi_core::flow::{
    FlowCardState, FlowLayout, FlowNodeKind, FlowNodeState, FlowOpenSpec, FlowPlace, FlowStore,
    FlowTarget,
};

/// The next number of a fixed sequence, below `below`.
fn roll(seed: &mut u64, below: u64) -> u64 {
    *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
    (*seed >> 33) % below
}

fn node(id: usize, place: FlowPlace) -> FlowNodeState {
    let card = FlowCardState {
        place: Some(place),
        lines: vec![Vec::new()],
        ..FlowCardState::default()
    };
    FlowNodeState {
        id: id.to_string(),
        title: id.to_string(),
        body: String::new(),
        kind: FlowNodeKind::Explain,
        target: FlowTarget::None,
        actions: Vec::new(),
        group: None,
        tags: Vec::new(),
        card: Some(card),
    }
}

/// A map of up to `cards` cards at places of their own, `span` rows each way.
fn scattered(seed: &mut u64, cards: u64, span: u64) -> MapLayout {
    let mut taken = BTreeSet::new();
    for _ in 0..cards {
        let column = i16::try_from(roll(seed, 5)).unwrap() - 2;
        let row = i16::try_from(roll(seed, 2 * span + 1)).unwrap() - i16::try_from(span).unwrap();
        taken.insert(FlowPlace { column, row });
    }
    let nodes = taken.into_iter().enumerate();
    let spec = FlowOpenSpec {
        layout: FlowLayout::Around,
        nodes: nodes.map(|(id, place)| node(id, place)).collect(),
        ..FlowOpenSpec::default()
    };
    let mut store = FlowStore::new();
    store.open("harness", spec).unwrap();
    let sizes = MapSizes {
        textwidth: 80,
        view: (100, 23),
        line_detour: 30,
    };
    MapView::default().layout(&store.sessions()[0], sizes)
}

/// The cells the links of one card added: those that could keep apart. One
/// that could not adds nothing.
fn draw_group(pipes: &mut Pipes<'_>, ends: &[(&MapBox, &MapBox)]) -> Option<BTreeSet<At>> {
    let before: BTreeSet<At> = pipes.cells.keys().copied().collect();
    let mut own = BTreeSet::new();
    let mut drawn = false;
    for &(a, b) in ends {
        let cells = pipes.cells.len();
        match pipes.route((a, b, Color::Reset), (&mut own, true)) {
            Some(_) => drawn = true,
            None => assert_eq!(cells, pipes.cells.len(), "a line left out adds nothing"),
        }
    }
    let after: BTreeSet<At> = pipes.cells.keys().copied().collect();
    drawn.then(|| after.difference(&before).copied().collect())
}

#[test]
fn lines_kept_apart_never_hide_behind_a_card_or_meet_another_cards_line() {
    let mut seed = 1;
    let (mut drawn, mut left_out) = (0, 0);
    for _ in 0..400 {
        let map = scattered(&mut seed, 9, 2);
        let mut pipes = Pipes::new(&map);
        let count = u64::try_from(map.boxes.len()).unwrap();
        let mut used = BTreeSet::new();
        for _ in 0..3 {
            let mut pick = || &map.boxes[usize::try_from(roll(&mut seed, count)).unwrap()];
            let (from, a, b) = (pick(), pick(), pick());
            if from.id == a.id || from.id == b.id || a.id == b.id {
                continue;
            }
            let Some(added) = draw_group(&mut pipes, &[(from, a), (from, b)]) else {
                left_out += 1;
                continue;
            };
            drawn += 1;
            for &(x, y) in &added {
                let under = map.boxes.iter().find(|card| {
                    (card.x..card.x + card.width).contains(&x)
                        && (card.y..card.y + card.height).contains(&y)
                });
                let own = under.is_none_or(|c| [&from.id, &a.id, &b.id].contains(&&c.id));
                assert!(own, "behind {:?}", under.map(|c| &c.id));
            }
            assert!(used.is_disjoint(&added), "two cards' lines share a cell");
            used.extend(added);
        }
    }
    assert!(drawn > 300 && left_out > 0, "{drawn} {left_out}");
}

/// A wall of cards between two, with its only gap far from both.
#[test]
fn a_long_way_round_is_found() {
    let at = |column, row| FlowPlace { column, row };
    let mut places = vec![at(-2, 0), at(2, 0)];
    places.extend((-6..=5).map(|row| at(0, row)));
    let nodes = places.into_iter().enumerate();
    let spec = FlowOpenSpec {
        layout: FlowLayout::Around,
        nodes: nodes.map(|(id, place)| node(id, place)).collect(),
        ..FlowOpenSpec::default()
    };
    let mut store = FlowStore::new();
    store.open("harness", spec).unwrap();
    let sizes = MapSizes {
        textwidth: 80,
        view: (100, 23),
        line_detour: 30,
    };
    let map = MapView::default().layout(&store.sessions()[0], sizes);
    let card = |id: &str| map.boxes.iter().find(|b| b.id == id).unwrap();
    let mut pipes = Pipes::new(&map);
    let added = draw_group(&mut pipes, &[(card("0"), card("1"))]);
    assert!(added.is_some_and(|cells| !cells.is_empty()));
}
