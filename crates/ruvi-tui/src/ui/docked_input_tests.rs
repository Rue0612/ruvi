//! Tests for the docked input renderer, mostly at narrow widths.

use ruvi_core::layout::Rect;
use ruvi_core::text_input::TextInput;

use super::{DockedInputView, INPUT_MAX_ROWS, docked_input_rows, render_docked_input};
use crate::ui::PluginRole;
use crate::ui::grid::CellGrid;
use crate::ui::render::UiTheme;

fn view<'a>(input: &'a TextInput, prompt: &'a str) -> DockedInputView<'a> {
    DockedInputView {
        subject: None,
        notes: &[],
        warnings: &[],
        prompt,
        placeholder: "Ask",
        input,
        focused: true,
    }
}

fn draw(input: &TextInput, prompt: &str, width: u16) -> (Vec<String>, Option<(u16, u16)>) {
    let v = view(input, prompt);
    let height = docked_input_rows(&v, width);
    let mut grid = CellGrid::new(width, height);
    let area = Rect {
        row: 0,
        col: 0,
        width,
        height,
    };
    let cursor = render_docked_input(&v, area, &mut grid, &UiTheme::default());
    ((0..height).map(|r| grid.row_text(r)).collect(), cursor)
}

fn typed(text: &str) -> TextInput {
    let mut input = TextInput::default();
    input.insert(text);
    input
}

/// An empty box is one row with the prompt and the placeholder.
#[test]
fn empty_box_shows_prompt_and_placeholder() {
    let (rows, cursor) = draw(&TextInput::default(), "> ", 10);
    assert_eq!(rows, ["> Ask"]);
    assert_eq!(cursor, Some((0, 2)));
}

/// At a narrow width the text wraps under the prompt and the box grows;
/// a wide character never splits across rows.
#[test]
fn narrow_width_wraps_and_grows() {
    let (rows, cursor) = draw(&typed("ab界cd"), "> ", 5);
    assert_eq!(rows, ["> ab", "  界c", "  d"]);
    assert_eq!(cursor, Some((2, 3)));
}

/// Past the max rows the box stops growing and scrolls to the cursor.
#[test]
fn long_text_scrolls_at_max_rows() {
    let text = (0..20)
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let (rows, cursor) = draw(&typed(&text), "> ", 10);
    assert_eq!(rows.len(), usize::from(INPUT_MAX_ROWS));
    assert_eq!(rows.last().map(String::as_str), Some("  19"));
    assert_eq!(cursor, Some((INPUT_MAX_ROWS - 1, 4)));
}

/// A prompt wider than the screen still leaves a column for the text, and
/// a one-column screen draws without panicking.
#[test]
fn prompt_wider_than_the_screen() {
    let (rows, _) = draw(&typed("x"), "a very long prompt", 4);
    assert_eq!(rows[0], "a vx");
    let (rows, _) = draw(&typed("xyz"), "> ", 1);
    assert_eq!(rows.len(), 4, "x, y, z and the cursor after them");
}

#[test]
fn invisible_characters_show_their_code() {
    let (rows, cursor) = draw(&typed("a\u{200B}b"), "> ", 20);
    assert_eq!(rows[0], "> a<U+200B>b");
    assert_eq!(cursor, Some((0, 12)));
}

#[test]
fn notes_and_then_warnings_go_under_the_text() {
    let input = typed("look");
    let notes = ["a.png · PNG".to_owned()];
    let warnings = ["b.png · not sent: no such file".to_owned()];
    let v = DockedInputView {
        notes: &notes,
        warnings: &warnings,
        ..view(&input, "> ")
    };
    let (width, height) = (40, docked_input_rows(&v, 40));
    assert_eq!(height, 3);
    let mut grid = CellGrid::new(width, height);
    let area = Rect {
        row: 0,
        col: 0,
        width,
        height,
    };
    let theme = UiTheme::default();
    let cursor = render_docked_input(&v, area, &mut grid, &theme);
    assert_eq!(cursor, Some((0, 6)));
    for (row, text, role) in [
        (1, "  a.png · PNG", PluginRole::Muted),
        (2, "  b.png · not sent: no such file", PluginRole::Warn),
    ] {
        assert_eq!(grid.row_text(row), text);
        assert_eq!(grid.get(row, 2).unwrap().fg, theme.plugin_fg(role));
    }
}
