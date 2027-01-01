//! A question in a chat too narrow for one row per answer.

use super::*;

fn rows(grid: &CellGrid) -> Vec<String> {
    let rows = (0..12).map(|r| grid.row_text(r).trim_end().to_owned());
    rows.collect()
}

#[test]
fn every_row_of_the_chosen_answer_is_filled() {
    let theme = UiTheme::default();
    let state = ChatCardState::Choosing(1);
    let grid = card_in(ChatBlockKind::Permission, 14, state, &theme);
    let rows = rows(&grid);
    let at = rows.iter().position(|r| r == "▎ y  Allow").unwrap();
    assert_eq!(rows[at + 1], "▎    once");
    for row in [at, at + 1] {
        let row = u16::try_from(row).unwrap();
        for col in [1, 13] {
            assert_eq!(grid.get(row, col).unwrap().bg, theme.dialog_selected_bg);
        }
        let letter = grid.get(row, 5).unwrap();
        assert!(letter.modifiers.contains(CellModifiers::BOLD));
    }
}

#[test]
fn what_to_do_first_is_said_in_few_cells() {
    let theme = UiTheme::default();
    for (width, said) in [
        (40, "Read it from the top to answer"),
        (20, "Read it all"),
        (14, "Read it all"),
        (11, "Widen"),
    ] {
        let grid = card_in(
            ChatBlockKind::Question,
            width,
            ChatCardState::Unread,
            &theme,
        );
        let rows = rows(&grid);
        assert!(rows.contains(&format!("▎ {said}")), "{width}: {rows:?}");
    }
}
