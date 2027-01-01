//! Colors of one language inside another. Both are the JSON grammar, with
//! other queries.

use std::path::Path;
use std::time::{Duration, Instant};

use ropey::Rope;

use super::*;
use crate::coords::TextPoint;
use crate::treesitter::{install_package, read_manifest};

const BUDGET: Duration = Duration::from_secs(10);

/// The value of a pair is in the language that its key names.
const BY_KEY: &str = "(pair key: (string (string_content) @injection.language) \
                       value: (string (string_content) @injection.content))";

/// A folder with the JSON grammar as `outer`, which colors only its strings,
/// and `inner`, for `.in` files, which colors only numbers.
fn grammars(
    outer_injections: &str,
    inner_injections: &str,
) -> (tempfile::TempDir, GrammarRegistry) {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/grammars/json");
    let folder = tempfile::tempdir().unwrap();
    for (name, highlights, injections) in [
        ("outer", "(string) @string", outer_injections),
        ("inner", "(number) @number (null) @none", inner_injections),
    ] {
        let mut manifest = read_manifest(&fixture).unwrap();
        name.clone_into(&mut manifest.name);
        manifest.symbol = Some("json".into());
        manifest.file_types = vec![name[..2].to_owned()];
        manifest.url = None;
        let package = install_package(folder.path(), &fixture, None, &manifest).unwrap();
        std::fs::write(package.join("queries/highlights.scm"), highlights).unwrap();
        std::fs::write(package.join("queries/injections.scm"), injections).unwrap();
    }
    let registry = GrammarRegistry::new(Some(folder.path().to_path_buf()));
    registry.load("outer").unwrap();
    registry.load("inner").unwrap();
    (folder, registry)
}

fn parsed(registry: &GrammarRegistry, rope: &Rope) -> Syntax {
    let mut syntax = Syntax::new(registry.load("outer").unwrap()).unwrap();
    syntax.parse(rope, BUDGET).unwrap();
    syntax
}

/// The numbers of `text` that have their color.
fn numbers(registry: &GrammarRegistry, text: &str) -> Vec<String> {
    let rope = Rope::from_str(text);
    let syntax = parsed(registry, &rope);
    let rows = all_rows(&mut Colors::default(), registry, &syntax, &rope);
    rows.iter()
        .flat_map(|(row, colors)| colors.iter().map(|color| (row.0, *color)))
        .filter(|(_, (.., group))| *group == HighlightGroup::Number)
        .map(|(row, (from, to, _))| rope.line(row).byte_slice(from..to).to_string())
        .collect()
}

type Rows = BTreeMap<BufferRow, RowHighlights>;

fn all_rows(colors: &mut Colors, registry: &GrammarRegistry, syntax: &Syntax, rope: &Rope) -> Rows {
    let source = Source {
        registry,
        syntax,
        rope,
    };
    let mut rows = Rows::new();
    let all = 0..rope.len_lines();
    assert!(colors.rows(source, std::slice::from_ref(&all), BUDGET, &mut rows));
    rows
}

#[test]
fn the_text_names_its_language() {
    let (_folder, registry) = grammars(BY_KEY, "");
    let inside = |name: &str| numbers(&registry, &format!("{{\"{name}\": \"[1, 23]\"}}"));
    for name in ["inner", "INNER", "in", "inner,ignore", "inner {x}"] {
        assert_eq!(inside(name), ["1", "23"], "{name}");
    }
    let long = "inner,".repeat(MAX_LAYERS);
    for name in ["other", "", ",inner", "../inner", &long] {
        assert_eq!(inside(name), [] as [&str; 0], "{name}");
    }
}

#[test]
fn a_grammar_that_is_off_or_not_compiled_gives_no_colors() {
    let (folder, _) = grammars(BY_KEY, "");
    let text = "{\"inner\": \"[1]\"}";
    let off = GrammarRegistry::new(Some(folder.path().to_path_buf())).with_disabled(["inner"]);
    assert_eq!(numbers(&off, text), [] as [&str; 0]);

    let library = folder.path().join("inner/lib");
    std::fs::remove_dir_all(&library).unwrap();
    let registry = GrammarRegistry::new(Some(folder.path().to_path_buf()));
    assert_eq!(numbers(&registry, text), [] as [&str; 0]);
    assert!(!library.exists(), "coloring compiled a parser");
}

#[test]
fn the_query_names_the_language_and_never_its_own() {
    let as_language = |name: &str| {
        format!("((string_content) @injection.content (#set! injection.language \"{name}\"))")
    };
    let (_folder, registry) = grammars(&as_language("inner"), "");
    assert_eq!(numbers(&registry, "[\"[1]\", 2]"), ["1"]);

    let (_folder, registry) = grammars(&as_language("outer"), "");
    let rope = Rope::from_str("[\"[1]\"]");
    let syntax = parsed(&registry, &rope);
    let mut colors = Colors::default();
    let _ = all_rows(&mut colors, &registry, &syntax, &rope);
    assert!(colors.layers.is_empty());
}

