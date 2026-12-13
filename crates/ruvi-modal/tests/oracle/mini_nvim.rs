//! `mini.ai` textobjects (`a`/`i`, `an`/`in`/`al`/`il`, `g[`/`g]`) and
//! `mini.surround` (`sa`, `sd`, `sr`).
//!
//! Expected values were recorded from Neovim with `mini.ai` and
//! `mini.surround` (default setup) at the commit in Rue's lockfile (41f8593). Set `RUVI_MINI_AI=/path/to/mini.nvim` to check
//! every case against a live headless Neovim as well.

use std::fs;
use std::process::Command;

use ruvi_core::editor::{BufferId, EditorState};
use ruvi_modal::{KeySequence, ModalEngine, ScopeContext};

use super::harness::{EditorOutcomeSnapshot, TempOracleDir};

/// (name, text, keys, expected text, row, byte col, mode)
const CASES: &[(&str, &str, &str, &str, usize, usize, &str)] = &[
    ("paren_inner", "f(a, bb, c)", "fbdi(", "f()", 0, 2, "NORMAL"),
    ("paren_around", "f(a, bb, c)", "fbda(", "f", 0, 0, "NORMAL"),
    (
        "open_paren_trims",
        "f( a, b )",
        "fadi(",
        "f(  )",
        0,
        3,
        "NORMAL",
    ),
    (
        "close_paren_keeps_space",
        "f( a, b )",
        "fadi)",
        "f()",
        0,
        2,
        "NORMAL",
    ),
    (
        "open_paren_around",
        "f( a, b )",
        "fada(",
        "f",
        0,
        0,
        "NORMAL",
    ),
    (
        "paren_next_on_line",
        "x (ab) (cd)",
        "di)",
        "x () (cd)",
        0,
        3,
        "NORMAL",
    ),
    (
        "nested_inner",
        "(x (ab))",
        "fadi)",
        "(x ())",
        0,
        4,
        "NORMAL",
    ),
    (
        "nested_count_in_object",
        "(x (ab))",
        "fad2i)",
        "()",
        0,
        1,
        "NORMAL",
    ),
    (
        "nested_count_before_op",
        "(x (ab))",
        "fa2di)",
        "()",
        0,
        1,
        "NORMAL",
    ),
    (
        "dquote_next",
        "\"a\" x \"b\"",
        "fxdi\"",
        "\"a\" x \"\"",
        0,
        7,
        "NORMAL",
    ),
    (
        "quote_q_inner",
        "say('hi', \"yo\")",
        "fhdiq",
        "say('', \"yo\")",
        0,
        5,
        "NORMAL",
    ),
    (
        "quote_q_around",
        "say('hi', \"yo\")",
        "fydaq",
        "say(, \"yo\")",
        0,
        4,
        "NORMAL",
    ),
    (
        "brackets_b",
        "a[x {y (z)}]",
        "fydib",
        "a[x {}]",
        0,
        5,
        "NORMAL",
    ),
    (
        "call_inner",
        "x = foo.bar(1, 2)",
        "fbdif",
        "x = foo.bar()",
        0,
        12,
        "NORMAL",
    ),
    (
        "call_around",
        "x = foo.bar(1, 2)",
        "fbdaf",
        "x = ",
        0,
        3,
        "NORMAL",
    ),
    (
        "call_next",
        "x = foo.bar(1, 2)",
        "dif",
        "x = foo.bar()",
        0,
        12,
        "NORMAL",
    ),
    (
        "arg_middle_around",
        "f(a, bb, c)",
        "fbdaa",
        "f(a, c)",
        0,
        3,
        "NORMAL",
    ),
    (
        "arg_middle_inner",
        "f(a, bb, c)",
        "fbdia",
        "f(a, , c)",
        0,
        5,
        "NORMAL",
    ),
    (
        "arg_first_around",
        "f(a, bb, c)",
        "fadaa",
        "f( bb, c)",
        0,
        2,
        "NORMAL",
    ),
    (
        "arg_last_around",
        "f(a, bb, c)",
        "fcdaa",
        "f(a, bb)",
        0,
        7,
        "NORMAL",
    ),
    (
        "arg_last_inner",
        "f(a, bb, c)",
        "fcdia",
        "f(a, bb, )",
        0,
        9,
        "NORMAL",
    ),
    (
        "arg_single_around",
        "f( aa )",
        "fadaa",
        "f()",
        0,
        2,
        "NORMAL",
    ),
    (
        "arg_single_inner",
        "f( aa )",
        "fadia",
        "f(  )",
        0,
        3,
        "NORMAL",
    ),
    (
        "arg_nested_call",
        "g(a, h(b, c), d)",
        "fhdaa",
        "g(a, d)",
        0,
        3,
        "NORMAL",
    ),
    (
        "arg_inside_nested",
        "g(a, h(b, c), d)",
        "fcdaa",
        "g(a, h(b), d)",
        0,
        8,
        "NORMAL",
    ),
    (
        "arg_padded_first",
        "f(  xx  ,  yy  )",
        "fxdaa",
        "f(    yy  )",
        0,
        4,
        "NORMAL",
    ),
    (
        "arg_padded_last_inner",
        "f(  xx  ,  yy  )",
        "fydia",
        "f(  xx  ,    )",
        0,
        11,
        "NORMAL",
    ),
    (
        "tag_inner",
        "<a href=1>tt</a>",
        "ftdit",
        "<a href=1></a>",
        0,
        10,
        "NORMAL",
    ),
    (
        "tag_around",
        "<a href=1>tt</a>",
        "ftdat",
        "",
        0,
        0,
        "NORMAL",
    ),
    (
        "tag_nested_count",
        "<div><p>x</p></div>",
        "fxd2it",
        "<div></div>",
        0,
        5,
        "NORMAL",
    ),
    ("sep_inner", "x_ab_c", "fadi_", "x__c", 0, 2, "NORMAL"),
    ("sep_around", "x_ab_c", "fada_", "x_c", 0, 2, "NORMAL"),
    ("sep_comma", "a, b, c", "fbdi,", "a,, c", 0, 2, "NORMAL"),
    (
        "brace_multiline_inner",
        "fn x() {\n  a\n}",
        "jdi{",
        "fn x() {\n  \n}",
        1,
        1,
        "NORMAL",
    ),
    (
        "brace_multiline_inner_ws",
        "fn x() {\n  a\n}",
        "jdi}",
        "fn x() {}",
        0,
        8,
        "NORMAL",
    ),
    (
        "brace_multiline_around",
        "fn x() {\n  a\n}",
        "jda}",
        "fn x() ",
        0,
        6,
        "NORMAL",
    ),
    ("empty_change", "f()", "fcci)x<Esc>", "f(x)", 0, 2, "NORMAL"),
    ("empty_delete", "f()", "fcdi)", "f()", 0, 2, "NORMAL"),
    (
        "next_object",
        "(a) (b) (c)",
        "fbdin)",
        "(a) (b) ()",
        0,
        9,
        "NORMAL",
    ),
    (
        "last_object",
        "(a) (b) (c)",
        "fbdil)",
        "() (b) (c)",
        0,
        1,
        "NORMAL",
    ),
    (
        "next_object_around",
        "(a) (b) (c)",
        "fbdan)",
        "(a) (b) ",
        0,
        7,
        "NORMAL",
    ),
    (
        "goto_right",
        "f(a, b) x",
        "g])",
        "f(a, b) x",
        0,
        6,
        "NORMAL",
    ),
    (
        "goto_left",
        "f(a, b) x",
        "fbg[)",
        "f(a, b) x",
        0,
        1,
        "NORMAL",
    ),
    (
        "goto_left_again",
        "(x (ab))",
        "fag[)g[)",
        "(x (ab))",
        0,
        0,
        "NORMAL",
    ),
    ("goto_op", "f(a, b) x", "fbdg])", "f(a, ) x", 0, 5, "NORMAL"),
    (
        "visual_inner",
        "(x (ab))",
        "favi)d",
        "(x ())",
        0,
        4,
        "NORMAL",
    ),
    ("visual_grow", "(x (ab))", "favi)i)d", "()", 0, 1, "NORMAL"),
    (
        "visual_grow_around",
        "(x (ab))",
        "fava)a)d",
        "",
        0,
        0,
        "NORMAL",
    ),
    ("visual_none_exits", "abc", "vi)", "abc", 0, 0, "NORMAL"),
    (
        "quote_count",
        "'a' 'b' 'c'",
        "2di'",
        "'a' '' 'c'",
        0,
        5,
        "NORMAL",
    ),
    ("fallback_word", "foo bar", "diw", " bar", 0, 0, "NORMAL"),
    (
        "fallback_word_around",
        "foo bar",
        "daw",
        "bar",
        0,
        0,
        "NORMAL",
    ),
    ("unicode_arg", "f(é, ü)", "füdia", "f(é, )", 0, 6, "NORMAL"),
    ("next_line", "x\n(a)", "di)", "x\n()", 1, 1, "NORMAL"),
    ("dot_repeat", "(a) (b)", "di)f(.", "() ()", 0, 4, "NORMAL"),
    (
        "change_inner_quote",
        "x = \"old\";",
        "ci\"new<Esc>",
        "x = \"new\";",
        0,
        7,
        "NORMAL",
    ),
    (
        "yank_paste",
        "f(abc) ",
        "fbyi)$p",
        "f(abc) abc",
        0,
        9,
        "NORMAL",
    ),
    ("visual_line_kept", "(a\nb)", "jVi)d", "", 0, 0, "NORMAL"),
    (
        "visual_cursor_end",
        "(x (ab))",
        "favi)",
        "(x (ab))",
        0,
        5,
        "VISUAL",
    ),
    (
        "multiline_args",
        "f(\n  a,\n  b\n)",
        "jjdaa",
        "f(\n  a\n)",
        1,
        2,
        "NORMAL",
    ),
    ("quote_across_lines", "'a\nb'", "jdi'", "''", 0, 1, "NORMAL"),
    (
        "in_quote_ahead",
        "x 'a' 'b'",
        "di'",
        "x '' 'b'",
        0,
        3,
        "NORMAL",
    ),
    (
        "brace_change_multiline",
        "if x {\n  a\n  b\n}",
        "jjci{z<Esc>",
        "if x {\n  z\n}",
        1,
        2,
        "NORMAL",
    ),
    (
        "tag_multiline",
        "<p>\n  x\n</p>",
        "jdit",
        "<p></p>",
        0,
        3,
        "NORMAL",
    ),
    (
        "goto_count",
        "(a) (b) (c)",
        "2g])",
        "(a) (b) (c)",
        0,
        6,
        "NORMAL",
    ),
    (
        "visual_an",
        "(a) (b) (c)",
        "fbvan)d",
        "(a) (b) ",
        0,
        7,
        "NORMAL",
    ),
    ("yank_empty", "f()", "fcyi)", "f()", 0, 0, "NORMAL"),
    ("sep_star", "a*b*c", "fbda*", "a*c", 0, 2, "NORMAL"),
    (
        "arg_brackets",
        "x = [1, 2, 3]",
        "f2daa",
        "x = [1, 3]",
        0,
        6,
        "NORMAL",
    ),
    (
        "arg_quoted_comma",
        "f(\"a,b\", c)",
        "fadia",
        "f(, c)",
        0,
        2,
        "NORMAL",
    ),
    (
        "far_next_line",
        "x\n\n\n\n(a)",
        "di)",
        "x\n\n\n\n()",
        4,
        1,
        "NORMAL",
    ),
    (
        "visual_line_mode_inner",
        "(a\nb)",
        "Vi)",
        "(a\nb)",
        1,
        0,
        "V-LINE",
    ),
];

