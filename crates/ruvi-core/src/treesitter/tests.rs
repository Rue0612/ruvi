use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use ropey::Rope;

use super::{
    GrammarError, GrammarManifest, GrammarRegistry, LanguageConfig, Syntax, SyntaxError,
    install_package, read_manifest, remove_package,
};
use crate::buffer::Buffer;
use crate::coords::{ByteIdx, CharIdx};
use crate::tx::{ChangeSet, Edit, Transaction, TxOrigin};

const BUDGET: Duration = Duration::from_secs(5);

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/grammars/json")
}

fn json_manifest() -> GrammarManifest {
    read_manifest(&fixture()).unwrap()
}

/// A temporary packages directory with the JSON grammar package installed.
fn packages_with_json() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    install_package(tmp.path(), &fixture(), None, &json_manifest()).unwrap();
    let dir = tmp.path().to_path_buf();
    (tmp, dir)
}

/// The JSON grammar, compiled once for the whole test binary.
fn json() -> Arc<LanguageConfig> {
    static JSON: OnceLock<(tempfile::TempDir, Arc<LanguageConfig>)> = OnceLock::new();
    JSON.get_or_init(|| {
        let (tmp, packages) = packages_with_json();
        let config = GrammarRegistry::new(Some(packages)).load("json").unwrap();
        (tmp, config)
    })
    .1
    .clone()
}

fn json_syntax() -> Syntax {
    Syntax::new(json()).unwrap()
}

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

fn commit(buf: &mut Buffer, at: usize, text: String) -> Vec<crate::tx::InputEdit> {
    let tx = Transaction::new(
        ChangeSet::single(Edit::new(ByteIdx(at), ByteIdx(at), text), buf.rope()).unwrap(),
        Some(CharIdx(at)),
        None,
        None,
        TxOrigin::User,
    );
    buf.commit(tx).unwrap()
}

/// A JSON array with `n` objects, one per line.
fn big_json(n: usize) -> String {
    let items: Vec<String> = (0..n)
        .map(|i| format!("{{\"k{i}\": [{i}, true]}}"))
        .collect();
    format!("[\n{}\n]\n", items.join(",\n"))
}

#[test]
fn no_grammars_without_packages() {
    let registry = GrammarRegistry::new(None);
    assert_eq!(registry.available(), [] as [&str; 0]);
    assert_eq!(registry.detect(Path::new("main.rs")), None);
    assert_eq!(
        registry.load("rust").unwrap_err(),
        GrammarError::NotFound("rust".into())
    );
}

#[test]
fn installed_package_is_detected_compiled_once_and_cached() {
    let (_tmp, packages) = packages_with_json();
    let registry = GrammarRegistry::new(Some(packages.clone()));
    assert_eq!(registry.available(), vec!["json".to_owned()]);
    assert_eq!(
        registry.detect(Path::new("a/package.json")).as_deref(),
        Some("json")
    );
    assert_eq!(
        registry.detect(Path::new("x.JSONC")).as_deref(),
        Some("json")
    );
    assert_eq!(
        registry.detect(Path::new(".prettierrc")).as_deref(),
        Some("json")
    );
    assert_eq!(registry.detect(Path::new("notes.txt")), None);

    // Nothing is compiled until the grammar is first requested.
    let lib = packages.join("json/lib");
    assert!(!lib.exists());
    let config = registry.load("json").expect("package compiles and loads");
    assert_eq!(config.name(), "json");
    assert!(Arc::ptr_eq(&config, &registry.load("json").unwrap()));
    let cached = std::fs::read_dir(&lib)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();

    // A fresh registry reuses the cached parser instead of recompiling.
    let mtime = std::fs::metadata(&cached).unwrap().modified().unwrap();
    GrammarRegistry::new(Some(packages)).load("json").unwrap();
    assert_eq!(
        std::fs::metadata(&cached).unwrap().modified().unwrap(),
        mtime
    );
}

#[test]
fn disabled_grammars_are_not_detected_or_loaded() {
    let (_tmp, packages) = packages_with_json();
    let registry = GrammarRegistry::new(Some(packages)).with_disabled(["json"]);
    assert_eq!(registry.detect(Path::new("a.json")), None);
    assert_eq!(
        registry.load("json").unwrap_err(),
        GrammarError::Disabled("json".into())
    );
    assert_eq!(registry.available(), [] as [&str; 0]);
}

