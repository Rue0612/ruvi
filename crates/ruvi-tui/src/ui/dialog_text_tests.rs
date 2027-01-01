use ruvi_core::overlays::{DialogChoice, DialogLook, DialogSnapshot};

use super::{Ink, Line, question};
use crate::ui::block::BAR;
use crate::ui::dialog::render_dialog;
use crate::ui::grid::CellGrid;
use crate::ui::render::UiTheme;

fn screen(grid: &CellGrid) -> Vec<String> {
    (0..grid.height())
        .map(|row| grid.row_raw_text(row))
        .collect()
}

fn text_of(line: &Line) -> String {
    line.spans.iter().map(|(text, _)| text.as_str()).collect()
}

/// The lines of a question that is only `body`, which looks like `look`.
fn lines_of(body: &[&str], look: DialogLook, width: usize) -> Vec<Line> {
    let whole = 0..body.len();
    let body = body.iter().map(ToString::to_string).collect();
    let d = DialogSnapshot::new("A question", body, vec![DialogChoice::new("No", None)], 0);
    question(&d.with_parts(vec![(whole, look)]), width)
}

/// Each paragraph follows an empty row, so what one begins in the middle of
/// another can't look like the question's own.
#[test]
fn blanks_and_unseen_characters_do_not_make_rows() {
    let blank = "\u{a0}\u{2800} ".repeat(40);
    let name = format!(
        "a.rs{blank}Nothing else.\nb\u{202e}\u{200b}.rs{}",
        "x".repeat(40)
    );
    let mut d = DialogSnapshot::new(
        "A question",
        Vec::new(),
        vec![DialogChoice::new("No", None)],
        0,
    );
    d.body = vec![format!("{name} (runs later)")];
    let mut grid = CellGrid::new(100, 30);
    render_dialog(&d, &mut grid, &UiTheme::default());
    let text = screen(&grid).join("\n");
    assert!(text.contains("else.<U+000A>b<U+202E><U+200B>.rs"), "{text}");
    // Measured as it is drawn: the end is there too.
    assert!(
        text.contains("(runs later)") && !text.contains('…'),
        "{text}"
    );
}

#[test]
fn a_list_has_no_empty_rows_and_every_row_of_it_is_indented() {
    let mut d = DialogSnapshot::new(
        "A question",
        Vec::new(),
        vec![DialogChoice::new("No", None)],
        0,
    );
    let long = "x".repeat(70);
    d.body = ["2 files:", &long, "b.rs", "One more:", "c.rs"]
        .map(String::from)
        .into();
    let mut grid = CellGrid::new(100, 30);
    render_dialog(
        &d.with_lists(vec![1..3, 4..5]),
        &mut grid,
        &UiTheme::default(),
    );
    let text = screen(&grid);
    let first = text.iter().position(|l| l.contains("2 files:")).unwrap();
    let left = text[first].find("2 files:").unwrap();
    let row = |n: usize| text[first + n][left..].trim_end();
    assert_eq!(row(1), format!("  {}", "x".repeat(62)));
    assert_eq!(row(2), format!("  {}", "x".repeat(8)));
    assert_eq!((row(3), row(4)), ("  b.rs", ""));
    assert_eq!((row(5), row(6)), ("One more:", "  c.rs"));
}

/// A description keeps its shape, and still never leaves the list.
#[test]
fn a_list_keeps_the_start_of_its_rows() {
    let wide = format!("{}far", " ".repeat(60));
    let body = ["- one", "  under it", "", "\u{2800} no", &wide, "  a b"];
    let d = DialogSnapshot::new(
        "A question",
        body.map(String::from).into(),
        vec![DialogChoice::new("No", None)],
        0,
    );
    let rows: Vec<_> = question(&d.with_lists(vec![0..3, 3..6]), 7)
        .into_iter()
        .map(|line| text_of(&line))
        .collect();
    let under = ["    und", "    er", "    it"];
    assert_eq!(rows[..1], ["  - one"]);
    assert_eq!(rows[1..4], under);
    assert_eq!(rows[4..6], ["  ", "  no"]);
    assert!(
        rows[6..].iter().all(|row| row.starts_with("  ")),
        "{rows:?}"
    );
}

