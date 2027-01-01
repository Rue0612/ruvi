use ruvi_core::flow::map::{MapBox, MapBoxKind, MapPlacement};
use ruvi_core::flow::{FlowBorder, FlowCardState, FlowSpan, FlowStyle};
use ruvi_core::layout::Rect;

use crate::ui::flow::cards::{CardPlace, draw_card};
use crate::ui::flow::map::Canvas;
use crate::ui::grid::CellGrid;
use crate::ui::render::UiTheme;

/// The rows of the screen with a folder with no label on its first ones, and
/// one more under it.
fn rows(height: u16, lines: &[&str]) -> Vec<String> {
    const WIDTH: u16 = 20;
    let line = |text: &&str| {
        let text = (*text).to_owned();
        vec![FlowSpan {
            text,
            ..FlowSpan::default()
        }]
    };
    let card = FlowCardState {
        border: FlowBorder::Folder,
        lines: lines.iter().map(line).collect(),
        ..FlowCardState::default()
    };
    let folder = MapBox {
        id: "folder".to_owned(),
        title: "Screens".to_owned(),
        note: Vec::new(),
        mark: None,
        style: FlowStyle::Default,
        body: Vec::new(),
        row_end: None,
        kind: MapBoxKind::Beside,
        x: 0,
        y: 0,
        width: usize::from(WIDTH),
        height: usize::from(height),
        selected: false,
        dimmed: false,
        is_label: false,
        card: Some(card),
    };
    let mut grid = CellGrid::new(WIDTH, height + 1);
    let rect = Rect {
        row: 0,
        col: 0,
        width: WIDTH,
        height: height + 1,
    };
    let placement = MapPlacement::at((0, 0));
    let canvas = Canvas { rect, placement };
    let theme = UiTheme::default();
    draw_card((&folder, CardPlace::Map), canvas, &mut grid, &theme);
    let rows = (0..=height).map(|row| grid.row_text(row).trim().to_owned());
    rows.collect()
}

#[test]
fn the_lines_of_a_folder_with_no_label_stay_in_it() {
    assert_eq!(rows(4, &["one", "two"]), ["", "Screens", "one", "two", ""]);
    let drawn = rows(6, &["one", "two", "three", "four"]);
    assert_eq!(drawn, ["", "Screens", "one", "two", "three", "four", ""]);
}

#[test]
fn a_folder_with_room_has_its_title_in_the_middle() {
    assert_eq!(rows(4, &[]), ["", "", "Screens", "", ""]);
    assert_eq!(rows(4, &["one"]), ["", "", "Screens", "one", ""]);
}