#[test]
fn install_and_remove_packages() {
    let tmp = tempfile::tempdir().unwrap();
    let mut registry = GrammarRegistry::new(Some(tmp.path().to_path_buf()));
    assert_eq!(registry.available(), [] as [&str; 0]);

    let dir = install_package(tmp.path(), &fixture(), None, &json_manifest()).unwrap();
    assert!(dir.join("src/parser.c").is_file());
    assert!(dir.join("queries/highlights.scm").is_file());
    assert_eq!(read_manifest(&dir).unwrap(), json_manifest());
    registry.rescan();
    assert_eq!(registry.available(), vec!["json".to_owned()]);

    assert!(remove_package(tmp.path(), "json").unwrap());
    assert!(!remove_package(tmp.path(), "json").unwrap());
    assert!(remove_package(tmp.path(), "../etc").is_err());
    registry.rescan();
    assert_eq!(registry.available(), [] as [&str; 0]);
}

#[test]
fn invalid_packages_are_rejected_or_skipped() {
    let (_tmp, packages) = packages_with_json();
    let bad_name = GrammarManifest {
        name: "../evil".into(),
        ..GrammarManifest::default()
    };
    assert!(install_package(&packages, &fixture(), None, &bad_name).is_err());
    let no_source = tempfile::tempdir().unwrap();
    assert!(install_package(&packages, no_source.path(), None, &json_manifest()).is_err());

    // A directory with a broken manifest is ignored instead of failing everything.
    std::fs::create_dir_all(packages.join("broken")).unwrap();
    std::fs::write(packages.join("broken/grammar.toml"), "name = \"a/b\"\n").unwrap();
    let registry = GrammarRegistry::new(Some(packages));
    assert_eq!(registry.available(), vec!["json".to_owned()]);
}

#[test]
fn missing_parser_source_is_a_load_error() {
    let (_tmp, packages) = packages_with_json();
    std::fs::remove_file(packages.join("json/src/parser.c")).unwrap();
    let registry = GrammarRegistry::new(Some(packages));
    assert!(matches!(
        registry.load("json"),
        Err(GrammarError::Load { .. })
    ));
}

#[test]
fn highlights_source() {
    let rope = Rope::from_str("{\"a\": [1, true, null, \"s\"]}\n");
    let mut syntax = json_syntax();
    syntax.parse(&rope, BUDGET).unwrap();
    assert!(!syntax.tree().unwrap().root_node().has_error());
    let spans = spans(&syntax, &rope);
    assert!(has(&spans, "1", "number"), "{spans:?}");
    assert!(has(&spans, "true", "constant.builtin"), "{spans:?}");
    assert!(has(&spans, "\"s\"", "string"), "{spans:?}");
}

#[test]
fn spans_are_disjoint_inner_nodes_win_then_earliest_pattern() {
    let rope = Rope::from_str("{\"key\": \"a\\nb\"}\n");
    let mut syntax = json_syntax();
    syntax.parse(&rope, BUDGET).unwrap();
    let raw = syntax.highlights(&rope, 0..rope.len_bytes(), BUDGET);
    for pair in raw.windows(2) {
        assert!(pair[0].end_byte <= pair[1].start_byte, "{raw:?}");
    }
    let spans = spans(&syntax, &rope);
    // `(pair key: _) @string.special.key` comes before `(string) @string`.
    assert!(has(&spans, "\"key\"", "string.special.key"), "{spans:?}");
    // The escape sequence is nested inside the string node and keeps its own capture.
    assert!(has(&spans, "\\n", "escape"), "{spans:?}");
    assert!(has(&spans, "\"a", "string"), "{spans:?}");
}

#[test]
fn highlights_only_the_requested_viewport() {
    let rope = Rope::from_str(&big_json(200));
    let mut syntax = json_syntax();
    syntax.parse(&rope, BUDGET).unwrap();
    let start = rope.line_to_byte(100);
    let end = rope.line_to_byte(102);
    let spans = syntax.highlights(&rope, start..end, BUDGET);
    assert_ne!(spans, [] as [_; 0]);
    assert!(
        spans
            .iter()
            .all(|s| s.start_byte >= start && s.end_byte <= end)
    );
}