/// `mini.surround` cases: (name, text, keys, expected text, row, byte col, mode)
const SURROUND_CASES: &[(&str, &str, &str, &str, usize, usize, &str)] = &[
    (
        "add_word_paren",
        "foo bar",
        "saiw)",
        "(foo) bar",
        0,
        1,
        "NORMAL",
    ),
    (
        "add_word_open_paren_spaces",
        "foo bar",
        "saiw(",
        "( foo ) bar",
        0,
        2,
        "NORMAL",
    ),
    (
        "add_count",
        "foo bar",
        "2saiw)",
        "((foo)) bar",
        0,
        2,
        "NORMAL",
    ),
    (
        "add_motion_count",
        "foo bar baz",
        "sa2e]",
        "[foo bar] baz",
        0,
        1,
        "NORMAL",
    ),
    (
        "add_to_eol_quote",
        "x = foo bar",
        "ffsa$\"",
        "x = \"foo bar\"",
        0,
        5,
        "NORMAL",
    ),
    ("add_q_is_dquote", "foo", "saiwq", "\"foo\"", 0, 1, "NORMAL"),
    ("add_b_is_paren", "foo", "saiwb", "(foo)", 0, 1, "NORMAL"),
    ("add_other_char", "foo", "saiw*", "*foo*", 0, 1, "NORMAL"),
    (
        "add_visual",
        "foo bar baz",
        "wvesa]",
        "foo [bar] baz",
        0,
        5,
        "NORMAL",
    ),
    (
        "add_visual_multiline",
        "ab\ncd",
        "lvjsa}",
        "a{b\ncd}",
        0,
        2,
        "NORMAL",
    ),
    (
        "add_visual_line",
        "  ab  \ncd",
        "Vsa)",
        "  (ab)  \ncd",
        0,
        3,
        "NORMAL",
    ),
    (
        "add_linewise_motion",
        "  ab\n  cd\nef",
        "sajq",
        "  \"ab\n  cd\"\nef",
        0,
        3,
        "NORMAL",
    ),
    (
        "add_ai_object",
        "f(a, bb, c)",
        "fbsaia\"",
        "f(a, \"bb\", c)",
        0,
        6,
        "NORMAL",
    ),
    (
        "add_dot",
        "foo bar",
        "saiw)w.",
        "(foo()) bar",
        0,
        5,
        "NORMAL",
    ),
    (
        "delete_paren",
        "f(abc) x",
        "fbsd)",
        "fabc x",
        0,
        1,
        "NORMAL",
    ),
    (
        "delete_open_paren_trims",
        "f( abc ) x",
        "fbsd(",
        "fabc x",
        0,
        1,
        "NORMAL",
    ),
    (
        "delete_quote",
        "x = \"abc\";",
        "fbsd\"",
        "x = abc;",
        0,
        4,
        "NORMAL",
    ),
    ("delete_q", "say('hi')", "fhsdq", "say(hi)", 0, 4, "NORMAL"),
    (
        "delete_function",
        "x = foo.bar(1, 2)",
        "f1sdf",
        "x = 1, 2",
        0,
        4,
        "NORMAL",
    ),
    (
        "delete_tag",
        "<a href=1>tt</a>",
        "ftsdt",
        "tt",
        0,
        0,
        "NORMAL",
    ),
    ("delete_count", "((ab))", "fasd)", "(ab)", 0, 1, "NORMAL"),
    ("delete_count_2", "((ab))", "fa2sd)", "(ab)", 0, 0, "NORMAL"),
    (
        "delete_not_covering",
        "x (ab)",
        "sd)",
        "x (ab)",
        0,
        0,
        "NORMAL",
    ),
    (
        "delete_next",
        "x (ab) (cd)",
        "sdn)",
        "x ab (cd)",
        0,
        2,
        "NORMAL",
    ),
    (
        "delete_last",
        "(ab) (cd) x",
        "$sdl)",
        "(ab) cd x",
        0,
        5,
        "NORMAL",
    ),
    (
        "delete_default_char",
        "x_ab_c",
        "fasd_",
        "xabc",
        0,
        1,
        "NORMAL",
    ),
    (
        "delete_multiline",
        "f(\n  a\n)",
        "jsd)",
        "f\n  a\n",
        0,
        0,
        "NORMAL",
    ),
    ("delete_dot", "(a) (b)", "lsd)fb.", "a b", 0, 2, "NORMAL"),
    (
        "replace_paren_bracket",
        "f(abc) x",
        "fbsr)]",
        "f[abc] x",
        0,
        2,
        "NORMAL",
    ),
    (
        "replace_paren_open_bracket",
        "f(abc) x",
        "fbsr)[",
        "f[ abc ] x",
        0,
        3,
        "NORMAL",
    ),
    (
        "replace_quote",
        "x = 'abc';",
        "fbsr'\"",
        "x = \"abc\";",
        0,
        5,
        "NORMAL",
    ),
    (
        "replace_q",
        "x = 'abc';",
        "fbsrq)",
        "x = (abc);",
        0,
        5,
        "NORMAL",
    ),
    (
        "replace_next",
        "x (ab) (cd)",
        "srn)}",
        "x {ab} (cd)",
        0,
        3,
        "NORMAL",
    ),
    (
        "replace_last",
        "(ab) (cd) x",
        "$srl)>",
        "(ab) <cd> x",
        0,
        6,
        "NORMAL",
    ),
    (
        "replace_tag_input",
        "<p>x</p>",
        "fxsrt)",
        "(x)",
        0,
        1,
        "NORMAL",
    ),
    ("sd_unknown_none", "abc", "lsd)", "abc", 0, 1, "NORMAL"),
];

