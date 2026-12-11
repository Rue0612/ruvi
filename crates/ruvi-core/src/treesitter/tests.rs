use std::path::Path;
use std::time::Duration;

use ropey::Rope;

use super::{LanguageId, Syntax, SyntaxError};
use crate::buffer::Buffer;
use crate::coords::{ByteIdx, CharIdx};
use crate::tx::{ChangeSet, Edit, Transaction, TxOrigin};

const BUDGET: Duration = Duration::from_secs(5);

/// Returns `(text, capture name)` pairs for every highlight span in the buffer.
fn spans(syntax: &Syntax, rope: &Rope) -> Vec<(String, String)> {
    syntax
        .highlights(rope, 0..rope.len_bytes(), BUDGET)
        .into_iter()
        .map(|span| {
            (
                rope.byte_slice(span.start_byte..span.end_byte).to_string(),
                syntax.capture_name(span.capture).to_owned(),
            )
        })
        .collect()
}

fn has(spans: &[(String, String)], text: &str, capture: &str) -> bool {
    spans.iter().any(|(t, c)| t == text && c == capture)
}

#[test]
fn every_bundled_grammar_loads_and_its_queries_compile() {
    for lang in LanguageId::ALL {
        assert!(lang.is_available(), "{} not compiled in", lang.name());
        let config = lang.config().expect("query compiles").expect("available");
        assert!(
            !config.highlights().capture_names().is_empty(),
            "{} has no highlight captures",
            lang.name()
        );
        Syntax::new(lang).expect("parser accepts grammar ABI");
    }
}

#[test]
fn names_round_trip() {
    for lang in LanguageId::ALL {
        assert_eq!(LanguageId::from_name(lang.name()), Some(lang));
    }
    assert_eq!(LanguageId::from_name("sh"), Some(LanguageId::Bash));
    assert_eq!(LanguageId::from_name("nope"), None);
}

#[test]
fn detects_language_from_path() {
    let cases = [
        ("src/main.rs", Some(LanguageId::Rust)),
        ("a/b.c", Some(LanguageId::C)),
        ("a/b.h", Some(LanguageId::C)),
        ("x.hpp", Some(LanguageId::Cpp)),
        ("x.CC", Some(LanguageId::Cpp)),
        ("run.sh", Some(LanguageId::Bash)),
        ("/home/rue/.bashrc", Some(LanguageId::Bash)),
        ("PKGBUILD", Some(LanguageId::Bash)),
        ("fix.patch", Some(LanguageId::Diff)),
        ("index.html", Some(LanguageId::Html)),
        ("package.json", Some(LanguageId::Json)),
        ("init.lua", Some(LanguageId::Lua)),
        ("README.md", Some(LanguageId::Markdown)),
        ("Cargo.toml", Some(LanguageId::Toml)),
        ("Cargo.lock", Some(LanguageId::Toml)),
        ("notes.txt", None),
        ("Makefile", None),
    ];
    for (path, expected) in cases {
        assert_eq!(LanguageId::from_path(Path::new(path)), expected, "{path}");
    }
}

#[test]
fn highlights_rust_source() {
    let rope = Rope::from_str("fn main() {\n    let s = \"hi\";\n}\n");
    let mut syntax = Syntax::new(LanguageId::Rust).unwrap();
    syntax.parse(&rope, BUDGET).unwrap();
    let spans = spans(&syntax, &rope);
    assert!(has(&spans, "fn", "keyword"), "{spans:?}");
    assert!(has(&spans, "let", "keyword"), "{spans:?}");
    assert!(has(&spans, "main", "function"), "{spans:?}");
    assert!(has(&spans, "\"hi\"", "string"), "{spans:?}");
}

#[test]
fn cpp_inherits_c_highlights() {
    let rope = Rope::from_str("int main() { return 0; }\n");
    let mut syntax = Syntax::new(LanguageId::Cpp).unwrap();
    syntax.parse(&rope, BUDGET).unwrap();
    let spans = spans(&syntax, &rope);
    // `return` is only highlighted by the inherited C query.
    assert!(has(&spans, "return", "keyword"), "{spans:?}");
}

#[test]
fn spans_are_sorted_disjoint_and_inner_nodes_win() {
    // The escape sequence sits inside the string node and must keep its own capture.
    let rope = Rope::from_str("fn f() { let s = \"a\\nb\"; }\n");
    let mut syntax = Syntax::new(LanguageId::Rust).unwrap();
    syntax.parse(&rope, BUDGET).unwrap();
    let raw = syntax.highlights(&rope, 0..rope.len_bytes(), BUDGET);
    for pair in raw.windows(2) {
        assert!(pair[0].end_byte <= pair[1].start_byte, "{raw:?}");
    }
    let spans = spans(&syntax, &rope);
    assert!(has(&spans, "\\n", "escape"), "{spans:?}");
    assert!(has(&spans, "\"a", "string"), "{spans:?}");
}

