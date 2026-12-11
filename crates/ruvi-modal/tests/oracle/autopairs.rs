//! Insert-mode auto pairs (`nvim-autopairs` with its default setup).
//!
//! Expected values were recorded from Neovim 0.9.5 with `nvim-autopairs`
//! (master 3172f40), `filetype indent on`, `autoindent`, `shiftwidth=4` and
//! `expandtab`. Set `RUVI_AUTOPAIRS=/path/to/nvim-autopairs` to check every
//! case against a live headless Neovim as well.

use std::fs;
use std::process::Command;

use ruvi_core::editor::{BufferId, EditorState};
use ruvi_modal::{KeySequence, ModalEngine, ScopeContext};

use super::harness::{EditorOutcomeSnapshot, TempOracleDir};

/// (name, filetype, text, keys, expected text, row, byte col); every case
/// ends in Normal mode.
const CASES: &[(&str, &str, &str, &str, &str, usize, usize)] = &[
    ("paren", "rust", "", "i(<Esc>", "()", 0, 0),
    ("paren_type", "rust", "", "i(ab<Esc>", "(ab)", 0, 2),
    ("paren_close", "rust", "", "i(ab)<Esc>", "(ab)", 0, 3),
    ("bracket", "rust", "", "i[x]<Esc>", "[x]", 0, 2),
    ("brace", "rust", "", "i{x}<Esc>", "{x}", 0, 2),
    (
        "dot_closed",
        "rust",
        "x\ny",
        "a(ab)<Esc>j.",
        "x(ab)\ny(ab)",
        1,
        4,
    ),
    (
        "dot_open",
        "rust",
        "x\ny",
        "a(ab<Esc>j.",
        "x(ab)\ny(ab)",
        1,
        3,
    ),
    ("undo", "rust", "x", "a(ab<Esc>u", "x()", 0, 2),
    ("undo2", "rust", "x", "a(ab<Esc>uu", "x", 0, 0),
    ("undo_plain", "rust", "x", "aab<Esc>u", "x", 0, 0),
    ("before_word", "rust", "foo", "i(<Esc>", "(foo", 0, 0),
    ("before_space", "rust", "a foo", "li(<Esc>", "a() foo", 0, 1),
    ("before_dot", "rust", ".x", "i(<Esc>", "(.x", 0, 0),
    ("before_close", "rust", "x)", "li(<Esc>", "x()", 0, 1),
    (
        "unbalanced",
        "rust",
        "foo)",
        "A<Left><Left><Left><Left>(<Esc>",
        "(foo)",
        0,
        0,
    ),
    ("unbalanced2", "rust", "(x))", "f)a(<Esc>", "(x)()", 0, 3),
    (
        "close_unbalanced",
        "rust",
        "((x)",
        "A<Left>)<Esc>",
        "((x))",
        0,
        3,
    ),
    ("move_balanced", "rust", "(x)", "f)i)<Esc>", "(x)", 0, 2),
    ("bs_pair", "rust", "", "i(<BS><Esc>", "", 0, 0),
    ("bs_pair_mid", "rust", "ab", "a(<BS>z<Esc>", "azb", 0, 1),
    ("bs_not_pair", "rust", "(x)", "f)i<BS><Esc>", "()", 0, 0),
    ("bs_quote", "rust", "", "i\"<BS><Esc>", "", 0, 0),
    (
        "cr_brace",
        "rust",
        "fn f() ",
        "A{<CR>x<Esc>",
        "fn f() {\n    x\n}",
        1,
        4,
    ),
    (
        "cr_indented",
        "rust",
        "    if x ",
        "A{<CR>y<Esc>",
        "    if x {\n        y\n    }",
        1,
        8,
    ),
    ("cr_not_pair", "rust", "ab", "a<CR><Esc>", "a\nb", 1, 0),
    ("dquote", "rust", "", "i\"ab\"<Esc>", "\"ab\"", 0, 3),
    ("dquote_open", "rust", "", "i\"ab<Esc>", "\"ab\"", 0, 2),
    (
        "dquote_after_word",
        "rust",
        "ab",
        "A\"<Esc>",
        "ab\"\"",
        0,
        2,
    ),
    ("dquote_before_word", "rust", "ab", "i\"<Esc>", "\"ab", 0, 0),
    (
        "dquote_in_quote",
        "rust",
        "\"ab cd\"",
        "fbli\"<Esc>",
        "\"ab\" cd\"",
        0,
        3,
    ),
    (
        "dquote_move_end",
        "rust",
        "\"ab\"",
        "f\"a\"\"<Esc>",
        "\"ab\"\"\"",
        0,
        5,
    ),
    ("squote_rust", "rust", "", "i'<Esc>", "''", 0, 0),
    ("squote_rust_word", "rust", "a", "A'<Esc>", "a'", 0, 1),
    ("squote_rust_amp", "rust", "&", "A'<Esc>", "&'", 0, 1),
    ("squote_rust_lt", "rust", "<", "A'<Esc>", "<'", 0, 1),
    (
        "squote_rust_before_gt",
        "rust",
        "x>",
        "li'<Esc>",
        "x'>",
        0,
        1,
    ),
    ("squote_lua", "lua", "", "i'<Esc>", "''", 0, 0),
    ("squote_lua_word", "lua", "don", "A't<Esc>", "don't", 0, 4),
    ("squote_lua_amp", "lua", "&", "A'<Esc>", "&''", 0, 1),
    ("backtick", "rust", "", "i`a`<Esc>", "`a`", 0, 2),
    (
        "afterquote",
        "rust",
        "\"abc\"",
        "i(<Esc>",
        "(\"abc\")",
        0,
        0,
    ),
    (
        "afterquote2",
        "rust",
        "x \"abc\"",
        "f\"i(<Esc>",
        "x (\"abc\")",
        0,
        2,
    ),
    (
        "bracket_in_quote",
        "rust",
        "\"\"",
        "a(<Esc>",
        "\"()\"",
        0,
        1,
    ),
    (
        "triple_py",
        "python",
        "",
        "i\"\"\"<Esc>",
        "\"\"\"\"\"\"",
        0,
        2,
    ),
    (
        "triple_py_more",
        "python",
        "",
        "i\"\"\"x<Esc>",
        "\"\"\"x\"\"\"",
        0,
        3,
    ),
    ("triple_rust", "rust", "", "i\"\"\"<Esc>", "\"\"\"\"", 0, 2),
    ("triple_toml_sq", "toml", "", "i'''<Esc>", "''''''", 0, 2),
    ("md_fence", "markdown", "", "i```<Esc>", "``````", 0, 2),
    ("md_comment", "markdown", "", "i<!--<Esc>", "<!---->", 0, 3),
    ("html_comment", "html", "", "i<!--<Esc>", "<!---->", 0, 3),
    (
        "md_fence_cr",
        "markdown",
        "",
        "i```rust<CR>x<Esc>",
        "```rust\nx\n```",
        1,
        0,
    ),
    ("nested", "rust", "", "i((<Esc>", "(())", 0, 1),
    ("nested_close", "rust", "", "i(()))<Esc>", "(()))", 0, 4),
    (
        "quote_type_close",
        "rust",
        "",
        "i(\"a\")<Esc>",
        "(\"a\")",
        0,
        4,
    ),
    ("count_insert", "rust", "", "3i(<Esc>", "((()))", 0, 2),
    ("cr_then_bs", "rust", "", "i{<CR><BS><Esc>", "{\n\n}", 1, 0),
    ("paren_after_percent", "rust", "%", "A(<Esc>", "%()", 0, 1),
    ("dquote_before_dollar", "rust", "$", "i\"<Esc>", "\"$", 0, 0),
    ("pct", "rust", "x", "i\"<Esc>", "\"x", 0, 0),
    ("undo3", "rust", "x", "aq(ab<Esc>u", "xq()", 0, 3),
    ("undo3b", "rust", "x", "aq(ab<Esc>uu", "xq", 0, 1),
    ("cr_quote", "rust", "", "i\"<CR>x<Esc>", "\"\nx\n\"", 1, 0),
    (
        "cr_md_comment",
        "markdown",
        "",
        "i<!--<CR>x<Esc>",
        "<!--\nx-->",
        1,
        0,
    ),
    ("bs_md_comment", "markdown", "", "i<!--<BS><Esc>", "", 0, 0),
    ("bs_triple", "python", "", "i\"\"\"<BS><Esc>", "", 0, 0),
    (
        "cr_bracket",
        "rust",
        "let v = ",
        "A[<CR>1,<Esc>",
        "let v = [\n    1,\n]",
        1,
        5,
    ),
    (
        "cr_esc_blank",
        "rust",
        "fn f() ",
        "A{<CR><Esc>",
        "fn f() {\n\n}",
        1,
        0,
    ),
    ("py_prefix", "python", "f", "A'<Esc>", "f''", 0, 1),
    ("vim_comment", "vim", "", "i\"<Esc>", "\"", 0, 0),
    (
        "vim_str",
        "vim",
        "let x = ",
        "A\"<Esc>",
        "let x = \"\"",
        0,
        8,
    ),
    (
        "sh_subst",
        "sh",
        "echo \"$(",
        "A\"<Esc>",
        "echo \"$(\"\"",
        0,
        8,
    ),
    ("angle", "rust", "x", "a<<Esc>", "x<", 0, 1),
    (
        "dot_quote",
        "rust",
        "x\ny",
        "a\"ab<Esc>j.",
        "x\"ab\"\ny\"ab\"",
        1,
        3,
    ),
    ("close_paren_no_pair", "rust", "ab", "a)<Esc>", "a)b", 0, 1),
    (
        "quote_move_mid",
        "rust",
        "\"a\" b",
        "fai\"<Esc>",
        "\"\"a\" b",
        0,
        1,
    ),
    (
        "afterquote_no_end",
        "rust",
        "\"abc\" x",
        "i(<Esc>",
        "(\"abc\") x",
        0,
        0,
    ),
];

