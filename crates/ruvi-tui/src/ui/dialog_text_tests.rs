use ruvi_core::overlays::{DialogChoice, DialogSnapshot};

use super::question;
use crate::ui::dialog::render_dialog;
use crate::ui::grid::CellGrid;
use crate::ui::render::UiTheme;

fn screen(grid: &CellGrid) -> Vec<String> {
    (0..grid.height())
        .map(|row| grid.row_raw_text(row))
        .collect()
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
        .map(|line| line.text)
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
        let at = text.iter().position(|l| l.contains("Lines 1-")).unwrap();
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
