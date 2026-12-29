use super::*;
use crate::ui::flow::{CardsFrame, cards_canvas, hit_test_cards, render_cards};
use ruvi_core::flow::map::{MapSizes, MapView};
use ruvi_core::flow::{
    FlowCardState, FlowColumnState, FlowNodeKind, FlowNodeState, FlowOpenSpec, FlowSession,
    FlowSpan, FlowStore, FlowTarget,
};

const WIDE: Rect = Rect {
    row: 1,
    col: 0,
    width: 130,
    height: 26,
};

fn span(text: &str) -> FlowSpan {
    FlowSpan {
        text: text.to_owned(),
        style: FlowStyle::Muted,
        ..FlowSpan::default()
    }
}

fn node(id: &str, title: &str, column: &str) -> FlowNodeState {
    FlowNodeState {
        id: id.to_owned(),
        title: title.to_owned(),
        body: String::new(),
        kind: FlowNodeKind::Explain,
        target: FlowTarget::None,
        actions: Vec::new(),
        group: Some(column.to_owned()),
        tags: Vec::new(),
        card: Some(FlowCardState {
            label: id.to_owned(),
            status: Some(span("12 min")),
            lines: vec![vec![span("rue with claude-2")]],
            ..FlowCardState::default()
        }),
    }
}

fn board(nodes: Vec<FlowNodeState>) -> FlowSession {
    let columns = ["Waits", "Free", "Doing", "Needs you", "Done"].map(|label| FlowColumnState {
        label: label.to_owned(),
        style: match label {
            "Needs you" => FlowStyle::Warn,
            _ => FlowStyle::Default,
        },
    });
    let spec = FlowOpenSpec {
        nodes,
        layout: FlowLayout::Columns,
        columns: columns.to_vec(),
        summary: vec![span("2 agents working")],
        ..FlowOpenSpec::default()
    };
    let mut store = FlowStore::new();
    let id = store.open("plan", spec).unwrap();
    store.get(id).unwrap().clone()
}

fn plan() -> FlowSession {
    board(vec![
        node("T1", "Review to PR", "Doing"),
        node("T2", "GitHub plugin", "Waits"),
        node("T3", "Files as tabs", "Done"),
    ])
}

struct Drawn {
    lines: Vec<String>,
    grid: CellGrid,
    map: MapLayout,
    placement: MapPlacement,
}

fn draw(session: &FlowSession, view: &MapView, area: Rect) -> Drawn {
    let canvas = cards_canvas(area);
    let size = (usize::from(canvas.width), usize::from(canvas.height));
    let sizes = MapSizes {
        textwidth: 80,
        view: size,
        line_detour: 30,
    };
    let map = view.layout(session, sizes);
    let placement = view.placement(&map, size);
    let mut grid = CellGrid::new(area.width, area.row + area.height);
    let frame = CardsFrame {
        views: Some(&keys()),
        gliding: &[],
        title: &session.title,
        summary: &session.summary,
        keys: &[],
    };
    render_cards(&map, placement, frame, area, &mut grid, &UiTheme::default());
    let line = |row| {
        let cells = (0..area.width).filter_map(|col| grid.get(row, col));
        cells
            .map(|cell| grid.resolve_grapheme(&cell.grapheme).to_owned())
            .collect::<String>()
    };
    let lines = (0..area.row + area.height).map(line).collect();
    Drawn {
        lines,
        grid,
        map,
        placement,
    }
}

fn keys() -> ViewKeys {
    ViewKeys {
        map: "m".to_owned(),
        board: "b".to_owned(),
    }
}

/// The column where `text` starts in `line`.
fn at(line: &str, text: &str) -> u16 {
    let before = line.split(text).next().unwrap();
    assert!(before.len() < line.len(), "no {text:?} in {line:?}");
    u16::try_from(before.width()).unwrap()
}

