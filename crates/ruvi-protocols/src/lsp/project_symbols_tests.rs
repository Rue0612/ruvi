//! Tests of the answers to a search of the project's symbols.

use serde_json::json;

use super::*;
use crate::lsp::uri::path_to_uri;

#[test]
fn both_shapes_give_the_file_and_the_byte_column() {
    let dir = tempfile::tempdir().unwrap();
    let (open, other) = (dir.path().join("a.rs"), dir.path().join("b.rs"));
    std::fs::write(&open, "old text\n").unwrap();
    std::fs::write(&other, "\n/* \u{e9} */ fn b() {}\n").unwrap();
    let own = (open.clone(), Rope::from_str("\n\nstruct A;\n"));
    let at = |path: &std::path::Path, line: u32, ch: u32| {
        let spot = json!({"line": line, "character": ch});
        json!({"uri": path_to_uri(path).unwrap(), "range": {"start": spot, "end": spot}})
    };
    let gone = dir.path().join("gone.rs");
    let answer = json!([
        {"name": "b", "kind": 12, "containerName": "crate_b", "location": at(&other, 1, 11)},
        {"name": "A", "kind": 23, "location": at(&open, 2, 7)},
        {"name": "lost", "kind": 23, "location": at(&gone, 0, 0)},
    ]);
    let answer = serde_json::from_value(answer).unwrap();
    let found = convert(answer, PositionEncoding::Utf16, &own);
    let shown: Vec<_> = found
        .iter()
        .map(|f| {
            let s = &f.symbol;
            (
                f.path.clone(),
                s.name.as_str(),
                s.container.as_str(),
                s.row,
                s.col,
            )
        })
        .collect();
    assert_eq!(
        shown,
        [
            (other, "b", "crate_b", 1, 12),
            // The text in the editor, not the older one on disk.
            (open, "A", "", 2, 7),
        ],
        "in the server's order, without files that can't be read"
    );
}

/// Why: a newer server may name only the file.
#[test]
fn a_symbol_without_a_place_opens_its_file_at_the_top() {
    let own = (PathBuf::from("/w/a.rs"), Rope::from_str("struct A;\n"));
    let answer = json!([{"name": "A", "kind": 23, "location": {"uri": "file:///w/a.rs"}}]);
    let answer = serde_json::from_value(answer).unwrap();
    let found = convert(answer, PositionEncoding::Utf16, &own);
    assert_eq!((found[0].symbol.row, found[0].symbol.col), (0, 0));
}
