use super::*;

const AREA: Rect = Rect {
    row: 1,
    col: 2,
    width: 20,
    height: 3,
};

fn draw(text: &str, change: impl FnOnce(&mut FileText<'_>)) -> CellGrid {
    let text = Rope::from_str(text);
    let mut file = FileText {
        text: &text,
        colors: &[(0, 2, HighlightGroup::Keyword)],
        top: 0,
        marked: None,
        tabstop: 4,
    };
    change(&mut file);
    let mut grid = CellGrid::new(24, 5);
    draw_file_text(&mut grid, AREA, &file, &UiTheme::default());
    grid
}

#[test]
fn numbers_colors_and_marks_the_lines_inside_the_area() {
    let theme = UiTheme::default();
    let grid = draw("fn a\n\tb\nc\nd\n", |file| file.marked = Some(1));
    assert_eq!(grid.row_text(0).trim(), "");
    assert_eq!(grid.row_text(1).trim_end(), "    1  fn a");
    assert_eq!(grid.row_text(2).trim_end(), "    2      b");
    assert_eq!(grid.row_text(3).trim_end(), "    3  c");
    assert_eq!(grid.row_text(4).trim(), "");
    let keyword = theme.syntax.get(HighlightGroup::Keyword).unwrap();
    assert_eq!(Some(grid.get(1, 7).unwrap().fg), keyword.fg);
    assert_eq!(grid.get(1, 10).unwrap().fg, theme.fg);
    assert_eq!(grid.get(2, 2).unwrap().bg, theme.cursorline_bg);
    assert_eq!(grid.get(1, 2).unwrap().bg, theme.float_bg);
}

#[test]
fn starts_at_the_top_line_and_ends_with_the_text() {
    let grid = draw("a\nb\nc\n", |file| file.top = 2);
    assert_eq!(grid.row_text(1).trim_end(), "    3  c");
    assert_eq!(grid.row_text(2).trim(), "");
    assert_eq!(file_text_lines(&Rope::from_str("a\nb\n")), 2);
    assert_eq!(file_text_lines(&Rope::from_str("a\nb")), 2);
    assert_eq!(file_text_lines(&Rope::from_str("")), 1);
}

#[test]
fn a_long_line_is_cut_and_hidden_characters_show_their_code() {
    let grid = draw(
        "exactly 14 col\n0123456789abcdef\nwide 日本語日本語\n",
        |_| {},
    );
    assert_eq!(grid.row_text(1).trim_end(), "    1  exactly 14 col");
    assert_eq!(grid.row_text(2).trim_end(), "    2  0123456789abc…");
    assert!(grid.row_text(3).trim_end().ends_with('…'));
    let codes = draw("a\u{1b}[31m\n\u{202e}x\n", |_| {});
    assert_eq!(codes.row_text(1).trim_end(), "    1  a<U+001B>[31m");
    assert_eq!(codes.row_text(2).trim_end(), "    2  <U+202E>x");
}

#[test]
fn a_line_of_a_million_characters_draws_only_its_start() {
    let line = "e".to_owned() + &"\u{301}".repeat(1_000_000);
    assert_eq!(
        head_of(Rope::from_str(&line).line(0), 10).0.chars().count(),
        44
    );
    assert!(!head_of(Rope::from_str(&line).line(0), 10).1);
}

#[test]
fn an_area_without_room_is_only_filled() {
    let text = Rope::from_str("text\n");
    let file = FileText {
        text: &text,
        colors: &[],
        top: 0,
        marked: Some(0),
        tabstop: 8,
    };
    for width in 0..8 {
        let mut grid = CellGrid::new(10, 3);
        let area = Rect { width, ..AREA };
        draw_file_text(&mut grid, area, &file, &UiTheme::default());
        draw_no_file_text(&mut grid, area, "Not text", &UiTheme::default());
    }
}
