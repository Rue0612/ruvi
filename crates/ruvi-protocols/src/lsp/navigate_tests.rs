//! Tests of the "go to" answers.

use lsp_types::{LocationLink, Range};

use super::*;
use crate::lsp::PositionEncoding;

fn uri(path: &str) -> lsp_types::Uri {
    path_to_uri(std::path::Path::new(path)).unwrap()
}

#[test]
fn every_response_shape_gives_locations() {
    let range = Range::new(Position::new(1, 2), Position::new(1, 5));
    let one = Location::new(uri("/w/a.rs"), range);
    assert_eq!(
        DefinitionResponse::Definition(Definition::Location(one.clone())).locations(),
        vec![one.clone()]
    );
    assert_eq!(
        DeclarationResponse::Declaration(Declaration::LocationList(vec![one.clone()])).locations(),
        vec![one]
    );
    let link = LocationLink {
        origin_selection_range: None,
        target_uri: uri("/w/b.rs"),
        target_range: Range::default(),
        target_selection_range: range,
    };
    assert_eq!(
        DefinitionResponse::DefinitionLinkList(vec![link]).locations(),
        vec![Location::new(uri("/w/b.rs"), range)]
    );
}

#[test]
fn locations_use_the_open_text_and_are_sorted_without_duplicates() {
    let own = (
        PathBuf::from("/w/a.rs"),
        Rope::from_str("fn a() {}\n  let é = a();\n"),
    );
    let at = |line, ch| {
        Location::new(
            uri("/w/a.rs"),
            Range::new(Position::new(line, ch), Position::new(line, ch + 1)),
        )
    };
    // UTF-16 column 7 is after "  let é" (the é is 2 bytes, 1 unit).
    let found = vec![at(1, 7), at(0, 3), at(1, 7), at(9, 0)];
    let out = convert(&found, PositionEncoding::Utf16, &own);
    let spots: Vec<_> = out.iter().map(|l| (l.row, l.col)).collect();
    assert_eq!(spots, vec![(0, 3), (1, 8), (2, 0)]);
    assert_eq!(out[1].preview, "let é = a();");
}

#[test]
fn capability_flags_are_read_from_bools_and_objects() {
    assert!(!on::<bool>(None));
    assert!(!on(Some(&false)));
    assert!(on(Some(&true)));
    assert!(on(Some(&serde_json::json!({"workDoneProgress": true}))));
}