#[test]
fn highlights_only_the_requested_viewport() {
    let text: String = (0..200).map(|i| format!("fn f{i}() {{}}\n")).collect();
    let rope = Rope::from_str(&text);
    let mut syntax = Syntax::new(LanguageId::Rust).unwrap();
    syntax.parse(&rope, BUDGET).unwrap();
    let start = rope.line_to_byte(100);
    let end = rope.line_to_byte(102);
    let spans = syntax.highlights(&rope, start..end, BUDGET);
    assert!(!spans.is_empty());
    assert!(
        spans
            .iter()
            .all(|s| s.start_byte >= start && s.end_byte <= end)
    );
}

#[test]
fn incremental_parse_matches_a_fresh_parse() {
    let mut buf = Buffer::from_rope(Rope::from_str("fn main() {}\n"));
    let mut syntax = Syntax::new(LanguageId::Rust).unwrap();
    syntax.parse(buf.rope(), BUDGET).unwrap();

    let insert = "\n    let x = 1;\n";
    let tx = Transaction::new(
        ChangeSet::single(Edit::new(ByteIdx(11), ByteIdx(11), insert), buf.rope()).unwrap(),
        Some(CharIdx(11)),
        Some(CharIdx(11 + insert.len())),
        None,
        TxOrigin::User,
    );
    let edits = buf.commit(tx).unwrap();
    syntax.edit(&edits);
    syntax.parse(buf.rope(), BUDGET).unwrap();

    let mut fresh = Syntax::new(LanguageId::Rust).unwrap();
    fresh.parse(buf.rope(), BUDGET).unwrap();
    let incremental = syntax.tree().unwrap().root_node().to_sexp();
    assert_eq!(incremental, fresh.tree().unwrap().root_node().to_sexp());
    assert!(incremental.contains("let_declaration"), "{incremental}");
    assert!(has(&spans(&syntax, buf.rope()), "let", "keyword"));
}

#[test]
fn parse_times_out_and_keeps_the_old_tree() {
    let text: String = (0..20_000)
        .map(|i| format!("fn f{i}() {{ let x = {i}; }}\n"))
        .collect();
    let big = Rope::from_str(&text);

    // A large input with a zero budget must be cancelled by `progress_callback`.
    let mut fresh = Syntax::new(LanguageId::Rust).unwrap();
    assert_eq!(fresh.parse(&big, Duration::ZERO), Err(SyntaxError::Timeout));
    assert!(fresh.tree().is_none());

    // After a timeout the parser is reset, so a generous budget succeeds.
    fresh.parse(&big, BUDGET).unwrap();
    assert_eq!(fresh.tree().unwrap().root_node().child_count(), 20_000);

    // Prepend a huge block: the re-parse times out but the edited old tree stays.
    let mut buf = Buffer::from_rope(big);
    let prefix: String = (0..20_000)
        .map(|i| format!("struct S{i} {{ a: u8 }}\n"))
        .collect();
    let tx = Transaction::new(
        ChangeSet::single(Edit::new(ByteIdx(0), ByteIdx(0), prefix), buf.rope()).unwrap(),
        None,
        None,
        None,
        TxOrigin::User,
    );
    let edits = buf.commit(tx).unwrap();
    fresh.edit(&edits);
    assert_eq!(
        fresh.parse(buf.rope(), Duration::ZERO),
        Err(SyntaxError::Timeout)
    );
    assert!(fresh.tree().is_some(), "old tree is kept after a timeout");
}

#[test]
fn every_language_parses_a_sample() {
    let samples = [
        (LanguageId::Bash, "echo \"hi\" | grep h\n", "echo"),
        (LanguageId::C, "int x = 1;\n", "int"),
        (
            LanguageId::Diff,
            "--- a\n+++ b\n@@ -1 +1 @@\n-x\n+y\n",
            "+y",
        ),
        (LanguageId::Html, "<p class=\"a\">hi</p>\n", "p"),
        (LanguageId::Json, "{\"a\": true}\n", "true"),
        (LanguageId::Lua, "local x = 1\n", "local"),
        (LanguageId::Markdown, "# Title\n\ntext\n", "#"),
        (LanguageId::MarkdownInline, "some `code` here", "code"),
        (LanguageId::Toml, "[package]\nname = \"ruvi\"\n", "\"ruvi\""),
    ];
    for (lang, src, highlighted) in samples {
        let rope = Rope::from_str(src);
        let mut syntax = Syntax::new(lang).unwrap();
        syntax.parse(&rope, BUDGET).unwrap();
        let root = syntax.tree().unwrap().root_node();
        assert!(!root.has_error(), "{}: {}", lang.name(), root.to_sexp());
        let spans = spans(&syntax, &rope);
        assert!(
            spans.iter().any(|(t, _)| t == highlighted),
            "{}: `{highlighted}` not highlighted in {spans:?}",
            lang.name()
        );
    }
}
