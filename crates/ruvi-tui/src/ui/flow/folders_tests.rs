use ruvi_core::flow::map::{MapLayout, MapPlacement, MapSizes, MapView};
use ruvi_core::flow::{
    FlowCardState, FlowColumnState, FlowEdgeState, FlowLayout, FlowNodeKind, FlowNodeState,
    FlowOpenSpec, FlowStore, FlowStyle, FlowTarget,
};
use ruvi_core::layout::Rect;

use crate::ui::flow::{CardsFrame, cards_canvas, hit_test_cards, render_cards};
use crate::ui::grid::CellGrid;
use crate::ui::render::UiTheme;

fn node(id: &str, title: &str, card: FlowCardState) -> FlowNodeState {
    FlowNodeState {
        id: id.to_owned(),
        title: title.to_owned(),
        body: String::new(),
        kind: FlowNodeKind::Explain,
        target: FlowTarget::None,
        actions: Vec::new(),
        group: None,
        tags: Vec::new(),
        card: Some(card),
    }
}

fn folder(id: &str, title: &str) -> FlowNodeState {
    let card = FlowCardState {
        label: id.to_owned(),
        ..FlowCardState::default()
    };
    node(id, title, card)
}

fn spec(active: &str) -> FlowOpenSpec {
    let decision = FlowCardState {
        label: "0007".to_owned(),
        folder: Some("Decisions".to_owned()),
        ..FlowCardState::default()
    };
    let task = FlowCardState {
        folder: Some("v1".to_owned()),
        stage: Some("Now".to_owned()),
        ..FlowCardState::default()
    };
    FlowOpenSpec {
        nodes: vec![
            folder("v0", "5 of 5"),
            folder("v1", "3 of 9"),
            folder("Decisions", "7 ADRs"),
            node("task", "Ignore accents", task),
            node("adr", "Histories expire", decision),
        ],
        edges: vec![FlowEdgeState {
            from: "v0".to_owned(),
            to: "v1".to_owned(),
            label: None,
            tags: Vec::new(),
            style: FlowStyle::Default,
        }],
        active: Some(active.to_owned()),
        layout: FlowLayout::Stages,
        stages: vec![FlowColumnState {
            label: "Now".to_owned(),
            style: FlowStyle::Default,
        }],
        folders: ["v0", "v1", "Decisions"].map(str::to_owned).to_vec(),
        ..FlowOpenSpec::default()
    }
}

fn draw(active: &str, width: u16) -> (Vec<String>, MapLayout, MapPlacement, Rect) {
    let mut store = FlowStore::new();
    let id = store.open("plan", spec(active)).unwrap();
    let session = store.get(id).unwrap();
    let area = Rect {
        row: 0,
        col: 0,
        width,
        height: 24,
    };
    let canvas = cards_canvas(area);
    let size = (usize::from(canvas.width), usize::from(canvas.height));
    let sizes = MapSizes {
        textwidth: 80,
        view: size,
        line_detour: 30,
    };
    let view = MapView::opening(session);
    let map = view.layout(session, sizes);
    let placement = view.placement(&map, size);
    let mut grid = CellGrid::new(area.width, area.height);
    let frame = CardsFrame {
        views: None,
        waiting: None,
        moving: None,
        gliding: &[],
        title: "Plan",
        summary: &[],
        keys: &[],
    };
    render_cards(&map, placement, frame, area, &mut grid, &UiTheme::default());
    let line = |row| {
        let cells = (0..area.width).filter_map(|col| grid.get(row, col));
        cells
            .map(|cell| grid.resolve_grapheme(&cell.grapheme).to_owned())
            .collect::<String>()
    };
    ((0..area.height).map(line).collect(), map, placement, area)
}

#[test]
fn a_line_joins_the_folders_and_another_meets_the_open_one() {
    let (lines, map, ..) = draw("task", 70);
    assert!(lines[2].contains("v0") && lines[2].contains("v1"));
    assert!(lines[2].contains("Decisions"));
    let row: Vec<char> = lines[3].chars().collect();
    let [v0, v1, decisions] = &map.folders.boxes[..] else {
        panic!("three folders");
    };
    assert_eq!(row[v0.x + v0.width], '─');
    assert_eq!(row[v1.x + v1.width], ' ');
    let under: Vec<char> = lines[4].chars().collect();
    assert_eq!(under[v1.x], '┻');
    assert_eq!(under[v1.x + v1.width - 1], '┻');
    assert_eq!((under[v0.x], under[decisions.x]), ('━', '━'));
    assert!(lines[6].contains("Now 1"));
}

#[test]
fn the_cards_of_a_list_take_one_row_each() {
    let (lines, ..) = draw("adr", 70);
    assert!(lines[6].contains("Decisions 1"));
    assert!(lines.iter().any(|l| l.contains("0007 Histories expire")));
}

#[test]
fn a_folder_off_the_screen_is_named_over_the_others() {
    let (lines, ..) = draw("task", 32);
    assert!(lines[1].ends_with("Decisions ▸ "), "{:?}", lines[1]);
}

#[test]
fn a_click_finds_the_folder_under_it() {
    let (_, map, placement, area) = draw("task", 70);
    let decisions = &map.folders.boxes[2];
    let col = u16::try_from(decisions.x + 1).unwrap();
    let at = |row| hit_test_cards(&map, placement, area, (col, row));
    assert_eq!((at(2), at(3)), (Some("Decisions"), Some("Decisions")));
    assert_eq!((at(1), at(4)), (None, None));
}