/// The inner language colors over the outer one, and its plain text is plain.
#[test]
fn the_inner_language_is_on_top() {
    let (_folder, registry) = grammars(BY_KEY, "");
    let rope = Rope::from_str("{\"inner\": \"[1, null]\"}");
    let syntax = parsed(&registry, &rope);
    let rows = all_rows(&mut Colors::default(), &registry, &syntax, &rope);
    let string = HighlightGroup::String;
    assert_eq!(
        rows[&BufferRow(0)],
        [
            (1, 8, string),
            (10, 12, string),
            (12, 13, HighlightGroup::Number),
            (13, 15, string),
            (19, 21, string),
        ]
    );
}

/// The `>` of a quote in Markdown is not a part of the code in the quote, and
/// it is a child of the code's node.
#[test]
fn what_belongs_to_the_outer_language_is_left_out() {
    let arrays = |more: &str| {
        format!("((array) @injection.content (#set! injection.language \"inner\") {more})")
    };
    let (_folder, registry) = grammars(&arrays(""), "");
    assert_eq!(numbers(&registry, "[1, 2]"), [] as [&str; 0]);
    let (_folder, registry) = grammars(&arrays("(#set! injection.include-children)"), "");
    assert_eq!(numbers(&registry, "[1, 2]"), ["1", "2"]);
}

/// Languages that hold each other, over the same text, come to an end.
#[test]
fn languages_inside_each_other_have_a_limit() {
    let arrays_in = |name: &str| {
        format!(
            "((array) @injection.content (#set! injection.language \"{name}\") \
             (#set! injection.include-children))"
        )
    };
    let (_folder, registry) = grammars(&arrays_in("inner"), &arrays_in("outer"));
    let rope = Rope::from_str("[[1]]");
    let syntax = parsed(&registry, &rope);
    let mut colors = Colors::default();
    let _ = all_rows(&mut colors, &registry, &syntax, &rope);
    assert!(!colors.layers.is_empty() && colors.layers.len() <= MAX_DEPTH);
}

/// A file with strings in the inner language, some over the outer's escapes.
fn long_text() -> String {
    let row = "  {\"inner\": \"[1, [2, null], 3]\", \"x\": \"[4]\", \"in\": \"[5\\n, 6]\"},\n";
    format!("[\n{}7]\n", row.repeat(30))
}

/// Coloring with almost no time a frame gives the same colors as with enough.
#[test]
fn short_frames_find_the_same_colors() {
    let (_folder, registry) = grammars(BY_KEY, "");
    let rope = Rope::from_str(&long_text());
    let syntax = parsed(&registry, &rope);
    let wanted = all_rows(&mut Colors::default(), &registry, &syntax, &rope);
    let source = Source {
        registry: &registry,
        syntax: &syntax,
        rope: &rope,
    };
    let mut colors = Colors::default();
    let all = 0..rope.len_lines();
    // It grows, so that a busy machine gets there too.
    let mut budget = Duration::from_micros(100);
    let found = (0..10_000).find_map(|_| {
        let mut rows = Rows::new();
        budget += budget / 50;
        // Giving up has a test of its own.
        colors.tries = colors.tries.min(1);
        let done = colors.rows(source, std::slice::from_ref(&all), budget, &mut rows);
        done.then_some(rows)
    });
    assert_eq!(found.expect("the frames never stop"), wanted);
}

/// After each edit the kept trees give the same colors as new ones.
#[test]
fn colors_follow_edits() {
    let (_folder, registry) = grammars(BY_KEY, "");
    let mut rope = Rope::from_str(&long_text());
    let mut syntax = parsed(&registry, &rope);
    let mut colors = Colors::default();
    let _ = all_rows(&mut colors, &registry, &syntax, &rope);

    let inserted = ["8", "", "\n", "\"", "[9, 9]", "{\"in\": \"10\"}, ", "\\n"];
    // A fixed walk over the text, far enough apart to touch every part.
    let mut at = 0;
    for turn in 0..150 {
        at = (at * 31 + 977) % rope.len_bytes();
        let removed = (turn % 4).min(rope.len_bytes() - at);
        let new = inserted[turn % inserted.len()];
        let edit = replace(&mut rope, at..at + removed, new);
        syntax.edit(&[edit]);
        colors.edit(&[edit]);
        syntax.parse(&rope, BUDGET).unwrap();
        colors.forget();
        let kept = all_rows(&mut colors, &registry, &syntax, &rope);
        let fresh = all_rows(
            &mut Colors::default(),
            &registry,
            &parsed(&registry, &rope),
            &rope,
        );
        assert_eq!(kept, fresh, "turn {turn}: {new:?} at {at}");
        assert!(colors.layers.len() <= MAX_LAYERS);
    }
}