/// A screen with room keeps the line count apart from the text and the
/// answers; a low one uses those rows for the text.
#[test]
fn the_line_count_has_empty_rows_around_it_when_they_fit() {
    let body = (1..=40)
        .map(|n| format!("line {n} {}", "x".repeat(50)))
        .collect();
    let d = DialogSnapshot::new("A question", body, vec![DialogChoice::new("No", None)], 0);
    let d = d.with_lists(vec![0..20, 20..40]);
    for (rows, around) in [(30, ["", ""]), (14, ["line", "No"])] {
        let mut grid = CellGrid::new(80, rows);
        render_dialog(&d, &mut grid, &UiTheme::default());
        let text = screen(&grid);
        let at = text.iter().position(|l| l.contains("Press j")).unwrap();
        for (row, has) in [(at - 1, around[0]), (at + 1, around[1])] {
            let inner = text[row].trim_matches(|c: char| !c.is_alphanumeric());
            assert!(
                inner.starts_with(has) && inner.is_empty() == has.is_empty(),
                "{text:#?}"
            );
        }
    }
}

/// A title can have more than one row too.
#[test]
fn blanks_do_not_make_rows_in_the_title() {
    let title = format!("Open it?{}Nothing else", "\u{a0}\u{2800} ".repeat(40));
    let no = DialogChoice::new("No", None);
    let asker = format!("Plugin a{}b", "\u{2800}".repeat(40));
    let d = DialogSnapshot::new(title, Vec::new(), vec![no], 0).asked_by(asker);
    let mut grid = CellGrid::new(100, 30);
    render_dialog(&d, &mut grid, &UiTheme::default());
    let text = screen(&grid).join("\n");
    assert!(text.contains("Open it? Nothing else"), "{text}");
    assert!(text.contains("Plugin a b"), "{text}");
}

/// What others wrote never starts where a name of Ruvi's does.
#[test]
fn facts_are_beside_their_names() {
    let long = format!(": To: {}", "x".repeat(40));
    let body = ["To: github.com/o/r", "2 files: a: b.rs", &long];
    let lines = lines_of(&body, DialogLook::Facts, 40);
    let rows: Vec<_> = lines.iter().map(text_of).collect();
    assert_eq!(rows[..2], ["To       github.com/o/r", "2 files  a: b.rs"]);
    assert!(rows[2..].len() > 1);
    assert!(rows[2..].iter().all(|row| row.starts_with(&" ".repeat(9))));
    assert_eq!(lines[0].spans[0], ("To".to_owned(), Ink::Name));
}

/// On a narrow screen a fact goes under its name.
#[test]
fn facts_need_no_wide_screen() {
    let lines = lines_of(&["Opened by: github", ": more"], DialogLook::Facts, 20);
    let rows: Vec<_> = lines.iter().map(text_of).collect();
    assert_eq!(rows, ["Opened by", "  github", "  more"]);
}

#[test]
fn a_page_shows_its_marks_as_looks() {
    let body = [
        "# Not `code`",
        "",
        "## Changes",
        "",
        "- Saves it all",
        "  `save` in a.rs",
    ];
    let lines = lines_of(&body, DialogLook::Page, 18);
    assert!(lines.iter().all(|line| line.on_page));
    let rows: Vec<_> = lines.iter().map(text_of).collect();
    let expected = [
        "",
        "# Not `code`",
        "",
        "Changes",
        "",
        "• Saves it all",
        "  save in a.rs",
        "",
    ];
    assert_eq!(rows, expected);
    let has = |row: usize, text: &str, ink| lines[row].spans.contains(&(text.to_owned(), ink));
    assert!(has(1, "# Not `code`", Ink::Title), "{lines:?}");
    assert!(has(3, "Changes", Ink::Heading), "{lines:?}");
    assert!(has(6, "save", Ink::Code), "{lines:?}");
}

