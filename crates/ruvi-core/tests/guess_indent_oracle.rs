//! `guess-indent.nvim` port: expected values recorded from Neovim 0.9.5 with
//! guess-indent.nvim (master 84a4987), `require('guess-indent').guess_from_buffer()`.

use ruvi_core::guess_indent::{GuessedIndent, guess_indent};

/// (name, filetype, text, expected guess)
const CASES: &[(&str, &str, &str, Option<GuessedIndent>)] = &[
    (
        "rust4",
        "rust",
        "fn a() {\n    let x = 1;\n    if x {\n        y();\n    }\n}\n",
        Some(GuessedIndent::Spaces(4)),
    ),
    (
        "yaml2",
        "yaml",
        "a:\n  b:\n    c: 1\n  d: 2\n",
        Some(GuessedIndent::Spaces(2)),
    ),
    (
        "c_tabs",
        "c",
        "int main() {\n\tint x;\n\tif (x) {\n\t\ty();\n\t}\n}\n",
        Some(GuessedIndent::Tabs),
    ),
    ("plain", "text", "plain\ntext\n", None),
    ("empty", "text", "", None),
    (
        "block_comment",
        "rust",
        "/*\n * doc\n * more\n */\nfn a() {\n  x();\n}\n",
        Some(GuessedIndent::Spaces(2)),
    ),
    (
        "html_comment",
        "html",
        "<!--\n   odd\n   lines\n-->\n<div>\n  <p>x</p>\n  <p>y</p>\n</div>\n",
        Some(GuessedIndent::Spaces(2)),
    ),
    (
        "inline_comments",
        "python",
        "def f():\n    # comment\n      # odd comment\n    return 1\n\ndef g():\n    pass\n",
        Some(GuessedIndent::Spaces(4)),
    ),
    (
        "py2",
        "python",
        "def f():\n  if x:\n    y()\n  return 1\n",
        Some(GuessedIndent::Spaces(2)),
    ),
    (
        "mixed_more_tabs",
        "go",
        "func a() {\n\tx()\n\ty()\n\tz()\n  w()\n}\n",
        Some(GuessedIndent::Tabs),
    ),
    (
        "mixed_more_spaces",
        "go",
        "func a() {\n  x()\n  y()\n  z()\n\tw()\n}\n",
        Some(GuessedIndent::Spaces(2)),
    ),
    (
        "three",
        "text",
        "a\n   b\n      c\n   d\n",
        Some(GuessedIndent::Spaces(3)),
    ),
    (
        "eight",
        "text",
        "a\n        b\n                c\n        d\n",
        Some(GuessedIndent::Spaces(8)),
    ),
    (
        "single_level8",
        "text",
        "a\n        b\n        c\n",
        Some(GuessedIndent::Spaces(8)),
    ),
    (
        "cpp_access",
        "cpp",
        "class A {\n public:\n  int x;\n  int y;\n private:\n  int z;\n};\n",
        Some(GuessedIndent::Spaces(2)),
    ),
    (
        "cpp_access_other_ft",
        "c",
        "class A {\n public:\n  int x;\n  int y;\n private:\n  int z;\n};\n",
        Some(GuessedIndent::Spaces(1)),
    ),
    (
        "star_continuation",
        "text",
        "x = [\n    1,\n    2,\n]\n/** doc\n  * a\n  */\n",
        Some(GuessedIndent::Spaces(4)),
    ),
    (
        "alignment",
        "text",
        "foo(a,\n    b,\n    c)\nbar(x,\n    y)\n",
        Some(GuessedIndent::Spaces(4)),
    ),
    (
        "deep2_4",
        "text",
        "a\n  b\n    c\n      d\n    e\n  f\ng\n    h\n    i\n",
        Some(GuessedIndent::Spaces(2)),
    ),
    (
        "lisp",
        "lisp",
        "(defun a ()\n  ; comment\n  (b)\n  (c))\n",
        Some(GuessedIndent::Spaces(2)),
    ),
    (
        "tex",
        "tex",
        "\\begin{x}\n  % c\n  y\n\\end{x}\n",
        Some(GuessedIndent::Spaces(2)),
    ),
    (
        "tab_then_space",
        "text",
        "a\n\tb\n\t  c\n\td\n",
        Some(GuessedIndent::Tabs),
    ),
    (
        "long_ws",
        "text",
        "a\n                                                                                b\n                                                                                c\n",
        Some(GuessedIndent::Spaces(72)),
    ),
    (
        "md_list",
        "markdown",
        "- a\n  - b\n    - c\n  - d\n",
        Some(GuessedIndent::Spaces(2)),
    ),
    (
        "crlf",
        "rust",
        "fn a() {\r\n    b();\r\n    c();\r\n}\r\n",
        Some(GuessedIndent::Spaces(4)),
    ),
];

#[test]
fn guess_indent_matches_neovim() {
    let mut failures = Vec::new();
    for &(name, ft, text, want) in CASES {
        let lines: Vec<&[u8]> = text
            .split_terminator('\n')
            .map(|l| l.strip_suffix('\r').unwrap_or(l).as_bytes())
            .collect();
        let got = guess_indent(lines, ft);
        if got != want {
            failures.push(format!("[{name}] got {got:?}, want {want:?}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