fn run_ruvi_ai(text: &str, keys: &str) -> EditorOutcomeSnapshot {
    let mut engine = ModalEngine::new();
    engine.set_ai_textobjects(Some(500));
    engine.set_surround(Some(20));
    let mut editor = EditorState::new();
    editor.open_text(text, None);
    let ctx = ScopeContext::new(BufferId(1));
    for &kp in KeySequence::parse(keys).expect("valid keys").as_slice() {
        for action in engine.handle_key(kp, &ctx) {
            let _ = engine.execute_action(action, &mut editor);
        }
    }
    let (row, byte_col) = editor.cursor_row_byte_col();
    EditorOutcomeSnapshot {
        text: editor.active_buffer().rope().to_string(),
        row: row.0,
        byte_col,
        mode: engine.mode().label(),
    }
}

const NVIM_SCRIPT: &str = r"
vim.islist = vim.islist or vim.tbl_islist
if not vim.iter then
  vim.iter = function(t)
    return { flatten = function() return { totable = function() return vim.tbl_flatten(t) end } end }
  end
end
require('mini.ai').setup({ n_lines = 500 })
require('mini.surround').setup()
local function read_all(p) local f = assert(io.open(p, 'rb')); local d = f:read('*a'); f:close(); return d end
local dir = vim.env.ORACLE_DIR
vim.api.nvim_buf_set_lines(0, 0, -1, false, vim.split(read_all(dir .. '/text'), '\n', { plain = true }))
vim.api.nvim_win_set_cursor(0, { 1, 0 })
local keys = vim.api.nvim_replace_termcodes(read_all(dir .. '/keys'), true, false, true)
vim.api.nvim_feedkeys(keys, 'tx', false)
local cur = vim.api.nvim_win_get_cursor(0)
local lines = vim.api.nvim_buf_get_lines(0, 0, -1, false)
local f = assert(io.open(dir .. '/out', 'wb'))
f:write(string.format('%d\n%d\n%s', cur[1] - 1, cur[2], table.concat(lines, '\n')))
f:close()
";

