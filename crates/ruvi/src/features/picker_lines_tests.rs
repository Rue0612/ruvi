use super::*;
use ruvi_core::editor::EditorState;

const TEXT: &str = "fn main() {\n\n    let total = 1;\n    let name = \"tau\";\n}\n";

/// The list over `text`, opened with the cursor on `row`.
fn list(text: &str, row: usize) -> (LinesSource, usize) {
    let mut editor = EditorState::new();
    editor.open_text(text, None);
    let start = editor.active_buffer().rope().line_to_char(row);
    editor.set_cursor(CharIdx(start));
    let mut source = LinesSource::new(&editor);
    source.filter("");
    let selected = source.start();
    (source, selected)
}

fn shown(source: &LinesSource, query: &str) -> Vec<String> {
    let rows = source.rows(0..source.len(), query);
    let text = |row: &Row<'_>| row.spans.iter().map(|s| s.text.as_ref()).collect();
    rows.iter().map(text).collect()
}

#[test]
fn it_lists_the_lines_with_text_from_the_cursors_line() {
    let (source, selected) = list(TEXT, 3);
    let lines = shown(&source, "");
    assert_eq!(
        lines,
        [
            "1  fn main() {",
            "3  let total = 1;",
            "4  let name = \"tau\";",
            "5  }"
        ]
    );
    assert_eq!(selected, 2, "line 4 is the third with text");
    let (_, on_blank) = list(TEXT, 1);
    assert_eq!(on_blank, 0, "a blank line starts at the one above");
}

#[test]
fn typing_keeps_the_lines_that_match_and_goes_to_the_match() {
    let (mut source, _) = list(TEXT, 0);
    source.filter("tot");
    assert_eq!(shown(&source, "tot"), ["3  let total = 1;"]);
    assert_eq!(source.count(), "1 of 4");
    let Some(HostRequest::GoToLine { row, col, .. }) = source.accept(0) else {
        panic!("a line to go to");
    };
    assert_eq!((row, col), (2, "    let ".len()));
    // A shorter text finds the others again.
    source.filter("t");
    assert_eq!(source.len(), 2);
}

#[test]
fn without_a_search_it_goes_to_the_first_letter_of_the_line() {
    let (source, _) = list("    let \u{e9} = 1;\n", 0);
    let Some(HostRequest::GoToLine { row, col, .. }) = source.accept(0) else {
        panic!("a line to go to");
    };
    assert_eq!((row, col), (0, 4));
}

/// Why: a slash is a folder in a path, but nothing special in a line of code.
#[test]
fn a_slash_does_not_change_the_order_of_lines() {
    let (mut source, _) = list("name // of a thing\nname and a thing\n", 0);
    source.filter("name");
    assert_eq!(
        shown(&source, "name"),
        ["1  name // of a thing", "2  name and a thing"]
    );
}

#[test]
fn a_file_without_text_says_so() {
    let (source, _) = list("\n\n", 0);
    assert_eq!(source.len(), 0);
    assert!(matches!(source.display_state(""), DisplayState::Empty(_)));
}

/// A huge file is searched by several threads: nothing is lost or reordered.
#[test]
fn a_huge_file_keeps_every_match_in_order() {
    let lines = LINES_PER_THREAD * 3 + 7;
    let (mut source, _) = list(&"some text\n".repeat(lines), 0);
    source.filter("text");
    assert_eq!(source.len(), lines);
    assert!(source.hits.is_sorted());
}
