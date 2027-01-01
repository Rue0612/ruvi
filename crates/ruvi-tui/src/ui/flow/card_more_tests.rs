use super::*;
use crate::ui::grid::Color;
use ruvi_core::flow::map::{MapBoxKind, MapPlacement};
use ruvi_core::flow::{FlowLayout, FlowNodeKind};
use ruvi_core::layout::Rect;

const RECT: Rect = Rect {
    row: 0,
    col: 0,
    width: 60,
    height: 15,
};

/// A map of 20 by 5 cards at `places`, seen from its cell `scroll`.
fn screen(places: &[(usize, usize)], scroll: (usize, usize)) -> Vec<String> {
    let boxes = places.iter().map(|&(x, y)| MapBox {
        id: format!("{x}-{y}"),
        title: String::new(),
        note: Vec::new(),
        body: Vec::new(),
        kind: MapBoxKind::Node(FlowNodeKind::Explain),
        x,
        y,
        width: 20,
        height: 5,
        selected: false,
        dimmed: false,
        row_end: None,
        is_label: false,
        mark: None,
        style: FlowStyle::Default,
        card: None,
    });
    let map = MapLayout {
        width: 200,
        height: 60,
        boxes: boxes.collect(),
        shape: FlowLayout::Around,
        ..MapLayout::default()
    };
    let canvas = Canvas {
        rect: RECT,
        placement: MapPlacement {
            scroll_x: scroll.0,
            scroll_y: scroll.1,
            ..MapPlacement::default()
        },
    };
    let mut grid = CellGrid::new(RECT.width, RECT.height);
    draw_more(&map, canvas, &mut grid, &UiTheme::default());
    (0..RECT.height).map(|r| grid.row_text(r)).collect()
}

#[test]
fn each_side_counts_its_own_cards() {
    let places = [(60, 20), (0, 20), (120, 20), (150, 0), (60, 0), (60, 40)];
    let rows = screen(&places, (40, 15));
    let find = |text: &str| rows.iter().position(|r| r.contains(text)).unwrap();
    assert_eq!(find("▴ 1 more"), 0);
    assert_eq!(find("▾ 1 more"), 14);
    assert!(rows[find("◂ 1 more")].starts_with(" ◂"));
    assert!(rows[find("2 more ▸")].trim_end().ends_with("2 more ▸"));
}

#[test]
fn nothing_is_said_when_every_card_shows() {
    let rows = screen(&[(0, 0), (40, 0)], (0, 0));
    assert!(rows.iter().all(|r| r.trim().is_empty()), "{rows:?}");
}

#[test]
fn a_notice_never_covers_a_card() {
    // The card on the right takes the rows in the middle.
    let rows = screen(&[(40, 5), (120, 5)], (0, 0));
    let row = rows.iter().position(|r| r.contains("1 more ▸")).unwrap();
    assert!(!(5..10).contains(&row), "{rows:?}");
}

/// A notice goes beside a line between cards, not over it.
#[test]
fn a_notice_does_not_cut_a_line() {
    let mut grid = CellGrid::new(RECT.width, RECT.height);
    let line = (Color::Reset, Color::Reset, CellModifiers::NONE);
    let middle = RECT.width / 2;
    put_text(&mut grid, (0, middle), "───", RECT.width, line);
    assert!(!is_blank(&grid, RECT, (middle - 4, 0), 4), "too near");
    assert!(is_blank(&grid, RECT, (middle - 5, 0), 4));
}
