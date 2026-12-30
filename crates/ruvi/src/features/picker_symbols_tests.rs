use super::super::*;
use super::*;

const TEXT: &str = "struct Login;\nimpl Login {\n    fn new() {}\n    fn check() {}\n}\n";

fn symbol(name: &str, depth: usize, row: usize, col: usize) -> Symbol {
    Symbol {
        name: name.to_owned(),
        detail: if depth > 0 { "fn()" } else { "" }.to_owned(),
        kind: if depth > 0 { "method" } else { "struct" },
        container: if depth > 0 { "impl Login" } else { "" }.to_owned(),
        depth,
        row,
        col,
    }
}

fn symbols() -> Vec<Symbol> {
    vec![
        symbol("Login", 0, 0, 7),
        symbol("impl Login", 0, 1, 5),
        symbol("new", 1, 2, 7),
        symbol("check", 1, 3, 7),
    ]
}

fn editor(row: usize) -> EditorState {
    let mut editor = EditorState::new();
    editor.open_text(TEXT, None);
    let start = editor.active_buffer().rope().line_to_char(row);
    editor.set_cursor(CharIdx(start + 1));
    editor
}

fn shown(source: &SymbolsSource, query: &str) -> Vec<(String, String)> {
    let rows = source.rows(0..source.len(), query);
    let text = |row: &Row<'_>| row.spans.iter().map(|s| s.text.as_ref()).collect();
    let right = |row: &Row<'_>| row.right.as_ref().unwrap().text.to_string();
    rows.iter().map(|row| (text(row), right(row))).collect()
}

fn pair(text: &str, right: &str) -> (String, String) {
    (text.to_owned(), right.to_owned())
}

#[test]
fn it_lists_the_tree_from_the_symbol_at_the_cursor() {
    let source = SymbolsSource::new(&editor(3), symbols());
    assert_eq!(
        shown(&source, ""),
        [
            pair("Login", "struct"),
            pair("impl Login", "struct"),
            pair("  new  fn()", "method"),
            pair("  check  fn()", "method"),
        ]
    );
    assert_eq!(source.start(), 2, "before the name of `check`");
    assert_eq!(SymbolsSource::new(&editor(0), symbols()).start(), 0);
}

/// Why: without the rows around it, the indent says nothing.
#[test]
fn a_search_says_what_holds_each_match() {
    let mut source = SymbolsSource::new(&editor(0), symbols());
    source.filter("che");
    assert_eq!(
        shown(&source, "che"),
        [pair("check  fn()", "impl Login  method")]
    );
    let Some(HostRequest::GoToLine { row, col, .. }) = source.accept(0) else {
        panic!("a place to go to");
    };
    assert_eq!((row, col), (3, 7));
}

/// Why: the list only opens when the server answers, after the search was
/// asked for again.
#[test]
fn the_last_search_waits_for_the_answer() {
    let mut picker = Picker::new("/p".into(), false, Hooks::default());
    let editor = editor(0);
    picker.open_symbols(&editor, symbols());
    picker.query = "e".to_owned();
    picker.refilter();
    picker.move_selection(1);
    picker.close();

    let last = picker.last_search().unwrap();
    assert_eq!(last.command, SYMBOLS_COMMAND);
    picker.restore(&last);
    assert!(!picker.is_open());
    picker.open_symbols(&editor, symbols());
    assert_eq!((picker.query(), picker.selected()), ("e", 1));
    picker.close();

    // Another search in between: this one starts afresh.
    picker.restore(&last);
    picker.open_lines(&editor);
    picker.close();
    picker.open_symbols(&editor, symbols());
    assert_eq!(picker.query(), "");
}