fn run_nvim_ai(mini: &str, text: &str, keys: &str) -> (String, usize, usize) {
    let dir = TempOracleDir::new("mini_ai");
    fs::write(dir.path().join("text"), text).expect("write text");
    fs::write(dir.path().join("keys"), keys).expect("write keys");
    let script = dir.path().join("ai.lua");
    fs::write(&script, NVIM_SCRIPT).expect("write script");
    let out = Command::new("nvim")
        .args(["--headless", "-u", "NONE", "-i", "NONE", "-n", "--cmd"])
        .arg(format!("set rtp+={mini}"))
        .arg("-c")
        .arg(format!("luafile {}", script.display()))
        .args(["-c", "qa!"])
        .env("ORACLE_DIR", dir.path())
        .env("XDG_STATE_HOME", dir.path())
        .env("XDG_DATA_HOME", dir.path())
        .output()
        .expect("spawn nvim");
    assert!(out.status.success(), "nvim failed: {out:?}");
    let raw = fs::read_to_string(dir.path().join("out")).expect("read out");
    let mut parts = raw.splitn(3, '\n');
    let row = parts.next().and_then(|s| s.parse().ok()).expect("row");
    let col = parts.next().and_then(|s| s.parse().ok()).expect("col");
    (parts.next().unwrap_or("").to_owned(), row, col)
}

