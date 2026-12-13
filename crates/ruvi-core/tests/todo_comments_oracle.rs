//! todo-comments.nvim oracle: extmarks recorded from the real plugin
//! (commit 31e3c38, headless Neovim 0.9.5, Lua buffers, `signs = false`).
//!
//! Each case is `(name, text, [(row, start_col, end_col, hl_group)])`. The
//! Lua comment ranges that tree-sitter would capture are found by a small
//! scanner here, so the test needs no Lua grammar.

use ruvi_core::todo_comments::{TodoKind, compute};

type Mark = (usize, usize, usize, &'static str);

const CASES: &[(&str, &str, &[Mark])] = &[
    (
        "basic",
        "-- TODO: fix this\nlocal x = 1",
        &[(0, 2, 8, "TodoBgTODO"), (0, 7, 17, "TodoFgTODO")],
    ),
    ("no_colon", "-- TODO fix this\nlocal x = 1", &[]),
    (
        "space_colon",
        "-- TODO : spaced\nx = 1",
        &[(0, 2, 8, "TodoBgTODO"), (0, 7, 16, "TodoFgTODO")],
    ),
    (
        "fixme",
        "-- FIXME: broken",
        &[(0, 2, 9, "TodoBgFIX"), (0, 8, 16, "TodoFgFIX")],
    ),
    (
        "alts",
        "-- BUG: a\n-- XXX: b\n-- WARNING: c\n-- INFO: d\n-- PERF: e\n-- OPTIMIZE: f\n-- TESTING: g\n-- HACK: h\n-- NOTE: i",
        &[
            (0, 2, 7, "TodoBgFIX"),
            (0, 6, 9, "TodoFgFIX"),
            (1, 2, 7, "TodoBgWARN"),
            (1, 6, 9, "TodoFgWARN"),
            (2, 2, 11, "TodoBgWARN"),
            (2, 10, 13, "TodoFgWARN"),
            (3, 2, 8, "TodoBgNOTE"),
            (3, 7, 10, "TodoFgNOTE"),
            (4, 2, 8, "TodoBgPERF"),
            (4, 7, 10, "TodoFgPERF"),
            (5, 2, 12, "TodoBgPERF"),
            (5, 11, 14, "TodoFgPERF"),
            (6, 2, 11, "TodoBgTEST"),
            (6, 10, 13, "TodoFgTEST"),
            (7, 2, 8, "TodoBgHACK"),
            (7, 7, 10, "TodoFgHACK"),
            (8, 2, 8, "TodoBgNOTE"),
            (8, 7, 10, "TodoFgNOTE"),
        ],
    ),
    ("lowercase", "-- todo: lower", &[]),
    ("in_string", "local s = \"TODO: not a comment\"", &[]),
    (
        "code_then_comment",
        "local x = 1 -- TODO: trailing",
        &[(0, 14, 20, "TodoBgTODO"), (0, 19, 29, "TodoFgTODO")],
    ),
    (
        "two_keywords",
        "-- NOTE: see TODO: later",
        &[(0, 12, 18, "TodoBgTODO"), (0, 17, 24, "TodoFgTODO")],
    ),
    ("prefix_word", "-- XTODO: no\n-- MYTODO: no", &[]),
    (
        "multiline",
        "-- TODO: first line\n--       second line\n--   third\nlocal y = 2\n-- after",
        &[
            (0, 2, 8, "TodoBgTODO"),
            (0, 7, 19, "TodoFgTODO"),
            (1, 3, 20, "TodoFgTODO"),
            (2, 3, 10, "TodoFgTODO"),
        ],
    ),
    (
        "multiline_short",
        "  -- TODO: a\n  --\n  -- more text here",
        &[(0, 4, 10, "TodoBgTODO"), (0, 9, 12, "TodoFgTODO")],
    ),
    (
        "block_comment",
        "--[[\n  TODO: inside block\n  continued\n]]",
        &[
            (1, 1, 7, "TodoBgTODO"),
            (1, 6, 20, "TodoFgTODO"),
            (2, 2, 11, "TodoFgTODO"),
        ],
    ),
    (
        "keyword_twice",
        "-- TODO TODO: twice",
        &[(0, 2, 8, "TodoBgTODO"), (0, 7, 19, "TodoFgTODO")],
    ),
    (
        "indented",
        "    -- HACK: indented hack",
        &[(0, 6, 12, "TodoBgHACK"), (0, 11, 26, "TodoFgHACK")],
    ),
    ("at_start_of_line", "TODO: not comment", &[]),
    (
        "fix_plain_find",
        "-- prefix FIX and FIX: real",
        &[(0, 9, 14, "TodoBgFIX"), (0, 13, 27, "TodoFgFIX")],
    ),
];

/// Byte ranges of Lua comments per line (`--` line comments and
/// `--[[ ... ]]` block comments, skipping strings).
fn lua_comments(lines: &[&str]) -> Vec<Vec<(usize, usize)>> {
    let mut out = Vec::new();
    let mut in_block = false;
    for line in lines {
        let b = line.as_bytes();
        let mut ranges = Vec::new();
        let mut i = 0;
        let mut start = 0;
        let mut quote: Option<u8> = None;
        while i < b.len() {
            if in_block {
                if b[i..].starts_with(b"]]") {
                    in_block = false;
                    i += 2;
                    ranges.push((start, i));
                    continue;
                }
                i += 1;
                continue;
            }
            if let Some(q) = quote {
                if b[i] == q {
                    quote = None;
                }
                i += 1;
                continue;
            }
            match b[i] {
                b'"' | b'\'' => quote = Some(b[i]),
                b'-' if b[i..].starts_with(b"--[[") => {
                    in_block = true;
                    start = i;
                    i += 4;
                    continue;
                }
                b'-' if b[i..].starts_with(b"--") => {
                    ranges.push((i, b.len()));
                    break;
                }
                _ => {}
            }
            i += 1;
        }
        if in_block {
            // The block comment continues; it covers the line break too.
            ranges.push((start, b.len() + 1));
        }
        out.push(ranges);
    }
    out
}

fn kind_name(kind: TodoKind) -> &'static str {
    match kind {
        TodoKind::Fix => "FIX",
        TodoKind::Todo => "TODO",
        TodoKind::Hack => "HACK",
        TodoKind::Warn => "WARN",
        TodoKind::Perf => "PERF",
        TodoKind::Note => "NOTE",
        TodoKind::Test => "TEST",
    }
}