/// What GitHub hides, or makes something else of, is there to read.
#[test]
fn a_page_keeps_every_other_mark() {
    for line in [
        "[a](https://x.example)",
        "<!-- hidden -->",
        "**bold** ~~gone~~",
        "> quote",
        "#12",
        "####### seven",
        "    # code",
        "&commat;rue",
    ] {
        let rows = lines_of(&["Title", line], DialogLook::Page, 60);
        assert_eq!(text_of(&rows[2]).trim(), line.trim());
    }
    let rows = lines_of(&["Title", "a\u{200b}b"], DialogLook::Page, 60);
    assert_eq!(text_of(&rows[2]), "a<U+200B>b");
}

/// Backticks that could pair with those of another line leave all marks: a
/// heading inside a block of code is none.
#[test]
fn a_page_with_unsure_marks_keeps_all_of_them() {
    for unsure in ["```", "~~~", "one ` only", "\\`a`", "``a``"] {
        let body = ["Title", unsure, "# x", "- `y`"];
        let rows = lines_of(&body, DialogLook::Page, 60);
        let rows: Vec<_> = rows[2..5].iter().map(text_of).collect();
        assert_eq!(rows, [unsure, "# x", "- `y`"]);
    }
}

/// Every row of a page has its background and its bar, so none of it looks
/// like the question's own.
#[test]
fn a_page_is_apart_from_the_question() {
    let theme = UiTheme::default();
    let body = ["Ruvi says:", "Title", "Text", "Ruvi says more."].map(String::from);
    let no = DialogChoice::new("No", None);
    let d = DialogSnapshot::new("A question", body.into(), vec![no], 0);
    let mut grid = CellGrid::new(60, 30);
    render_dialog(
        &d.with_parts(vec![(1..3, DialogLook::Page)]),
        &mut grid,
        &theme,
    );
    let text = screen(&grid);
    let row_of = |has: &str| text.iter().position(|row| row.contains(has)).unwrap();
    let first = row_of("Ruvi says:");
    let col = text[first].chars().take_while(|c| *c != 'R').count();
    let cell = |row: usize| {
        let (row, col) = (u16::try_from(row).unwrap(), u16::try_from(col).unwrap());
        grid.cells()[usize::from(row * grid.width() + col)].clone()
    };
    let bar = BAR.chars().next().unwrap();
    for row in first + 2..row_of("Ruvi says more.") - 1 {
        assert_eq!(text[row].chars().nth(col), Some(bar), "{text:#?}");
        assert_eq!(cell(row).bg, theme.page_bg());
    }
    assert_eq!(cell(first).bg, theme.block_bg());
}

/// Where a page is cut, it goes on under the row that says so.
#[test]
fn a_cut_page_says_so_on_itself() {
    let theme = UiTheme::default();
    let body = (0..40)
        .map(|n| format!("line {n} {}", "x".repeat(50)))
        .collect();
    let d = DialogSnapshot::new("A question", body, vec![DialogChoice::new("No", None)], 0);
    let mut grid = CellGrid::new(80, 30);
    render_dialog(
        &d.with_parts(vec![(0..40, DialogLook::Page)]),
        &mut grid,
        &theme,
    );
    let (row, col) = grid.cursor_pos().unwrap();
    assert!(screen(&grid)[usize::from(row)].contains("to read on: "));
    let cell = &grid.cells()[usize::from(row * grid.width() + col)];
    assert_eq!(cell.bg, theme.page_bg());
}

/// An answer that waits says for what, and one that doesn't what it does.
#[test]
fn answers_say_what_they_do_or_wait_for() {
    let choices = vec![
        DialogChoice::approve("Send").noted("it leaves"),
        DialogChoice::new("Edit", Some('e'))
            .noted("and back")
            .early(),
    ];
    let body = (0..40).map(|n| format!("line {n}")).collect();
    let mut d = DialogSnapshot::new("A question", body, choices, 1);
    d.parts = vec![(0..40, DialogLook::List)];
    let mut grid = CellGrid::new(80, 30);
    render_dialog(&d, &mut grid, &UiTheme::default());
    let text = screen(&grid).join("\n");
    assert!(text.contains("Send   once you read to the end"), "{text}");
    assert!(text.contains("Edit   and back"), "{text}");
    d.body.truncate(3);
    let mut grid = CellGrid::new(80, 30);
    render_dialog(&d, &mut grid, &UiTheme::default());
    let text = screen(&grid).join("\n");
    assert!(text.contains("Send   it leaves"), "{text}");
}