fn replace(rope: &mut Rope, bytes: Range<usize>, new: &str) -> InputEdit {
    let point = |rope: &Rope, byte: usize| {
        let row = rope.byte_to_line(byte);
        TextPoint {
            row,
            column: byte - rope.line_to_byte(row),
        }
    };
    let (start_position, old_end_position) = (point(rope, bytes.start), point(rope, bytes.end));
    let (from, to) = (rope.byte_to_char(bytes.start), rope.byte_to_char(bytes.end));
    rope.remove(from..to);
    rope.insert(from, new);
    let new_end_byte = bytes.start + new.len();
    InputEdit {
        start_byte: bytes.start,
        old_end_byte: bytes.end,
        new_end_byte,
        start_position,
        old_end_position,
        new_end_position: point(rope, new_end_byte),
    }
}

#[test]
fn paint_goes_over_paint() {
    let text = Some(HighlightGroup::String);
    let code = Some(HighlightGroup::Number);
    let over = |under: &[(usize, usize)], top: &[(usize, usize)]| -> Vec<(Range<usize>, bool)> {
        let paint = |ranges: &[(usize, usize)], color| -> Vec<Paint> {
            ranges.iter().map(|&(from, to)| (from..to, color)).collect()
        };
        paint_over(paint(under, text), paint(top, code))
            .into_iter()
            .map(|(bytes, color)| (bytes, color == code))
            .collect()
    };
    assert_eq!(
        over(&[(0, 10)], &[(2, 4), (4, 5)]),
        [(0..2, false), (2..4, true), (4..5, true), (5..10, false)]
    );
    assert_eq!(
        over(&[(0, 3), (4, 6), (7, 9)], &[(2, 8)]),
        [(0..2, false), (2..8, true), (8..9, false)]
    );
    assert_eq!(
        over(&[(5, 6)], &[(0, 1), (5, 6), (8, 9)]),
        [(0..1, true), (5..6, true), (8..9, true)]
    );
}

/// A frame without time for new rows still shows the colors it knows.
#[test]
fn known_rows_keep_their_colors_when_the_time_runs_out() {
    let (_folder, registry) = grammars(BY_KEY, "");
    let rope = Rope::from_str("[\n\"a\",\n\"b\"\n]\n");
    let syntax = parsed(&registry, &rope);
    let source = Source {
        registry: &registry,
        syntax: &syntax,
        rope: &rope,
    };
    let mut colors = Colors::default();
    let mut frame = |rows: Range<usize>, budget| {
        let mut out = Rows::new();
        let done = colors.rows(source, std::slice::from_ref(&rows), budget, &mut out);
        (done, out.into_keys().map(|row| row.0).collect::<Vec<_>>())
    };
    assert_eq!(frame(2..3, BUDGET), (true, vec![2]));
    assert_eq!(frame(0..4, Duration::ZERO), (false, vec![2]));
    assert_eq!(frame(0..4, BUDGET), (true, vec![1, 2]));
}

/// Rows that take too long keep what was found, and the frames stop.
#[test]
fn rows_that_never_finish_are_given_up() {
    let (_folder, registry) = grammars(BY_KEY, "");
    let rope = Rope::from_str(&format!("[{}1]", "\"a\", ".repeat(20_000)));
    let syntax = parsed(&registry, &rope);
    let source = Source {
        registry: &registry,
        syntax: &syntax,
        rope: &rope,
    };
    let mut colors = Colors::default();
    let mut frame = || {
        let mut rows = Rows::new();
        let all = 0..rope.len_lines();
        let budget = Duration::from_micros(50);
        let done = colors.rows(source, std::slice::from_ref(&all), budget, &mut rows);
        done.then_some(rows)
    };
    let frames = (1..=100).find(|_| frame().is_some());
    assert_eq!(frames, Some(MAX_TRIES as usize));
}

#[test]
fn a_deadline_that_passed_finds_nothing() {
    let (_folder, registry) = grammars(BY_KEY, "");
    let rope = Rope::from_str("[1]");
    let syntax = parsed(&registry, &rope);
    let source = Source {
        registry: &registry,
        syntax: &syntax,
        rope: &rope,
    };
    let found = Colors::default().find(source, 0..3, Instant::now());
    assert_eq!(found, (Vec::new(), 0));
}