#[test]
fn a_board_has_headings_with_counts_over_the_cards() {
    let session = plan();
    let drawn = draw(&session, &MapView::opening(&session), WIDE);
    let theme = UiTheme::default();
    let head = &drawn.lines[3];
    for (text, col) in [
        ("Waits 1", 0),
        ("Free 0", 26),
        ("Doing 1", 52),
        ("Needs you 0", 78),
        ("Done 1", 104),
    ] {
        assert_eq!(at(head, text), col, "{text}");
    }
    let warn = text_color(FlowStyle::Warn, &theme);
    assert_eq!(drawn.grid.get(3, 78).unwrap().fg, warn);
    assert!(drawn.lines[4].starts_with(&RULE.repeat(25)));
    // The number and the time, the title, then the line under it.
    assert_eq!(at(&drawn.lines[6], "T1"), 53);
    assert_eq!(at(&drawn.lines[6], "12 min"), 18);
    assert_eq!(at(&drawn.lines[7], "Review to PR"), 53);
    assert_eq!(at(&drawn.lines[8], "rue with claude-2"), 1);
}

#[test]
fn a_column_off_the_screen_leaves_its_name_and_count_on_top() {
    let session = plan();
    let area = Rect { width: 88, ..WIDE };
    let mut view = MapView::opening(&session);
    let drawn = draw(&session, &view, area);
    assert!(drawn.lines[1].contains("Done 1 ▸"), "{}", drawn.lines[1]);
    view.selected = Some("T3".to_owned());
    let drawn = draw(&session, &view, area);
    assert!(drawn.lines[1].contains("◂ Waits 1"), "{}", drawn.lines[1]);
    assert!(drawn.lines[1].contains(" 2 agents working"));
}

#[test]
fn headings_stay_while_the_cards_scroll_under_them() {
    let nodes = (0..12).map(|n| node(&format!("T{n}"), "A task", "Doing"));
    let session = board(nodes.collect());
    let mut view = MapView::opening(&session);
    let drawn = draw(&session, &view, WIDE);
    assert!(drawn.lines[4].contains("─ ▾ 7"), "{}", drawn.lines[4]);
    view.selected = Some("T6".to_owned());
    let drawn = draw(&session, &view, WIDE);
    assert!(drawn.lines[3].contains("Doing 12"));
    assert!(drawn.lines[4].contains("▴ 4 ▾ 3"), "{}", drawn.lines[4]);
    // The card under a heading takes no click; the one below it does.
    let hit = |row| hit_test_cards(&drawn.map, drawn.placement, WIDE, (55, row));
    assert_eq!((hit(3), hit(4)), (None, None));
    let row = drawn.lines.iter().position(|l| l.contains("T6"));
    assert_eq!(hit(u16::try_from(row.unwrap()).unwrap()), Some("T6"));
}

#[test]
fn the_switch_shows_and_takes_clicks_on_both_views() {
    let session = plan();
    let drawn = draw(&session, &MapView::opening(&session), WIDE);
    let first = &drawn.lines[1];
    let (map, board) = (at(first, "m Map"), at(first, "b Board"));
    let hit = |col, row| hit_test_views(&keys(), WIDE, (col, row));
    assert_eq!(hit(map + 2, 1), Some(FlowLayout::Around));
    assert_eq!(hit(board, 1), Some(FlowLayout::Columns));
    assert_eq!((hit(map - 2, 1), hit(board, 2)), (None, None));
    // The one on screen has the look of a selected card.
    let theme = UiTheme::default();
    let bg = |col| drawn.grid.get(1, col).unwrap().bg;
    assert_eq!((bg(board), bg(map)), (theme.map.selected_bg, theme.bg));
}

#[test]
fn a_board_in_a_tiny_area_does_not_panic() {
    let session = plan();
    for (width, height) in [(1, 1), (3, 2), (12, 4), (20, 3)] {
        let area = Rect {
            width,
            height,
            ..WIDE
        };
        let _ = draw(&session, &MapView::opening(&session), area);
    }
}
