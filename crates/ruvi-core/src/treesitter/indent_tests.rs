//! [`Syntax::indent_columns`] with queries written for the JSON grammar.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use ropey::Rope;

use super::{GrammarRegistry, LanguageConfig, Syntax, install_package, read_manifest};
use crate::editor::IndentWidths;

const WIDTHS: IndentWidths = IndentWidths {
    shiftwidth: 4,
    tabstop: 8,
};

/// The indent of every row of `text` under the `indents` query.
fn indents(text: &str, indents: &str) -> Vec<Option<usize>> {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/grammars/json");
    let packages = tempfile::tempdir().unwrap();
    let manifest = read_manifest(&fixture).unwrap();
    install_package(packages.path(), &fixture, None, &manifest).unwrap();
    let loaded = GrammarRegistry::new(Some(packages.path().to_path_buf()))
        .load("json")
        .unwrap();
    let config = LanguageConfig::new("json", loaded.language().clone(), "")
        .unwrap()
        .with_indents(indents);
    let mut syntax = Syntax::new(Arc::new(config)).unwrap();
    let rope = Rope::from_str(text);
    syntax.parse(&rope, Duration::from_secs(10)).unwrap();
    (0..rope.len_lines())
        .map(|row| syntax.indent_columns(&rope, row, WIDTHS))
        .collect()
}

fn some(columns: &[usize]) -> Vec<Option<usize>> {
    columns.iter().copied().map(Some).collect()
}

const NESTED: &str = "[\n[\n1\n]\n]";

#[test]
fn begin_and_branch_nest() {
    let query = r#"(array) @indent.begin "]" @indent.branch"#;
    assert_eq!(indents(NESTED, query), some(&[0, 4, 8, 4, 0]));
}

#[test]
fn align_follows_the_opening_delimiter() {
    let query = r#"((array) @indent.align
        (#set! indent.open_delimiter "[") (#set! indent.close_delimiter "]"))"#;
    // Text after `[` aligns with it; a `[` that ends its line hangs.
    assert_eq!(indents("[1,\n2]", query), some(&[0, 1]));
    assert_eq!(indents("[\n2\n]", query)[1], Some(4));
}

#[test]
fn neovim_predicates_are_applied() {
    let lua = r#"((array) @indent.begin (#lua-match? @indent.begin "^%[\n%["))"#;
    assert_eq!(indents(NESTED, lua)[2], Some(4));
    let parent = r"((array) @indent.begin (#not-has-parent? @indent.begin array))";
    assert_eq!(indents(NESTED, parent)[2], Some(4));
    let kind = r#"((array (_) @_first) @indent.begin (#not-kind-eq? @_first "array"))"#;
    assert_eq!(indents(NESTED, kind)[2], Some(4));
    let unknown = r"((array) @indent.begin (#mystery? @indent.begin))";
    assert_eq!(indents(NESTED, unknown)[2], Some(0));
}

#[test]
fn auto_and_no_query_leave_the_line_alone() {
    assert_eq!(indents("[\n1\n]", r"(array) @indent.auto")[1], None);
    assert_eq!(indents("[\n1\n]", "")[1], None);
    assert_eq!(indents("[\n1\n]", "(nothing) @indent.begin")[1], None);
}