fn extmarks(text: &str) -> Vec<(usize, usize, usize, String)> {
    let lines: Vec<&str> = text.split('\n').collect();
    let comments = lua_comments(&lines);
    let rows = compute(&lines, |i, col| {
        comments[i].iter().any(|&(s, e)| s <= col && col < e)
    });
    let mut marks = Vec::new();
    for (row, todo) in rows.iter().enumerate() {
        let Some(todo) = todo else { continue };
        let kw = kind_name(todo.kind);
        if let Some((s, e)) = todo.badge {
            marks.push((row, s, e, format!("TodoBg{kw}")));
        }
        marks.push((row, todo.text.0, todo.text.1, format!("TodoFg{kw}")));
    }
    marks
}

#[test]
fn todo_comments_match_neovim() {
    let mut failures = Vec::new();
    for &(name, text, want) in CASES {
        let got = extmarks(text);
        let want: Vec<_> = want
            .iter()
            .map(|&(r, s, e, h)| (r, s, e, h.to_owned()))
            .collect();
        if got != want {
            failures.push(format!("[{name}]\n  got  {got:?}\n  want {want:?}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn long_lines_are_ignored() {
    // Oracle case `long_line`: a 509-byte line gets no highlight.
    let long = format!("-- TODO: {}", "x".repeat(500));
    assert_eq!(extmarks(&long), [] as [_; 0]);
}