#[test]
fn incremental_parse_matches_a_fresh_parse() {
    let mut buf = Buffer::from_rope(Rope::from_str("[1, 2]\n"));
    let mut syntax = json_syntax();
    syntax.parse(buf.rope(), BUDGET).unwrap();

    let edits = commit(&mut buf, 5, ", {\"x\": null}".to_owned());
    syntax.edit(&edits);
    syntax.parse(buf.rope(), BUDGET).unwrap();

    let mut fresh = json_syntax();
    fresh.parse(buf.rope(), BUDGET).unwrap();
    let incremental = syntax.tree().unwrap().root_node().to_sexp();
    assert_eq!(incremental, fresh.tree().unwrap().root_node().to_sexp());
    assert!(incremental.contains("object"), "{incremental}");
    assert!(has(&spans(&syntax, buf.rope()), "null", "constant.builtin"));
}

#[test]
fn parse_pauses_on_timeout_and_resumes_across_calls() {
    let big = Rope::from_str(&big_json(40_000));
    let mut syntax = json_syntax();
    assert_eq!(
        syntax.parse(&big, Duration::ZERO),
        Err(SyntaxError::Timeout)
    );
    assert!(syntax.is_paused());
    assert!(syntax.tree().is_none());

    // Tiny budgets eventually finish because each call resumes the paused parse.
    let mut calls = 1;
    while syntax.parse(&big, Duration::from_micros(500)).is_err() {
        calls += 1;
        assert!(calls < 100_000, "parse never finished");
    }
    assert!(calls > 1, "the parse should have needed several slices");
    assert!(!syntax.is_paused());
    let root = syntax.tree().unwrap().root_node();
    assert!(!root.has_error());
    assert_eq!(root.child(0).unwrap().named_child_count(), 40_000);
}

#[test]
fn edit_discards_a_paused_parse_and_keeps_the_old_tree() {
    let mut buf = Buffer::from_rope(Rope::from_str("[0]\n"));
    let mut syntax = json_syntax();
    syntax.parse(buf.rope(), BUDGET).unwrap();

    let items: String = (1..40_000).map(|i| format!(", {i}")).collect();
    let edits = commit(&mut buf, 2, items);
    syntax.edit(&edits);
    assert_eq!(
        syntax.parse(buf.rope(), Duration::ZERO),
        Err(SyntaxError::Timeout)
    );
    assert!(syntax.tree().is_some(), "old tree is kept while paused");

    // Editing while paused must restart from the new text, not resume stale work.
    let edits = commit(&mut buf, 2, ", 40000".to_owned());
    syntax.edit(&edits);
    assert!(!syntax.is_paused());
    syntax.parse(buf.rope(), BUDGET).unwrap();

    let mut fresh = json_syntax();
    fresh.parse(buf.rope(), BUDGET).unwrap();
    let root = syntax.tree().unwrap().root_node();
    assert_eq!(root.to_sexp(), fresh.tree().unwrap().root_node().to_sexp());
    assert_eq!(root.child(0).unwrap().named_child_count(), 40_001);
}

#[test]
fn fold_ranges_follow_neovim_rules() {
    use super::FoldRange;
    let text = "{\n  \"a\": [\n    1,\n    2\n  ],\n  \"b\": 3,\n  \"c\": {}\n}\n";
    let rope = Rope::from_str(text);
    let mut syntax = json_syntax();
    syntax.parse(&rope, BUDGET).unwrap();
    // The object spans rows 0..7; `"a": [...]` (pair + array) starts on row 1.
    // Single-row nodes (`"b": 3`, `{}`) do not fold.
    assert_eq!(
        syntax.fold_ranges(&rope),
        vec![
            FoldRange {
                start_row: 0,
                end_row: 7
            },
            FoldRange {
                start_row: 1,
                end_row: 4
            },
        ]
    );
}

#[test]
fn folds_starting_in_rows_match_the_whole_file_query() {
    let text =
        "{\n  \"a\": [\n    1,\n    2\n  ],\n  \"b\": {\n    \"c\": [\n      3\n    ]\n  }\n}\n";
    let rope = Rope::from_str(text);
    let mut syntax = json_syntax();
    syntax.parse(&rope, BUDGET).unwrap();
    let all = syntax.fold_ranges(&rope);
    assert!(all.len() >= 4, "{all:?}");
    for start in 0..12 {
        for end in start..13 {
            let want: Vec<_> = all
                .iter()
                .filter(|f| (start..end).contains(&f.start_row))
                .copied()
                .collect();
            assert_eq!(
                syntax.fold_ranges_starting_in(&rope, start..end),
                want,
                "rows {start}..{end}"
            );
        }
    }
}