fn run_ruvi(filetype: &str, text: &str, keys: &str, autopairs: bool) -> EditorOutcomeSnapshot {
    let mut engine = ModalEngine::new();
    engine.set_autopairs(autopairs);
    let mut editor = EditorState::new();
    editor.open_text(text, None);
    let id = editor.active_buffer_id();
    if let Some(buf) = editor.buffer_mut(id) {
        buf.set_filetype(Some(filetype.into()));
    }
    let ctx = ScopeContext::new(BufferId(1));
    // Neovim reads a lone `<` literally; Ruvi's key notation wants `<lt>`.
    let keys = keys.replace("<!", "<lt>!").replace("<<", "<lt><");
    for &kp in KeySequence::parse(&keys).expect("valid keys").as_slice() {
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

const NVIM_SCRIPT: &str = r#"
local function read_all(p) local f = assert(io.open(p, 'rb')); local d = f:read('*a'); f:close(); return d end
local dir = vim.env.ORACLE_DIR
vim.o.autoindent = true; vim.o.shiftwidth = 4; vim.o.expandtab = true
vim.cmd('filetype indent on')
vim.bo.filetype = read_all(dir .. '/ft')
require('nvim-autopairs').setup({})
vim.api.nvim_buf_set_lines(0, 0, -1, false, vim.split(read_all(dir .. '/text'), '\n', { plain = true }))
vim.api.nvim_win_set_cursor(0, { 1, 0 })
local keys = vim.api.nvim_replace_termcodes(read_all(dir .. '/keys'), true, false, true)
vim.api.nvim_feedkeys(keys, 'tx', false)
local cur = vim.api.nvim_win_get_cursor(0)
local lines = vim.api.nvim_buf_get_lines(0, 0, -1, false)
local f = assert(io.open(dir .. '/out', 'wb'))
f:write(string.format('%d\n%d\n%s', cur[1] - 1, cur[2], table.concat(lines, '\n')))
f:close()
"#;

fn run_nvim(plugin: &str, filetype: &str, text: &str, keys: &str) -> (String, usize, usize) {
    let dir = TempOracleDir::new("autopairs");
    fs::write(dir.path().join("ft"), filetype).expect("write ft");
    fs::write(dir.path().join("text"), text).expect("write text");
    fs::write(dir.path().join("keys"), keys).expect("write keys");
    let script = dir.path().join("ap.lua");
    fs::write(&script, NVIM_SCRIPT).expect("write script");
    let out = Command::new("nvim")
        .args(["--headless", "-u", "NONE", "-i", "NONE", "-n", "--cmd"])
        .arg(format!("set rtp+={plugin}"))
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
fn autopairs_match_neovim() {
    let plugin = std::env::var("RUVI_AUTOPAIRS").ok();
    let mut failures = Vec::new();
    for &(name, ft, text, keys, want, row, col) in CASES {
        if let Some(plugin) = plugin.as_deref() {
            let nvim = run_nvim(plugin, ft, text, keys);
            assert_eq!(
                nvim,
                (want.to_owned(), row, col),
                "[{name}] recorded value differs from live nvim-autopairs"
            );
        }
        let got = run_ruvi(ft, text, keys, true);
        let expected = EditorOutcomeSnapshot {
            text: want.to_owned(),
            row,
            byte_col: col,
            mode: "NORMAL",
        };
        if got != expected {
            failures.push(format!(
                "[{name}] ft={ft} keys={keys:?} text={text:?}\n  got  {got:?}\n  want {expected:?}"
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
fn enter_in_parens_indents_like_treesitter() {
    // Neovim's `indent/rust.vim` (cindent) puts `)` one column in; Rue's
    // tree-sitter indent keeps it under the line that opened it.
    let snap = run_ruvi("rust", "f", "A(<CR>x<Esc>", true);
    assert_eq!(snap.text, "f(\n    x\n)");
}

#[test]
fn autopairs_off_types_plain_text() {
    let snap = run_ruvi("rust", "", "i(\"x<Esc>", false);
    assert_eq!(snap.text, "(\"x");
}

#[test]
fn autopairs_stay_off_while_a_macro_records() {
    let snap = run_ruvi("rust", "", "qai(<Esc>q", true);
    assert_eq!(snap.text, "(");
}
