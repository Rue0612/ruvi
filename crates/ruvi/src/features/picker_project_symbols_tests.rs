use std::path::Path;

use ruvi_protocols::lsp::symbols::Symbol;

use super::super::*;
use super::*;

fn found(name: &str, container: &str, file: &str, row: usize) -> FoundSymbol {
    FoundSymbol {
        path: Path::new("/p").join(file),
        symbol: Symbol {
            name: name.to_owned(),
            detail: String::new(),
            kind: "struct",
            container: container.to_owned(),
            depth: 0,
            row,
            col: 4,
        },
    }
}

fn answer(query: &str, found: Vec<FoundSymbol>) -> FindReply {
    FindReply {
        query: query.to_owned(),
        found: Ok(found),
    }
}

fn picker() -> Picker {
    let mut picker = Picker::new("/p".into(), false, Hooks::default());
    picker.open_project_symbols();
    picker
}

fn type_text(picker: &mut Picker, text: &str) {
    picker.query = text.to_owned();
    picker.refilter();
}

fn names(picker: &Picker) -> Vec<String> {
    let source = picker.source_as::<ProjectSymbolsSource>().unwrap();
    let rows = source.rows(0..source.len(), picker.query());
    let text = |row: &Row<'_>| row.spans.iter().map(|s| s.text.as_ref()).collect();
    rows.iter().map(text).collect()
}

/// Why: a server asked at every key would answer for texts nobody waits for.
#[test]
fn one_question_at_a_time_and_the_newest_text_next() {
    let mut picker = picker();
    assert_eq!(picker.next_symbol_search(), None, "nothing typed");
    type_text(&mut picker, "l");
    assert_eq!(picker.next_symbol_search().as_deref(), Some("l"));
    type_text(&mut picker, "lo");
    type_text(&mut picker, "log");
    assert_eq!(
        picker.next_symbol_search(),
        None,
        "the first has no answer yet"
    );

    let all = vec![found("Lamp", "", "b.rs", 0), found("Login", "", "a.rs", 1)];
    assert!(picker.answer_symbols(answer("l", all)).is_none());
    assert_eq!(names(&picker), ["Login  struct"], "what still matches");
    assert_eq!(picker.next_symbol_search().as_deref(), Some("log"));
    picker.answer_symbols(answer("log", vec![found("Login", "auth", "a.rs", 1)]));
    assert_eq!(names(&picker), ["Login  struct in auth"]);
    assert_eq!(picker.next_symbol_search(), None, "it has its answer");
}

#[test]
fn the_best_match_comes_first_and_none_is_lost() {
    let mut picker = picker();
    type_text(&mut picker, "log#");
    picker.next_symbol_search();
    let all = vec![
        found("other", "", "c.rs", 0),
        found("Catalog", "", "b.rs", 0),
        found("log", "", "a.rs", 6),
    ];
    picker.answer_symbols(answer("log#", all));
    assert_eq!(
        names(&picker),
        ["log  struct", "Catalog  struct", "other  struct"],
        "the server decides what matches"
    );
    let source = picker.source_as::<ProjectSymbolsSource>().unwrap();
    let right = source.rows(0..1, "log#")[0]
        .right
        .as_ref()
        .unwrap()
        .text
        .to_string();
    assert_eq!(right, "a.rs:7");
    assert_eq!(
        source.accept(0),
        Some(HostRequest::OpenFileAt {
            path: "/p/a.rs".into(),
            row: 6,
            col: 4,
        })
    );
}

/// Why: a file of a library has a path that left no room for the name.
#[test]
fn a_long_path_keeps_its_end() {
    let mut picker = picker();
    type_text(&mut picker, "log");
    picker.next_symbol_search();
    let file = format!("{}/src/log.rs", "deep/".repeat(20));
    picker.answer_symbols(answer("log", vec![found("log", "", &file, 8)]));
    let source = picker.source_as::<ProjectSymbolsSource>().unwrap();
    let right = source.rows(0..1, "log")[0]
        .right
        .as_ref()
        .unwrap()
        .text
        .to_string();
    assert!(
        right.starts_with('…') && right.ends_with("/src/log.rs:9"),
        "{right}"
    );
    assert_eq!(right.chars().count(), MAX_PLACE_CHARS);
    type_text(&mut picker, "");
    let source = picker.source_as::<ProjectSymbolsSource>().unwrap();
    assert_eq!(source.count(), "", "nothing is searched");
}

#[test]
fn a_failure_is_told_and_not_asked_again() {
    let mut picker = picker();
    type_text(&mut picker, "log");
    picker.next_symbol_search();
    let reply = FindReply {
        query: "log".to_owned(),
        found: Err("it broke".to_owned()),
    };
    assert_eq!(picker.answer_symbols(reply).as_deref(), Some("it broke"));
    assert_eq!(picker.next_symbol_search(), None);
}

#[test]
fn an_answer_for_a_closed_list_is_dropped() {
    let mut picker = picker();
    type_text(&mut picker, "log");
    picker.next_symbol_search();
    picker.close();
    picker.open_project_symbols();
    picker.answer_symbols(answer("log", vec![found("Login", "", "a.rs", 1)]));
    assert_eq!(picker.len(), 0);
}

#[test]
fn the_last_search_comes_back_to_its_row() {
    let mut picker = picker();
    let all = || {
        vec![
            found("Login", "", "a.rs", 1),
            found("Logout", "", "a.rs", 5),
        ]
    };
    type_text(&mut picker, "log");
    picker.next_symbol_search();
    picker.answer_symbols(answer("log", all()));
    picker.move_selection(1);
    picker.close();

    let last = picker.last_search().unwrap();
    picker.open_project_symbols();
    picker.restore(&last);
    assert_eq!(picker.next_symbol_search().as_deref(), Some("log"));
    picker.answer_symbols(answer("log", all()));
    assert_eq!(picker.selected(), 1);
}
