use ruvi_core::text_input::TextInput;

use super::*;
use crate::ui::docked_input::{DockedInputView, docked_input_rows, render_docked_input};

fn draw(name: &str, width: u16) -> (Vec<String>, Option<(u16, u16)>) {
    let line = SubjectLine {
        label: "GOAL".to_owned(),
        text: name.to_owned(),
        without: "all of it".to_owned(),
    };
    let input = TextInput::default();
    let view = DockedInputView {
        prompt: "> ",
        placeholder: "Ask",
        input: &input,
        focused: true,
        notes: &[],
        warnings: &[],
        subject: Some(&line),
    };
    let height = docked_input_rows(&view, width);
    let mut grid = CellGrid::new(width, height);
    let area = Rect {
        row: 0,
        col: 0,
        width,
        height,
    };
    let cursor = render_docked_input(&view, area, &mut grid, &UiTheme::default());
    ((0..height).map(|r| grid.row_text(r)).collect(), cursor)
}

#[test]
fn the_line_is_over_the_box_with_the_key_that_drops_it() {
    let (rows, cursor) = draw("Save faster", 50);
    assert_eq!(
        rows,
        ["▎ About GOAL Save faster      Backspace all of it", "> Ask"]
    );
    assert_eq!(cursor, Some((1, 2)));
}

#[test]
fn without_room_the_key_goes_first_and_then_the_name_is_cut() {
    assert_eq!(draw("Save faster", 30).0[0], "▎ About GOAL Save faster");
    assert_eq!(draw("Save faster", 20).0[0], "▎ About GOAL Save …");
    assert_eq!(draw("Save faster", 1).0[0], "▎");
}

/// Plugin text can't hide what it says.
#[test]
fn hidden_characters_show() {
    assert!(draw("a\u{200b}b", 60).0[0].contains("a<U+200B>b"));
}
