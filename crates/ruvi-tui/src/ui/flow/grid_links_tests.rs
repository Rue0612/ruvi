use super::super::cards::{CardsFrame, cards_canvas, render_cards};
use super::*;
use ruvi_core::flow::map::{MapSizes, MapView};
use ruvi_core::flow::{
    FlowCardState, FlowEdgeState, FlowLayout, FlowNodeKind, FlowNodeState, FlowOpenSpec, FlowPlace,
    FlowStore, FlowTarget,
};

const AREA: Rect = Rect {
    row: 0,
    col: 0,
    width: 100,
    height: 27,
};

fn node((id, column, row): (&str, i16, i16)) -> FlowNodeState {
    FlowNodeState {
        id: id.to_owned(),
        title: id.to_owned(),
        body: String::new(),
        kind: FlowNodeKind::Explain,
        target: FlowTarget::None,
        actions: Vec::new(),
        group: None,
        tags: Vec::new(),
        card: Some(FlowCardState {
            place: Some(FlowPlace { column, row }),
            ..FlowCardState::default()
        }),
    }
}

fn edge((from, to): &(&str, &str)) -> FlowEdgeState {
    FlowEdgeState {
        from: (*from).to_owned(),
        to: (*to).to_owned(),
        label: None,
        tags: Vec::new(),
        style: FlowStyle::Default,
    }
}

/// The rows of a map of these cards with the first one selected.
fn rows(cards: &[(&str, i16, i16)], links: &[(&str, &str)]) -> Vec<String> {
    let spec = FlowOpenSpec {
        nodes: cards.iter().copied().map(node).collect(),
        edges: links.iter().map(edge).collect(),
        layout: FlowLayout::Grid,
        ..FlowOpenSpec::default()
    };
    drawn(spec, &[])
}

/// The rows of the map of `spec` once the user opened each card of `opened`.
fn drawn(spec: FlowOpenSpec, opened: &[&str]) -> Vec<String> {
    let mut store = FlowStore::new();
    let id = store.open("p", spec).unwrap();
    let mut session = store.get(id).unwrap().clone();
    let canvas = cards_canvas(AREA);
    let view = (usize::from(canvas.width), usize::from(canvas.height));
    let sizes = MapSizes {
        textwidth: 80,
        view,
        line_detour: 0,
    };
    let mut at = MapView::opening(&session);
    for card in opened {
        let _ = at.select(&mut session, card);
        let map = at.layout(&session, sizes);
        assert_eq!(map.selected().unwrap().id, *card);
        assert!(at.enter_group(&mut session, &map));
    }
    let map = at.layout(&session, sizes);
    let keys = [("q".to_owned(), "back".to_owned())];
    let frame = CardsFrame {
        title: "map",
        summary: &session.summary,
        keys: &keys,
        gliding: &[],
        moving: None,
        views: None,
        waiting: None,
    };
    let mut grid = CellGrid::new(AREA.width, AREA.height);
    let placement = at.placement(&map, view);
    render_cards(&map, placement, frame, AREA, &mut grid, &UiTheme::default());
    let text = |row| {
        let cell = |col| {
            grid.get(row, col)
                .map(|c| grid.resolve_grapheme(&c.grapheme))
        };
        let cells = (0..AREA.width).filter_map(cell);
        cells.collect::<String>().trim_end().to_owned()
    };
    (0..AREA.height).map(text).collect()
}

#[test]
fn a_dashed_line_goes_into_the_card_and_a_solid_one_out() {
    let cards = [("here", 1, 1), ("user", 0, 0), ("needed", 2, 2)];
    let rows = rows(&cards, &[("user", "here"), ("here", "needed")]);
    let shown = rows.join("\n");
    assert!(shown.contains("┗╍╍"), "{shown}");
    assert!(shown.contains("┗▸▎ here"), "{shown}");
    assert!(shown.contains("┓"), "{shown}");
    assert!(shown.contains("━▾"), "{shown}");
    let last = rows.last().unwrap();
    assert!(last.starts_with(" ╍╍ uses here  ━━ here uses "), "{last}");
}

#[test]
fn a_link_both_ways_has_both_lines() {
    let cards = [("here", 1, 1), ("both", 2, 0)];
    let shown = rows(&cards, &[("both", "here"), ("here", "both")]).join("\n");
    assert!(shown.contains(HEAD_RIGHT), "{shown}");
    assert!(shown.contains(HEAD_DOWN), "{shown}");
    assert!(shown.contains('╍') && shown.contains('━'), "{shown}");
}

#[test]
fn the_last_row_counts_linked_cards_off_the_screen() {
    let cards = [
        ("here", 0, 0),
        ("near", 1, 0),
        ("low", 0, 9),
        ("far", 9, 0),
        ("alone", 9, 9),
    ];
    let rows = rows(
        &cards,
        &[("low", "here"), ("here", "far"), ("here", "near")],
    );
    let last = rows.last().unwrap();
    assert!(last.contains("  +2 off screen "), "{last}");
    assert!(last.ends_with("q back"), "{last}");
}

#[test]
fn a_long_name_leaves_its_room_to_the_count() {
    let long = "a_part_with_a_name_that_takes_half_of_the_row";
    let rows = rows(
        &[(long, 0, 0), ("low", 0, 9), ("far", 9, 0)],
        &[("low", long), (long, "far")],
    );
    let last = rows.last().unwrap();
    let said = " ╍╍ uses it  ━━ it uses  +2 off screen ";
    assert!(last.starts_with(said), "{last}");
}

#[test]
fn a_line_never_crosses_a_card() {
    let cards: Vec<_> = (0..20).map(|n| (format!("c{n}"), n % 4, n / 4)).collect();
    let cards: Vec<_> = cards
        .iter()
        .map(|(id, x, y)| (id.as_str(), *x, *y))
        .collect();
    for here in 0..cards.len() {
        let mut order = cards.clone();
        order.swap(0, here);
        let id = order[0].0;
        let half = |n: usize| {
            if n.is_multiple_of(2) {
                (order[n].0, id)
            } else {
                (id, order[n].0)
            }
        };
        let links: Vec<_> = (1..order.len()).map(half).collect();
        let shown = rows(&order, &links).join("\n");
        for card in &cards {
            let title = format!("▎ {:<20}", card.0);
            assert!(shown.contains(title.trim_end()), "{shown}");
        }
    }
}

#[path = "modules_tests.rs"]
mod modules;
