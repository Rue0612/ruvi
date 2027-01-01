//! What the commands that show something say, compared with Neovim.

use ruvi_core::editor::{BufferId, EditorState};
use ruvi_modal::{KeySequence, ModalEngine, ScopeContext};

use super::harness::{oracle_enabled, run_nvim};

/// Lines, the keys typed first, the keys that show something, the same for
/// Neovim's `execute()`, and what they show.
type Told = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);

const CTRL_G: &str = r"normal! \<lt>C-g>";

const CASES: &[Told] = &[
    (
        "abc",
        "",
        "ga",
        "normal! ga",
        "<a>  97,  Hex 61,  Octal 141",
    ),
    (
        "\tx",
        "",
        "ga",
        "normal! ga",
        "<^I>  9,  Hex 09,  Octal 011",
    ),
    (
        "\u{e9}t\u{e9}",
        "",
        "ga",
        "normal! ga",
        "<\u{e9}> 233, Hex 00e9, Octal 351",
    ),
    (
        "\u{1f600}",
        "",
        "ga",
        "normal! ga",
        "<\u{1f600}> 128512, Hex 0001f600, Octal 373000",
    ),
    (
        "e\u{301}",
        "",
        "ga",
        "normal! ga",
        "<e>  101,  Hex 65,  Octal 145 < \u{301}> 769, Hex 0301, Octal 1401",
    ),
    ("", "", "ga", "normal! ga", "NUL"),
    (
        "a\nb\nc",
        "jx",
        "<C-g>",
        CTRL_G,
        "\"[No Name]\" [Modified] 3 lines --66%--",
    ),
    (
        "ab",
        "x",
        "<C-g>",
        CTRL_G,
        "\"[No Name]\" [Modified] 1 line --100%--",
    ),
    (
        "one\n  two\nthree",
        "majlmbggjmZ",
        ":marks abZ<CR>",
        "marks abZ",
        "mark line  col file/text\n a      1    0 one\n b      2    1 two\n Z      2    1 two",
    ),
    (
        "one\n  two\nthree",
        "Gx",
        ":marks .'[]<CR>",
        "marks .'[]",
        "mark line  col file/text\n '      1    0 one\n [      3    0 hree\n ]      3    0 hree\n .      3    0 hree",
    ),
    (
        "one\n  two\nthree",
        "wvj<Esc>",
        ":marks <lt>><CR>",
        "marks <lt>>",
        "mark line  col file/text\n <      2    2 two\n >      3    2 three",
    ),
    (
        "a\nb\nc\nd\ne",
        "3GGgg",
        ":jumps<CR>",
        "jumps",
        " jump line  col file/text\n   3     1    0 a\n   2     3    0 c\n   1     5    0 e\n>",
    ),
    // A line is in the list once, where it was left last.
    (
        "a\nb\nc\nd\ne",
        "3GGgg<C-o>",
        ":ju<CR>",
        "jumps",
        " jump line  col file/text\n   1     3    0 c\n>  0     5    0 e\n   1     1    0 a",
    ),
    // A jump from an older place keeps the newer ones.
    (
        "a\nb\nc\nd\ne",
        "2G3G4G<C-o><C-o>G",
        ":jumps<CR>",
        "jumps",
        " jump line  col file/text\n   4     1    0 a\n   3     3    0 c\n   2     4    0 d\n   1     2    0 b\n>",
    ),
];

fn ruvi_told(text: &str, keys: &str) -> String {
    let mut engine = ModalEngine::new();
    let mut editor = EditorState::new();
    editor.open_text(&format!("{text}\n"), None);
    let ctx = ScopeContext::new(BufferId(1));
    for &key in KeySequence::parse(keys).expect("keys").as_slice() {
        for action in engine.handle_key(key, &ctx) {
            let _ = engine.execute_action(action, &mut editor);
        }
    }
    engine.status_message().unwrap_or_default().to_owned()
}

/// Ruvi has no digraphs to name, so Neovim's are left out.
fn without_digraph(told: &str) -> String {
    match told.split_once(", Digr ") {
        Some((before, _)) => before.replace("Oct ", "Octal "),
        None => told.to_owned(),
    }
}

/// Neovim puts what the command shows in the place of the text.
fn nvim_told(text: &str, keys: &str, command: &str) -> String {
    let keys = format!("{keys}:let @a=execute(\"{command}\")<CR>:%d _<CR>\"aP");
    let shown = run_nvim(text, &keys).text;
    let lines = shown.lines().map(str::trim_end).collect::<Vec<_>>();
    without_digraph(lines.join("\n").trim_matches('\n'))
}

#[test]
fn oracle_what_commands_show() {
    let mut failures = Vec::new();
    for &(text, keys, typed, command, want) in CASES {
        let ruvi = ruvi_told(text, &format!("{keys}{typed}"));
        if ruvi != want {
            failures.push(format!("{keys}{typed}\n  want {want:?}\n  ruvi {ruvi:?}"));
        }
        if oracle_enabled() {
            let nvim = nvim_told(text, keys, command);
            if nvim != want {
                failures.push(format!("{keys}{typed}\n  want {want:?}\n  nvim {nvim:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
