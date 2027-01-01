use std::ops::Range;

use ruvi_core::coords::BufferRow;
use ruvi_core::editor::EditorState;

use super::*;

const FILE: &str = "fn main() {\n    let word = 1;\n}\n";
const ROWS: u16 = 14;

fn changed(row: usize, after: &str, at: Range<usize>) -> SubstitutePreviewRow {
    SubstitutePreviewRow {
        row: BufferRow(row),
        before: String::new(),
        after: after.to_owned(),
        replacements: vec![SubstituteReplacementSpan {
            before_start: at.start,
            before_end: at.end,
            after_start: at.start,
            after_end: at.end,
        }],
        syntax: vec![(4, 7, HighlightGroup::Keyword)],
    }
}

fn preview() -> SubstitutePreviewSnapshot {
    SubstitutePreviewSnapshot {
        command: TypedSubstitute {
            find: "word".to_owned(),
            with: Some("term".to_owned()),
            replaces: true,
            counted: true,
            every_match: true,
            hints: true,
            ..TypedSubstitute::default()
        },
        lines: vec![changed(1, "    let term = 1;", 8..12)],
        total_matches: 1,
        affected_lines: 1,
        more: false,
    }
}

fn draw(cols: u16, preview: SubstitutePreviewSnapshot) -> CellGrid {
    let mut editor = EditorState::new();
    editor.open_text(FILE, None);
    editor.set_viewport(cols, ROWS);
    let mut settings = editor.statusline_settings().clone();
    settings.style = StatuslineStyle::Modern;
    editor.set_statusline_settings(settings);
    let mut snapshot = editor.render_snapshot("COMMAND", None, None);
    snapshot.substitute_preview = Some(preview);
    let mut grid = CellGrid::new(cols, ROWS);
    render_snapshot_to_grid(
        &snapshot,
        &mut grid,
        &UiTheme::catppuccin_mocha_transparent(),
    );
    grid
}

/// The rows from the title on, without the command line.
fn strip(grid: &CellGrid) -> Vec<String> {
    let rows = (0..ROWS - 1).map(|row| grid.row_text(row).trim_end().to_owned());
    rows.skip_while(|row| !row.contains(TITLE)).collect()
}

#[test]
fn the_code_is_under_the_same_columns_as_in_the_file() {
    let grid = draw(80, preview());
    let strip = strip(&grid);
    assert_eq!(strip.len(), 5, "{strip:#?}");
    let (file, title) = (grid.row_text(1), &strip[0]);
    let column = |row: &str, text: &str| row.find(text).map(|at| width(&row[..at]));
    assert_eq!(column(&strip[1], "let"), column(&file, "let"));
    assert_eq!(column(&strip[1], "2"), column(&file, "2"));
    assert_eq!(column(title, TITLE), column(&grid.row_text(0), "fn"));
    assert!(title.ends_with("─ 1 match, 1 line ─"), "{title}");
    assert_eq!(strip[2], "");
    assert_eq!(
        strip[3].trim(),
        "% whole file   ✓ g every match     c ask first     i any case"
    );
    assert!(strip[4].contains(" word  →  term "), "{}", strip[4]);
}

#[test]
fn new_text_and_options_that_are_on_dont_rely_on_color() {
    let theme = UiTheme::catppuccin_mocha_transparent();
    let grid = draw(80, preview());
    let row = ROWS - 5;
    let at = |text: &str, row: u16| {
        let shown = grid.row_text(row);
        let at = shown.find(text).expect("shown");
        grid.get(row, u16::try_from(width(&shown[..at])).unwrap())
            .unwrap()
            .clone()
    };
    let new = at("term", row);
    assert_eq!((new.fg, new.bg), (theme.float_bg, theme.git.added));
    assert!(
        new.modifiers
            .contains(CellModifiers::MARKED | CellModifiers::BOLD)
    );
    assert_eq!(at("1;", row).bg, theme.float_bg);
    let keyword = theme.syntax.get(HighlightGroup::Keyword).unwrap();
    assert_eq!(Some(at("let", row).fg), keyword.fg);
    assert!(at("every", row + 2).modifiers.contains(CellModifiers::BOLD));
    assert!(!at("whole", row + 2).modifiers.contains(CellModifiers::BOLD));
}

#[test]
fn what_is_found_has_the_colors_of_a_search() {
    let mut preview = preview();
    preview.command.with = None;
    preview.command.replaces = false;
    let grid = draw(80, preview);
    let theme = UiTheme::catppuccin_mocha_transparent();
    let found = grid.get(ROWS - 5, 8 + 8).unwrap();
    assert_eq!(
        (Some(found.fg), found.bg),
        (theme.search_fg, theme.search_bg)
    );
    let status = grid.row_text(ROWS - 2);
    assert!(
        status.contains(" word ") && !status.contains('→'),
        "{status}"
    );
}

#[test]
fn a_narrow_screen_shows_the_letters_and_leaves_no_word_cut() {
    let strip = strip(&draw(40, preview()));
    assert_eq!(strip[3].trim(), "%   ✓ g     c     i");
    assert!(strip[4].contains(" word  →  term "), "{}", strip[4]);
}

#[test]
fn a_long_line_starts_shortly_before_its_change() {
    let text = format!("{}term = 1;", "x".repeat(200));
    let mut preview = preview();
    preview.lines = vec![changed(1, &text, 200..204)];
    let strip = strip(&draw(80, preview));
    assert_eq!(strip[1].trim(), format!("2 …{}term = 1;", "x".repeat(13)));
}

#[test]
fn hints_off_and_no_match_leave_their_rows_to_the_file() {
    let mut quiet = preview();
    quiet.command.hints = false;
    assert_eq!(strip(&draw(80, quiet)).len(), 4);
    let mut none = preview();
    none.lines.clear();
    (none.total_matches, none.affected_lines) = (0, 0);
    let strip = strip(&draw(80, none));
    assert_eq!(strip.len(), 3, "{strip:#?}");
    assert!(strip[0].contains("0 matches, 0 lines"));
}

#[test]
fn totals_that_are_minimums_say_so() {
    let mut preview = preview();
    preview.more = true;
    let strip = strip(&draw(80, preview));
    assert!(strip[0].contains(" 1+ matches, 1+ lines "), "{}", strip[0]);
}

#[test]
fn long_texts_that_start_alike_show_where_they_differ() {
    let (find, with) = fit(
        "word.trim_matches(is_x)",
        Some("word.trim_matches(is_y)"),
        31,
    );
    assert_eq!(find, "…_x)");
    assert_eq!(with.as_deref(), Some("…_y)"));
    let (find, with) = fit(&"a".repeat(50), Some("b"), 20);
    assert_eq!((width(&find), with.as_deref()), (14, Some("b")));
    assert_eq!(fit("abc", None, 2), ("a…".to_owned(), None));
}

#[test]
fn a_tiny_screen_keeps_a_row_of_the_file() {
    for rows in 1..8 {
        let mut editor = EditorState::new();
        editor.open_text(FILE, None);
        editor.set_viewport(10, rows);
        editor.set_substitute_preview(Some(preview()));
        let snapshot = editor.render_snapshot("COMMAND", None, None);
        for cols in 1..12 {
            let mut grid = CellGrid::new(cols, rows);
            render_snapshot_to_grid(&snapshot, &mut grid, &UiTheme::default());
        }
    }
}
