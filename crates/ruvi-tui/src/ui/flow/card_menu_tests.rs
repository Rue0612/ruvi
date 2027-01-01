use super::*;
use ruvi_core::flow::map::MapBoxKind;
use ruvi_core::flow::{FlowLayout, FlowNodeKind, map::MapBox};

const AREA: Rect = Rect {
    row: 1,
    col: 0,
    width: 100,
    height: 25,
};

/// A map of the size of the view with one card at `(x, y)`.
fn map(x: usize, y: usize) -> MapLayout {
    let card = MapBox {
        id: "a".to_owned(),
        title: "claude-6".to_owned(),
        note: Vec::new(),
        body: Vec::new(),
        kind: MapBoxKind::Node(FlowNodeKind::Explain),
        x,
        y,
        width: 30,
        height: 4,
        selected: true,
        dimmed: false,
        row_end: None,
        is_label: false,
        mark: None,
        style: ruvi_core::flow::FlowStyle::Default,
        card: None,
    };
    MapLayout {
        width: 100,
        height: 23,
        boxes: vec![card],
        shape: FlowLayout::Around,
        ..MapLayout::default()
    }
}

fn menu(count: usize) -> CardMenu {
    let row = |n: usize| CardMenuRow {
        action: format!("act{n}"),
        label: format!("Do thing {n}"),
        key: (n > 0).then(|| char::from_digit(u32::try_from(n).unwrap(), 36).unwrap()),
        section: None,
    };
    CardMenu {
        node: "a".to_owned(),
        title: "claude-6".to_owned(),
        rows: (0..count).map(row).collect(),
        selected: 0,
    }
}

fn draw(menu: &CardMenu, map: &MapLayout, area: Rect) -> Vec<String> {
    let mut grid = CellGrid::new(100, 28);
    let theme = UiTheme::default();
    let placed = (map, MapPlacement::default());
    render_card_menu(menu, placed, "<CR>", area, &mut grid, &theme);
    (0..28).map(|r| grid.row_text(r)).collect()
}

fn row_with(rows: &[String], text: &str) -> usize {
    rows.iter().position(|r| r.contains(text)).unwrap()
}

#[test]
fn it_opens_under_its_card_at_the_same_right_edge() {
    let rows = draw(&menu(3), &map(68, 0), AREA);
    // The card ends on row 5 of the screen, then one empty row.
    assert_eq!(row_with(&rows, "claude-6"), 7);
    assert!(rows[8].contains("▎ ⏎  Do thing 0"), "{}", rows[8]);
    assert!(rows.iter().all(|r| !r.contains('❯') && !r.contains('│')));
    // Its right side, two blank columns included, is the card's.
    let end = rows[8].trim_end().chars().count();
    assert_eq!(end, 96);
}

#[test]
fn near_the_bottom_it_opens_above_its_card() {
    let rows = draw(&menu(3), &map(0, 18), AREA);
    assert!(row_with(&rows, "claude-6") < 18, "{rows:?}");
}

#[test]
fn a_click_finds_the_line_drawn_there() {
    let (menu, map) = (menu(3), map(68, 0));
    let rows = draw(&menu, &map, AREA);
    let row = u16::try_from(row_with(&rows, "Do thing 2")).unwrap();
    let placed = (&map, MapPlacement::default());
    let hit = |at| hit_test_card_menu(&menu, placed, "<CR>", AREA, at);
    assert_eq!(hit((90, row)), CardMenuHit::Row(2));
    assert_eq!(hit((90, row + 1)), CardMenuHit::Outside);
    // The title's row.
    assert_eq!(hit((90, row - 3)), CardMenuHit::Border);
    assert_eq!(hit((10, row)), CardMenuHit::Outside);
}

#[test]
fn a_menu_taller_than_the_map_scrolls_with_its_selection() {
    let short = Rect { height: 8, ..AREA };
    let mut menu = menu(8);
    menu.selected = 7;
    let rows = draw(&menu, &map(0, 0), short);
    assert!(rows.iter().any(|r| r.contains("7  Do thing 7")), "{rows:?}");
    assert!(rows.iter().any(|r| r.contains(" of 8")), "{rows:?}");
    assert!(!rows.iter().any(|r| r.contains("Do thing 0")));
}

#[test]
fn a_tiny_screen_draws_nothing_and_does_not_panic() {
    for (width, height) in [(3, 25), (100, 3), (0, 0)] {
        let tiny = Rect {
            width,
            height,
            ..AREA
        };
        let rows = draw(&menu(3), &map(0, 0), tiny);
        assert!(rows.iter().all(|r| r.trim().is_empty()), "{width}x{height}");
    }
}

#[test]
fn a_heading_is_over_its_actions_and_does_nothing() {
    let (mut menu, map) = (menu(4), map(68, 0));
    for row in &mut menu.rows[2..] {
        row.section = Some("The goal: More languages".to_owned());
    }
    let rows = draw(&menu, &map, AREA);
    let heading = row_with(&rows, "The goal: More languages");
    assert_eq!(heading, row_with(&rows, "Do thing 1") + 2);
    assert_eq!(heading + 1, row_with(&rows, "Do thing 2"));
    let placed = (&map, MapPlacement::default());
    let hit = |row: usize| {
        let at = (80, u16::try_from(row).unwrap());
        hit_test_card_menu(&menu, placed, "<CR>", AREA, at)
    };
    assert_eq!(hit(heading), CardMenuHit::Border);
    assert_eq!(hit(heading - 1), CardMenuHit::Border);
    assert_eq!(hit(heading + 1), CardMenuHit::Row(2));
}

#[test]
fn the_selected_line_has_the_cursor_and_another_background() {
    let (mut menu, map) = (menu(3), map(68, 0));
    menu.selected = 1;
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(100, 28);
    render_card_menu(
        &menu,
        (&map, MapPlacement::default()),
        "<CR>",
        AREA,
        &mut grid,
        &theme,
    );
    let (row, col) = grid.cursor_pos().unwrap();
    assert!(grid.row_text(row).contains("1  Do thing 1"));
    assert_eq!(grid.get(row, col).unwrap().bg, theme.dialog_selected_bg);
    assert_eq!(grid.get(row - 1, col).unwrap().bg, theme.block_bg());
}

#[test]
fn selected_card_menu_row_carries_marked_and_reverses_only_under_no_color() {
    let (mut menu, map) = (menu(3), map(68, 0));
    menu.selected = 1;
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(100, 28);
    render_card_menu(
        &menu,
        (&map, MapPlacement::default()),
        "<CR>",
        AREA,
        &mut grid,
        &theme,
    );
    let (row, col) = grid.cursor_pos().unwrap();
    let span_len = u16::try_from("1  Do thing 1".len()).unwrap();
    for offset in 0..span_len {
        let cell = grid.get(row, col + offset).unwrap();
        assert!(
            cell.modifiers.contains(CellModifiers::MARKED),
            "selected card menu cell at col {} missing MARKED",
            col + offset
        );
    }
    assert!(
        !grid
            .get(row - 1, col)
            .unwrap()
            .modifiers
            .contains(CellModifiers::MARKED)
    );

    let mut no_color = crate::tui::terminal::FrameSerializer::with_no_color(true);
    let nc_out = String::from_utf8(no_color.serialize(&grid).to_vec()).unwrap();
    assert!(nc_out.contains("\x1b[7m") || nc_out.contains(";7m"));

    let mut color = crate::tui::terminal::FrameSerializer::with_no_color(false);
    let color_out = String::from_utf8(color.serialize(&grid).to_vec()).unwrap();
    assert!(!color_out.contains("\x1b[7m") && !color_out.contains(";7m"));
}
