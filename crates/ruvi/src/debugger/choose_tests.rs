use super::*;
use crate::debugger::cargo::Kind;

const TERM: (u16, u16) = (100, 28);

fn chooser(targets: usize) -> Chooser {
    let name = |i: usize| Target::for_test(&format!("program{i}"), Kind::Program);
    Chooser::new((1..=targets).map(name).collect())
}

fn screen(chooser: &Chooser, (cols, rows): (u16, u16)) -> String {
    let mut grid = CellGrid::new(cols, rows);
    chooser.draw(&mut grid, &UiTheme::default());
    let rows = (0..rows).map(|row| grid.row_text(row));
    rows.collect::<Vec<_>>().join("\n")
}

fn press(chooser: &mut Chooser, code: KeyCode) -> Choice {
    chooser.key(KeyPress::new(code, KeyModifiers::NONE), TERM)
}

#[test]
fn the_keys_choose_a_target() {
    let mut open = chooser(3);
    assert_eq!(press(&mut open, KeyCode::Char('j')), Choice::Open);
    assert_eq!(press(&mut open, KeyCode::Enter), Choice::Chosen(1));
    assert_eq!(press(&mut open, KeyCode::Char('3')), Choice::Chosen(2));
    assert_eq!(press(&mut open, KeyCode::Char('4')), Choice::Open);
    assert_eq!(press(&mut open, KeyCode::Char('0')), Choice::Open);
    assert_eq!(press(&mut open, KeyCode::Esc), Choice::Cancelled);
    let shown = screen(&open, TERM);
    assert!(shown.contains("program2") && shown.contains("Enter choose"));
}

#[test]
fn a_long_list_scrolls_and_takes_clicks() {
    let mut open = chooser(40);
    press(&mut open, KeyCode::Char('G'));
    let shown = screen(&open, TERM);
    assert!(shown.contains("program40") && shown.contains("of 40") && !shown.contains("program2 "));
    let (area, targets) = open.area(TERM).unwrap();
    let click = |row| MouseEvent {
        kind: MouseKind::Down(MouseButton::Left),
        column: area.col,
        row,
        modifiers: ruvi_tui::ui::KeyModifiers::NONE,
    };
    let last = targets.row + targets.height - 1;
    assert_eq!(open.mouse(click(last), TERM), Choice::Chosen(39));
    assert_eq!(open.mouse(click(last + 1), TERM), Choice::Open);
}

#[test]
fn a_small_screen_says_what_it_can() {
    assert!(screen(&chooser(3), (40, 8)).contains(TITLE));
}