#[test]
fn grammars_without_folds_have_no_ranges() {
    let rope = Rope::from_str("[\n1\n]\n");
    let config = json();
    let bare = LanguageConfig::new("bare", config.language().clone(), "").unwrap();
    assert!(bare.folds().is_none());
    // A folds query that does not compile is ignored instead of failing the grammar.
    let broken = LanguageConfig::new("broken", config.language().clone(), "")
        .unwrap()
        .with_folds("(no_such_node) @fold");
    assert!(broken.folds().is_none());
    let mut syntax = Syntax::new(Arc::new(bare)).unwrap();
    syntax.parse(&rope, BUDGET).unwrap();
    assert_eq!(syntax.fold_ranges(&rope), [] as [_; 0]);
}

/// indent-blankline scope cases recorded from Neovim 0.9.5 + ibl (master
/// 241f445, default setup) with this JSON grammar compiled as its parser:
/// (name, text, shiftwidth, cursor, virtual text rows as (row, chars,
/// colors `I`/`S`/`w`, underline `u`/`-`), underlined text (row, start, end)).
type ScopeVt = (usize, &'static str, &'static str, &'static str);
type ScopeCase = (
    &'static str,
    &'static str,
    u8,
    (usize, usize),
    &'static [ScopeVt],
    &'static [(usize, usize, usize)],
);
const IBL_SCOPE_CASES: &[ScopeCase] = &[
    (
        "top_object",
        "{\n    \"a\": 1,\n    \"b\": {\n        \"c\": [\n            1,\n\n            2\n        ],\n        \"d\": 3\n    },\n    \"e\": 4\n}",
        4,
        (1, 4),
        &[
            (1, "▎   ", "Swww", "----"),
            (2, "▎   ", "Swww", "----"),
            (3, "▎   ▎   ", "SwwwIwww", "--------"),
            (4, "▎   ▎   ▎   ", "SwwwIwwwIwww", "------------"),
            (5, "▎   ▎   ▎", "SwwwIwwwI", "---------"),
            (6, "▎   ▎   ▎   ", "SwwwIwwwIwww", "------------"),
            (7, "▎   ▎   ", "SwwwIwww", "--------"),
            (8, "▎   ▎   ", "SwwwIwww", "--------"),
            (9, "▎   ", "Swww", "----"),
            (10, "▎   ", "Swww", "----"),
        ],
        &[(0, 0, 1)],
    ),
    (
        "inner_object",
        "{\n    \"a\": 1,\n    \"b\": {\n        \"c\": [\n            1,\n\n            2\n        ],\n        \"d\": 3\n    },\n    \"e\": 4\n}",
        4,
        (3, 8),
        &[
            (1, "▎   ", "Iwww", "----"),
            (2, "▎   ", "Iwww", "----"),
            (3, "▎   ▎   ", "IwwwSwww", "--------"),
            (4, "▎   ▎   ▎   ", "IwwwSwwwIwww", "------------"),
            (5, "▎   ▎   ▎", "IwwwSwwwI", "---------"),
            (6, "▎   ▎   ▎   ", "IwwwSwwwIwww", "------------"),
            (7, "▎   ▎   ", "IwwwSwww", "--------"),
            (8, "▎   ▎   ", "IwwwSwww", "--------"),
            (9, "▎   ", "Iwww", "----"),
            (10, "▎   ", "Iwww", "----"),
        ],
        &[(2, 4, 10)],
    ),
    (
        "array",
        "{\n    \"a\": 1,\n    \"b\": {\n        \"c\": [\n            1,\n\n            2\n        ],\n        \"d\": 3\n    },\n    \"e\": 4\n}",
        4,
        (4, 12),
        &[
            (1, "▎   ", "Iwww", "----"),
            (2, "▎   ", "Iwww", "----"),
            (3, "▎   ▎   ", "IwwwIwww", "--------"),
            (4, "▎   ▎   ▎   ", "IwwwIwwwSwww", "------------"),
            (5, "▎   ▎   ▎", "IwwwIwwwS", "---------"),
            (6, "▎   ▎   ▎   ", "IwwwIwwwSwww", "------------"),
            (7, "▎   ▎   ", "IwwwIwww", "--------"),
            (8, "▎   ▎   ", "IwwwIwww", "--------"),
            (9, "▎   ", "Iwww", "----"),
            (10, "▎   ", "Iwww", "----"),
        ],
        &[(3, 8, 14)],
    ),
    (
        "array_blank",
        "{\n    \"a\": 1,\n    \"b\": {\n        \"c\": [\n            1,\n\n            2\n        ],\n        \"d\": 3\n    },\n    \"e\": 4\n}",
        4,
        (5, 0),
        &[
            (1, "▎   ", "Iwww", "----"),
            (2, "▎   ", "Iwww", "----"),
            (3, "▎   ▎   ", "IwwwIwww", "--------"),
            (4, "▎   ▎   ▎   ", "IwwwIwwwSwww", "------------"),
            (5, "▎   ▎   ▎", "IwwwIwwwS", "---------"),
            (6, "▎   ▎   ▎   ", "IwwwIwwwSwww", "------------"),
            (7, "▎   ▎   ", "IwwwIwww", "--------"),
            (8, "▎   ▎   ", "IwwwIwww", "--------"),
            (9, "▎   ", "Iwww", "----"),
            (10, "▎   ", "Iwww", "----"),
        ],
        &[(3, 8, 14)],
    ),
    (
        "closing_brace",
        "{\n    \"a\": 1,\n    \"b\": {\n        \"c\": [\n            1,\n\n            2\n        ],\n        \"d\": 3\n    },\n    \"e\": 4\n}",
        4,
        (9, 4),
        &[
            (1, "▎   ", "Iwww", "----"),
            (2, "▎   ", "Iwww", "----"),
            (3, "▎   ▎   ", "IwwwSwww", "--------"),
            (4, "▎   ▎   ▎   ", "IwwwSwwwIwww", "------------"),
            (5, "▎   ▎   ▎", "IwwwSwwwI", "---------"),
            (6, "▎   ▎   ▎   ", "IwwwSwwwIwww", "------------"),
            (7, "▎   ▎   ", "IwwwSwww", "--------"),
            (8, "▎   ▎   ", "IwwwSwww", "--------"),
            (9, "▎   ", "Iwww", "----"),
            (10, "▎   ", "Iwww", "----"),
        ],
        &[(2, 4, 10)],
    ),
    (
        "first_line",
        "{\n    \"a\": 1,\n    \"b\": {\n        \"c\": [\n            1,\n\n            2\n        ],\n        \"d\": 3\n    },\n    \"e\": 4\n}",
        4,
        (0, 0),
        &[
            (1, "▎   ", "Swww", "----"),
            (2, "▎   ", "Swww", "----"),
            (3, "▎   ▎   ", "SwwwIwww", "--------"),
            (4, "▎   ▎   ▎   ", "SwwwIwwwIwww", "------------"),
            (5, "▎   ▎   ▎", "SwwwIwwwI", "---------"),
            (6, "▎   ▎   ▎   ", "SwwwIwwwIwww", "------------"),
            (7, "▎   ▎   ", "SwwwIwww", "--------"),
            (8, "▎   ▎   ", "SwwwIwww", "--------"),
            (9, "▎   ", "Swww", "----"),
            (10, "▎   ", "Swww", "----"),
        ],
        &[(0, 0, 1)],
    ),
    (
        "last_line",
        "{\n    \"a\": 1,\n    \"b\": {\n        \"c\": [\n            1,\n\n            2\n        ],\n        \"d\": 3\n    },\n    \"e\": 4\n}",
        4,
        (11, 0),
        &[
            (1, "▎   ", "Swww", "----"),
            (2, "▎   ", "Swww", "----"),
            (3, "▎   ▎   ", "SwwwIwww", "--------"),
            (4, "▎   ▎   ▎   ", "SwwwIwwwIwww", "------------"),
            (5, "▎   ▎   ▎", "SwwwIwwwI", "---------"),
            (6, "▎   ▎   ▎   ", "SwwwIwwwIwww", "------------"),
            (7, "▎   ▎   ", "SwwwIwww", "--------"),
            (8, "▎   ▎   ", "SwwwIwww", "--------"),
            (9, "▎   ", "Swww", "----"),
            (10, "▎   ", "Swww", "----"),
        ],
        &[(0, 0, 1)],
    ),
    (
        "value_in_array",
        "{\n    \"a\": 1,\n    \"b\": {\n        \"c\": [\n            1,\n\n            2\n        ],\n        \"d\": 3\n    },\n    \"e\": 4\n}",
        4,
        (6, 12),
        &[
            (1, "▎   ", "Iwww", "----"),
            (2, "▎   ", "Iwww", "----"),
            (3, "▎   ▎   ", "IwwwIwww", "--------"),
            (4, "▎   ▎   ▎   ", "IwwwIwwwSwww", "------------"),
            (5, "▎   ▎   ▎", "IwwwIwwwS", "---------"),
            (6, "▎   ▎   ▎   ", "IwwwIwwwSwww", "------------"),
            (7, "▎   ▎   ", "IwwwIwww", "--------"),
            (8, "▎   ▎   ", "IwwwIwww", "--------"),
            (9, "▎   ", "Iwww", "----"),
            (10, "▎   ", "Iwww", "----"),
        ],
        &[(3, 8, 14)],
    ),
    (
        "sw2_outer",
        "[\n  {\n    \"x\": 1\n  },\n\n  {\n    \"y\": [1, 2]\n  }\n]",
        2,
        (2, 4),
        &[
            (1, "▎ ", "Iw", "--"),
            (2, "▎ ▎ ", "IwSw", "----"),
            (3, "▎ ", "Iw", "--"),
            (4, "▎", "I", "-"),
            (5, "▎ ", "Iw", "--"),
            (6, "▎ ▎ ", "IwIw", "----"),
            (7, "▎ ", "Iw", "--"),
        ],
        &[(1, 2, 3)],
    ),
    (
        "sw2_blank",
        "[\n  {\n    \"x\": 1\n  },\n\n  {\n    \"y\": [1, 2]\n  }\n]",
        2,
        (4, 0),
        &[
            (1, "▎ ", "Sw", "--"),
            (2, "▎ ▎ ", "SwIw", "----"),
            (3, "▎ ", "Sw", "--"),
            (4, "▎", "S", "-"),
            (5, "▎ ", "Sw", "--"),
            (6, "▎ ▎ ", "SwIw", "----"),
            (7, "▎ ", "Sw", "--"),
        ],
        &[(0, 0, 1)],
    ),
    (
        "sw2_second",
        "[\n  {\n    \"x\": 1\n  },\n\n  {\n    \"y\": [1, 2]\n  }\n]",
        2,
        (6, 9),
        &[
            (1, "▎ ", "Iw", "--"),
            (2, "▎ ▎ ", "IwIw", "----"),
            (3, "▎ ", "Iw", "--"),
            (4, "▎", "I", "-"),
            (5, "▎ ", "Iw", "--"),
            (6, "▎ ▎ ", "IwSw", "----"),
            (7, "▎ ", "Iw", "--"),
        ],
        &[(5, 2, 3)],
    ),
    (
        "inline_array",
        "[\n  {\n    \"x\": 1\n  },\n\n  {\n    \"y\": [1, 2]\n  }\n]",
        2,
        (6, 11),
        &[
            (1, "▎ ", "Iw", "--"),
            (2, "▎ ▎ ", "IwIw", "----"),
            (3, "▎ ", "Iw", "--"),
            (4, "▎", "I", "-"),
            (5, "▎ ", "Iw", "--"),
            (6, "▎ ▎ ", "IwSw", "----"),
            (7, "▎ ", "Iw", "--"),
        ],
        &[(5, 2, 3)],
    ),
    (
        "inline_object",
        "{\n    \"a\": {\"b\": 1,\n          \"c\": 2},\n    \"d\": 3\n}",
        4,
        (1, 12),
        &[
            (1, "▎   ", "Swww", "----"),
            (2, "▎   ▎     ", "SwwwIwwwww", "----------"),
            (3, "▎   ", "Swww", "----"),
        ],
        &[(0, 0, 1)],
    ),
    (
        "inline_object_cont",
        "{\n    \"a\": {\"b\": 1,\n          \"c\": 2},\n    \"d\": 3\n}",
        4,
        (2, 12),
        &[
            (1, "▎   ", "Iwww", "----"),
            (2, "▎   ▎     ", "IwwwSwwwww", "----uuuuuu"),
            (3, "▎   ", "Iwww", "----"),
        ],
        &[(1, 4, 17), (2, 4, 17)],
    ),
];

#[test]
fn indent_scope_matches_neovim() {
    use crate::editor::EditorState;
    use crate::indent_guides::GuideColor;

    let (_tmp, packages) = packages_with_json();
    let registry = Arc::new(GrammarRegistry::new(Some(packages)));
    let mut failures = Vec::new();
    for &(name, text, sw, (row, col), want_vt, want_ul) in IBL_SCOPE_CASES {
        let mut ed = EditorState::new();
        ed.set_grammar_registry(Arc::clone(&registry));
        let id = ed.open_text(text, Some(PathBuf::from("/nonexistent/x.json")));
        if let Some(buf) = ed.buffer_mut(id) {
            buf.options_mut().shiftwidth = sw;
        }
        let mut opts = ed.active_window().options.clone();
        opts.indent_guides = true;
        opts.indent_scope = true;
        ed.set_window_options(opts);
        ed.sync_visible_viewports(80, 30, |_, _| 0);
        while ed.sync_syntax(BUDGET) {}
        let rope = ed.active_buffer().rope().clone();
        let char_idx = rope.line_to_char(row) + col;
        ed.set_cursor(CharIdx(char_idx));
        let snap = ed.render_snapshot("NORMAL", None, None);
        let guides = &snap.windows[0].indent_guides;
        let mut got_vt = Vec::new();
        let mut got_ul = Vec::new();
        for (r, g) in guides {
            if !g.cells.is_empty() {
                let s: String = g.cells.iter().map(|c| c.ch).collect();
                let h: String = g
                    .cells
                    .iter()
                    .map(|c| match c.color {
                        GuideColor::Indent => 'I',
                        GuideColor::Scope => 'S',
                        GuideColor::Whitespace => 'w',
                    })
                    .collect();
                let u: String = g
                    .cells
                    .iter()
                    .map(|c| if c.underline { 'u' } else { '-' })
                    .collect();
                got_vt.push((r.0, s, h, u));
            }
            for &(a, b) in &g.underlines {
                got_ul.push((r.0, a, b));
            }
        }
        let want_vt: Vec<_> = want_vt
            .iter()
            .map(|&(r, s, h, u)| (r, s.to_owned(), h.to_owned(), u.to_owned()))
            .collect();
        if got_vt != want_vt || got_ul != want_ul {
            failures.push(format!(
                "[{name}]\n  got  {got_vt:?} {got_ul:?}\n  want {want_vt:?} {want_ul:?}"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn todo_comments_only_inside_comments() {
    use crate::editor::EditorState;
    use crate::todo_comments::{TodoKind, TodoRow};

    let (_tmp, packages) = packages_with_json();
    let registry = Arc::new(GrammarRegistry::new(Some(packages)));
    let mut ed = EditorState::new();
    ed.set_grammar_registry(registry);
    let text = "{\n  // TODO: first\n  //       more\n  \"k\": \"FIX: no\"\n}";
    ed.open_text(text, Some(PathBuf::from("/nonexistent/x.json")));
    let mut opts = ed.active_window().options.clone();
    opts.todo_comments = true;
    ed.set_window_options(opts);
    ed.sync_visible_viewports(80, 30, |_, _| 0);
    while ed.sync_syntax(BUDGET) {}
    let snap = ed.render_snapshot("NORMAL", None, None);
    let got: Vec<_> = snap.windows[0]
        .todo_comments
        .iter()
        .map(|(r, t)| (r.0, *t))
        .collect();
    assert_eq!(
        got,
        vec![
            (
                1,
                TodoRow {
                    kind: TodoKind::Todo,
                    badge: Some((4, 10)),
                    text: (9, 16),
                }
            ),
            (
                2,
                TodoRow {
                    kind: TodoKind::Todo,
                    badge: None,
                    text: (5, 15),
                }
            ),
        ]
    );
}
