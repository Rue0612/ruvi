//! Tests of the symbols of a file.

use serde_json::json;

use super::*;

const TEXT: &str = "struct Login;\nimpl Login {\n    fn é() {} fn new() {}\n}\n";

fn read(answer: serde_json::Value) -> Vec<Symbol> {
    let answer = serde_json::from_value(answer).unwrap();
    symbols(answer, &Rope::from_str(TEXT), PositionEncoding::Utf16)
}

fn at(line: u32, ch: u32) -> serde_json::Value {
    json!({"start": {"line": line, "character": ch}, "end": {"line": line, "character": ch + 1}})
}

#[test]
fn a_tree_becomes_a_list_with_its_depth() {
    let whole = at(1, 0);
    let found = read(json!([
        {"name": "Login", "kind": 23, "range": at(0, 0), "selectionRange": at(0, 7)},
        {"name": "impl Login", "kind": 19, "range": whole, "selectionRange": at(1, 5), "children": [
            {"name": "new", "detail": "fn()", "kind": 6, "range": at(2, 14), "selectionRange": at(2, 17)},
        ]},
    ]));
    let shown: Vec<_> = found
        .iter()
        .map(|s| (s.depth, s.name.as_str(), s.kind, s.container.as_str()))
        .collect();
    assert_eq!(
        shown,
        [
            (0, "Login", "struct", ""),
            (0, "impl Login", "object", ""),
            (1, "new", "method", "impl Login"),
        ]
    );
    assert_eq!(found[2].detail, "fn()");
    // The name's own place, in bytes: the é before it has two.
    assert_eq!((found[2].row, found[2].col), (2, 18));
}

/// Why: servers from before the tree send this shape, in any order.
#[test]
fn a_flat_answer_is_sorted_by_place() {
    let place = |range| json!({"uri": "file:///w/a.rs", "range": range});
    let found = read(json!([
        {"name": "new", "kind": 6, "location": place(at(2, 14)), "containerName": "Login"},
        {"name": "Login", "kind": 5, "location": place(at(0, 7))},
    ]));
    let shown: Vec<_> = found
        .iter()
        .map(|s| (s.name.as_str(), s.kind, s.container.as_str(), s.depth))
        .collect();
    assert_eq!(
        shown,
        [("Login", "class", "", 0), ("new", "method", "Login", 0)]
    );
}

#[test]
fn a_name_is_one_short_line_and_a_nameless_symbol_is_left_out() {
    let long = "x".repeat(MAX_TEXT_CHARS + 1);
    let found = read(json!([
        {"name": "a\n\u{1b}b", "kind": 12, "range": at(0, 0), "selectionRange": at(0, 0)},
        {"name": long, "kind": 999, "range": at(0, 0), "selectionRange": at(0, 0)},
        {"name": " ", "kind": 12, "range": at(0, 0), "selectionRange": at(0, 0)},
    ]));
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].name, "ab");
    assert_eq!(found[1].name.chars().count(), MAX_TEXT_CHARS);
    assert_eq!(found[1].kind, "", "a kind from a newer protocol");
}

#[test]
fn a_huge_answer_is_cut() {
    let one = json!({"name": "f", "kind": 12, "range": at(0, 0), "selectionRange": at(0, 0)});
    let found = read(vec![one; MAX_SYMBOLS + 1].into());
    assert_eq!(found.len(), MAX_SYMBOLS);
}
