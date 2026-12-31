//! Tests of what a list shows about the line its cursor is on.

use ruvi_modal::KeyPress;
use ruvi_protocols::plugin::{Style, ViewKind};

use super::super::super::views::{PluginViews, ViewSizes};
use super::*;

const TERM: (u16, u16) = (100, 30);

fn words(text: &str) -> Vec<Span> {
    vec![Span {
        text: text.to_owned(),
        style: Style::Normal,
        bg: None,
    }]
}

/// A list of `titles`, each with these lines under the list.
fn notes(titles: &[(&str, &[&str])]) -> View {
    let detail = |(line, (_, lines)): (usize, &(&str, &[&str]))| ViewDetail {
        line,
        lines: lines.iter().map(|line| words(line)).collect(),
    };
    View {
        title: Some("Notes".to_owned()),
        list: true,
        lines: titles.iter().map(|(title, _)| words(title)).collect(),
        details: titles.iter().enumerate().map(detail).collect(),
        ..View::default()
    }
}

fn opened(view: View) -> PluginViews {
    let mut views = PluginViews::new(ViewSizes {
        float_width: 60,
        float_height: 70,
        panel_width: 40,
        panel_height: 40,
    });
    views.open("notes", view).unwrap();
    views
}

/// The rows of a screen of `size` with `views` on it.
fn rows(views: &PluginViews, size: (u16, u16)) -> Vec<String> {
    use crate::plugin::Plugin;
    let mut grid = CellGrid::new(size.0, size.1);
    views.render(&mut grid, &UiTheme::default());
    (0..size.1).map(|row| grid.row_text(row)).collect()
}

fn row_of(rows: &[String], text: &str) -> Option<usize> {
    rows.iter().position(|row| row.contains(text))
}

#[test]
fn the_text_under_the_list_follows_the_cursor_and_nothing_moves() {
    let mut views = opened(notes(&[
        ("one", &["first text"]),
        ("two", &["a", "b", "c"]),
    ]));
    let before = rows(&views, TERM);
    let list = row_of(&before, "two").unwrap();
    assert_eq!(row_of(&before, "first text"), Some(list + 4));
    assert!(before[list + 2].contains("\u{2500}\u{2500}"));
    let close = row_of(&before, "q close").unwrap();

    views.handle_key_inner(KeyPress::char('j'), TERM);
    let after = rows(&views, TERM);
    assert_eq!(row_of(&after, "first text"), None);
    assert!(after[list + 6].ends_with(" c"));
    assert_eq!(row_of(&after, "q close"), Some(close));
    assert_eq!(views.take_outgoing(), [], "the plugin hears nothing");
}

#[test]
fn a_long_text_is_cut_and_the_list_keeps_its_half() {
    let long: Vec<String> = (0..50).map(|n| format!("row {n}.")).collect();
    let long: Vec<&str> = long.iter().map(String::as_str).collect();
    let mut titles = vec![("title 0", &long[..])];
    titles.extend((1..40).map(|_| ("title", &[][..])));
    let shown = rows(&opened(notes(&titles)), TERM);
    let count = |text: &str| shown.iter().filter(|row| row.contains(text)).count();
    assert!(count("title") >= count("row "), "{shown:#?}");
    assert!(count("row ") > 1);
    let last = shown.iter().rposition(|row| row.contains("row ")).unwrap();
    assert!(shown[last + 1].contains(MORE));
}

#[test]
fn a_small_window_keeps_the_list() {
    let views = opened(notes(&[("one", &["first text"]), ("two", &[])]));
    for size in [(30, 9), (24, 8), (100, 12)] {
        let shown = rows(&views, size);
        assert!(row_of(&shown, "one").is_some(), "{size:?} {shown:#?}");
    }
}

#[test]
fn a_panel_has_them_too() {
    let mut view = notes(&[("one", &["first text"])]);
    view.kind = ViewKind::PanelRight;
    assert!(row_of(&rows(&opened(view), TERM), "first text").is_some());
}

#[test]
fn details_are_about_choices_in_order() {
    let mut view = notes(&[("one", &["a"]), ("two", &["b"])]);
    assert_eq!((check(&view), lines_of(&view)), (Ok(()), 2));
    view.details.swap(0, 1);
    assert!(check(&view).unwrap_err().contains("rising order"));
    view.details.truncate(1);
    view.selectable = Some(vec![0]);
    assert!(check(&view).unwrap_err().contains("not a choice"));
    view.list = false;
    assert!(check(&view).is_err());
}

#[test]
fn one_row_detail_shows_truncated_first_line_with_ellipsis() {
    // 60x13 terminal with 70% float height gives a 7-row float (non-airy,
    // above_detail == 1): 3 list rows + 1 rule + 1 detail row.
    let long = "First detail line that is much longer than the detail pane width";
    let first = [long, "second line"];
    let items: Vec<(&str, &[&str])> = vec![
        ("item 1", &first),
        ("item 2", &["Short title", "body line"]),
        ("item 3", &[]),
        ("item 4", &[]),
    ];
    let mut views = opened(notes(&items));
    let size = (60, 13);
    let shown = rows(&views, size);
    let rule = shown
        .iter()
        .position(|row| row.contains("\u{2500}\u{2500}"))
        .expect("detail rule should render");
    let detail_row = &shown[rule + 1];
    assert!(
        detail_row.contains("First detail") && detail_row.contains(MORE),
        "one-row detail should show truncated text plus ellipsis: {shown:#?}"
    );
    assert!(
        !detail_row.contains("second line"),
        "only first row should fit: {shown:#?}"
    );

    // Moving to a note with a short first line + second line appends ellipsis right after it.
    views.handle_key_inner(KeyPress::char('j'), size);
    let after = rows(&views, size);
    let detail_row = &after[rule + 1];
    assert!(
        detail_row.contains(&format!("Short title{MORE}")),
        "short first line should be followed by ellipsis: {after:#?}"
    );
}