#[test]
fn mini_ai_textobjects_match_neovim() {
    check_cases(CASES);
}

#[test]
fn mini_surround_matches_neovim() {
    check_cases(SURROUND_CASES);
}

#[test]
fn s_alone_still_substitutes_with_surround_on() {
    assert_eq!(run_ruvi_ai("abc", "sx<Esc>").text, "xbc");
    assert_eq!(run_ruvi_ai("abcd", "2sx<Esc>").text, "xcd");
    assert_eq!(run_ruvi_ai("abcd", "vlsx<Esc>").text, "xcd");
}

#[test]
fn s_alone_substitutes_after_the_timeout() {
    let mut engine = ModalEngine::new();
    engine.set_surround(Some(20));
    let mut editor = EditorState::new();
    editor.open_text("abc", None);
    let ctx = ScopeContext::new(BufferId(1));
    let s = KeySequence::parse("s").expect("key").as_slice()[0];
    assert_eq!(engine.handle_key(s, &ctx), [] as [_; 0]);
    for action in engine.on_timeout() {
        let _ = engine.execute_action(action, &mut editor);
    }
    assert_eq!(engine.mode().label(), "INSERT");
    assert_eq!(editor.active_buffer().rope().to_string(), "bc");
}

#[test]
fn surround_that_needs_a_prompt_does_nothing() {
    let snap = run_ruvi_ai("foo", "saiwf");
    assert_eq!(snap.text, "foo");
    assert_eq!(snap.mode, "NORMAL");
}

