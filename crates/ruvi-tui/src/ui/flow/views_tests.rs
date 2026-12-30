use ruvi_core::flow::FlowSpan;

use super::*;

const NARROW: u16 = 60;

fn names(shown: FlowLayout) -> ViewNames {
    let views = [
        (FlowLayout::Around, "Teams".to_owned()),
        (FlowLayout::Columns, "Board".to_owned()),
        (FlowLayout::Stages, "Timeline".to_owned()),
    ];
    ViewNames {
        views: views.to_vec(),
        shown,
        key: "Tab".to_owned(),
    }
}

/// The first row, `width` columns wide, inside team `trail`.
fn row(width: u16, trail: &[&str], count: usize) -> (String, CellGrid) {
    let map = MapLayout {
        trail: trail.iter().map(|&step| step.to_owned()).collect(),
        ..MapLayout::default()
    };
    let summary = [FlowSpan {
        text: "ruvi".to_owned(),
        ..FlowSpan::default()
    }];
    let frame = CardsFrame {
        title: "",
        summary: &summary,
        keys: &[],
        gliding: &[],
        moving: None,
        views: Some(&names(FlowLayout::Columns)),
        waiting: Some(&WaitingCards {
            count,
            key: "Ctrl-n".to_owned(),
        }),
    };
    let mut grid = CellGrid::new(width, 1);
    draw_first_row(&map, frame, area(width), &mut grid, &UiTheme::default());
    let cells = (0..width).filter_map(|col| grid.get(0, col));
    let text = cells.map(|cell| grid.resolve_grapheme(&cell.grapheme).to_owned());
    (text.collect(), grid)
}

const fn area(width: u16) -> Rect {
    Rect {
        row: 0,
        col: 0,
        width,
        height: 1,
    }
}

#[test]
fn the_first_row_has_the_way_what_waits_and_the_views() {
    let (text, grid) = row(100, &["ruvi", "Search"], 1);
    assert!(
        text.starts_with(" ruvi › Search  ▲ 1 needs you Ctrl-n  "),
        "{text}"
    );
    assert!(
        text.trim_end().ends_with(" Teams  ▎Board   Timeline  Tab"),
        "{text}"
    );
    let theme = UiTheme::default();
    let at = text.split('▎').next().unwrap().width();
    let bg = |col: usize| grid.get(0, u16::try_from(col).unwrap()).unwrap().bg;
    assert_eq!((bg(at), bg(at - 2)), (theme.map.selected_bg, theme.bg));
}

#[test]
fn nothing_waiting_says_nothing() {
    let (text, _) = row(100, &["ruvi", "Search"], 0);
    assert!(!text.contains(WAITS));
    assert!(row(100, &[], 3).0.starts_with(" ruvi  ▲ 3 need you Ctrl-n"));
}

#[test]
fn a_narrow_row_keeps_what_waits_and_cuts_the_way() {
    let (text, _) = row(NARROW, &["ruvi", "Search"], 1);
    assert!(text.starts_with(" ruvi › Search  ▲ 1 "), "{text}");
    assert!(text.contains("Timeline  Tab"), "{text}");
    let (text, _) = row(NARROW, &["ruvi", "A team with a long name"], 1);
    assert!(text.contains("▲ 1"), "{text}");
    // With less room only the view on screen has its name.
    let (text, _) = row(40, &["ruvi", "Search"], 1);
    assert!(
        text.contains("▎Board  Tab") && !text.contains("Teams"),
        "{text}"
    );
    for width in 0..30 {
        let _ = row(width, &["ruvi", "Search"], 12);
    }
}

#[test]
fn a_click_on_a_name_finds_its_view() {
    let names = names(FlowLayout::Columns);
    let (text, _) = row(100, &[], 0);
    let hit = |name: &str, row| {
        let col = text.split(name).next().unwrap().width();
        hit_test_views(&names, area(100), (u16::try_from(col).unwrap(), row))
    };
    assert_eq!(hit("Teams", 0), Some(FlowLayout::Around));
    assert_eq!(hit("Board", 0), Some(FlowLayout::Columns));
    assert_eq!(hit("Timeline", 0), Some(FlowLayout::Stages));
    assert_eq!((hit("Tab", 0), hit("Teams", 1)), (None, None));
}