fn check_cases(cases: &[(&str, &str, &str, &str, usize, usize, &'static str)]) {
    let mini = std::env::var("RUVI_MINI_AI").ok();
    let mut failures = Vec::new();
    for &(name, text, keys, want, row, col, mode) in cases {
        if let Some(mini) = mini.as_deref() {
            let nvim = run_nvim_ai(mini, text, keys);
            assert_eq!(
                nvim,
                (want.to_owned(), row, col),
                "[{name}] recorded value differs from live mini.ai"
            );
        }
        let got = run_ruvi_ai(text, keys);
        let expected = EditorOutcomeSnapshot {
            text: want.to_owned(),
            row,
            byte_col: col,
            mode,
        };
        if got != expected {
            failures.push(format!(
                "[{name}] keys={keys:?} text={text:?}\n  got  {got:?}\n  want {expected:?}"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} case(s) differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn ai_textobjects_off_keeps_vim_objects() {
    // Without `set_ai_textobjects`, `aa` (argument) and `an` are not objects.
    let (snap, _, _) = super::harness::run_ruvi("f(a, b)", "fadaa");
    assert_eq!(snap.text, "f(a, b)");
    let (snap, _, _) = super::harness::run_ruvi("(a) (b)", "dan)");
    assert_eq!(snap.text, "(a) (b)");
}
