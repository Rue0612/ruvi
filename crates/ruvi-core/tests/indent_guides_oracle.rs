//! `indent-blankline.nvim` port: expected overlays recorded from Neovim 0.9.5
//! with ibl (master 241f445, `setup({ scope = { enabled = false } })`),
//! `listchars=tab:» ,trail:·,nbsp:␣`. Each row lists the drawn characters
//! and, per character, `I` (guide color) or `w` (whitespace color).

use ruvi_core::indent_guides::{GuideChars, GuideColor, IndentOptions, compute};

type Row = (usize, &'static str, &'static str);
type Case = (
    &'static str,
    usize,
    usize,
    bool,
    &'static str,
    &'static [Row],
);

/// (name, shiftwidth, tabstop, list, text, rows with an overlay)
const CASES: &[Case] = &[
    (
        "rust_basic",
        4,
        8,
        true,
        "fn a() {\n    if x {\n        y();\n\n    }\n}",
        &[
            (1, "▎   ", "Iwww"),
            (2, "▎   ▎   ", "IwwwIwww"),
            (3, "▎   ▎", "IwwwI"),
            (4, "▎   ", "Iwww"),
        ],
    ),
    (
        "blank_between",
        4,
        8,
        true,
        "fn a() {\n    let x = 1;\n\n    let y = 2;\n}",
        &[(1, "▎   ", "Iwww"), (2, "▎", "I"), (3, "▎   ", "Iwww")],
    ),
    (
        "blank_before_end",
        4,
        8,
        true,
        "fn a() {\n    if x {\n        y();\n\n\n    }\n}",
        &[
            (1, "▎   ", "Iwww"),
            (2, "▎   ▎   ", "IwwwIwww"),
            (3, "▎   ▎", "IwwwI"),
            (4, "▎   ▎", "IwwwI"),
            (5, "▎   ", "Iwww"),
        ],
    ),
    (
        "blank_before_dedent_no_end",
        4,
        8,
        true,
        "def f():\n    if x:\n        y()\n\n    z()\n",
        &[
            (1, "▎   ", "Iwww"),
            (2, "▎   ▎   ", "IwwwIwww"),
            (3, "▎", "I"),
            (4, "▎   ", "Iwww"),
        ],
    ),
    (
        "blank_at_end",
        4,
        8,
        true,
        "def f():\n    x()\n\n",
        &[(1, "▎   ", "Iwww")],
    ),
    (
        "two_spaces",
        2,
        8,
        true,
        "a:\n  b:\n    c: 1\n  d: 2\n\ne: 3",
        &[(1, "▎ ", "Iw"), (2, "▎ ▎ ", "IwIw"), (3, "▎ ", "Iw")],
    ),
    (
        "sw2_with_4",
        2,
        8,
        true,
        "fn a() {\n    if x {\n        y();\n    }\n}",
        &[
            (1, "▎   ", "Iwww"),
            (2, "▎   ▎   ", "IwwwIwww"),
            (3, "▎   ", "Iwww"),
        ],
    ),
    (
        "alignment_cap",
        4,
        8,
        true,
        "fn a() {\n    foo(a,\n        b,\n        c);\n    bar();\n}",
        &[
            (1, "▎   ", "Iwww"),
            (2, "▎   ▎   ", "IwwwIwww"),
            (3, "▎   ▎   ", "IwwwIwww"),
            (4, "▎   ", "Iwww"),
        ],
    ),
    (
        "alignment_odd",
        4,
        8,
        true,
        "fn a() {\n    let x = foo(a,\n                b);\n    z();\n}",
        &[
            (1, "▎   ", "Iwww"),
            (2, "▎   ▎           ", "IwwwIwwwwwwwwwww"),
            (3, "▎   ", "Iwww"),
        ],
    ),
    (
        "odd_spaces",
        4,
        8,
        true,
        "a\n   b\n      c\n  d",
        &[(1, "▎  ", "Iww"), (2, "▎  ▎  ", "IwwIww"), (3, "▎ ", "Iw")],
    ),
    (
        "tabs_list",
        8,
        8,
        true,
        "int f() {\n\tif (x) {\n\t\ty();\n\n\t}\n}",
        &[
            (1, "»       ", "Iwwwwwww"),
            (2, "»       »       ", "IwwwwwwwIwwwwwww"),
            (3, "»       »", "IwwwwwwwI"),
            (4, "»       ", "Iwwwwwww"),
        ],
    ),
    (
        "tabs_nolist",
        8,
        8,
        false,
        "int f() {\n\tif (x) {\n\t\ty();\n\n\t}\n}",
        &[
            (1, "▎       ", "Iwwwwwww"),
            (2, "▎       ▎       ", "IwwwwwwwIwwwwwww"),
            (3, "▎       ▎", "IwwwwwwwI"),
            (4, "▎       ", "Iwwwwwww"),
        ],
    ),
    (
        "tabs_ts4",
        4,
        4,
        true,
        "func f() {\n\tif x {\n\t\ty()\n\t}\n}",
        &[
            (1, "»   ", "Iwww"),
            (2, "»   »   ", "IwwwIwww"),
            (3, "»   ", "Iwww"),
        ],
    ),
    (
        "tab_then_spaces",
        4,
        8,
        true,
        "a\n\t  b\n\t    c",
        &[
            (1, "»         ", "Iwwwwwwwww"),
            (2, "»         ▎ ", "IwwwwwwwwwIw"),
        ],
    ),
    (
        "spaces_then_tab",
        4,
        8,
        true,
        "a\n  \tb",
        &[(1, "▎ »     ", "IwIwwwww")],
    ),
    (
        "whitespace_only",
        4,
        8,
        true,
        "fn a() {\n    x();\n        \n    y();\n}",
        &[
            (1, "▎   ", "Iwww"),
            (2, "▎···▎···", "IwwwIwww"),
            (3, "▎   ", "Iwww"),
        ],
    ),
    (
        "whitespace_only_short",
        4,
        8,
        true,
        "fn a() {\n        x();\n  \n        y();\n}",
        &[
            (1, "▎       ", "Iwwwwwww"),
            (2, "▎·", "Iw"),
            (3, "▎       ", "Iwwwwwww"),
        ],
    ),
    (
        "lua_end",
        2,
        8,
        true,
        "function f()\n  if x then\n    y()\n\n  end\nend",
        &[
            (1, "▎ ", "Iw"),
            (2, "▎ ▎ ", "IwIw"),
            (3, "▎ ▎", "IwI"),
            (4, "▎ ", "Iw"),
        ],
    ),
    (
        "deep",
        4,
        8,
        true,
        "a {\n    b {\n        c {\n            d\n        }\n    }\n}",
        &[
            (1, "▎   ", "Iwww"),
            (2, "▎   ▎   ", "IwwwIwww"),
            (3, "▎   ▎   ▎   ", "IwwwIwwwIwww"),
            (4, "▎   ▎   ", "IwwwIwww"),
            (5, "▎   ", "Iwww"),
        ],
    ),
    (
        "sw0",
        0,
        4,
        true,
        "a {\n    b\n        c\n}",
        &[(1, "▎   ", "Iwww"), (2, "▎   ▎   ", "IwwwIwww")],
    ),
    ("empty_file", 4, 8, true, "", &[]),
    (
        "closing_bracket_blank",
        4,
        8,
        true,
        "let v = [\n    1,\n\n];",
        &[(1, "▎   ", "Iwww"), (2, "▎", "I")],
    ),
    (
        "paren_blank",
        4,
        8,
        true,
        "f(\n    a,\n\n)",
        &[(1, "▎   ", "Iwww"), (2, "▎", "I")],
    ),
    (
        "multi_blank_mid",
        4,
        8,
        true,
        "class A:\n    def f(self):\n        x()\n\n\n    def g(self):\n        y()",
        &[
            (1, "▎   ", "Iwww"),
            (2, "▎   ▎   ", "IwwwIwww"),
            (3, "▎", "I"),
            (4, "▎", "I"),
            (5, "▎   ", "Iwww"),
            (6, "▎   ▎   ", "IwwwIwww"),
        ],
    ),
];

#[test]
fn indent_guides_match_neovim() {
    let mut failures = Vec::new();
    for &(name, sw, ts, list, text, want) in CASES {
        let lines: Vec<&str> = text.split('\n').collect();
        let opts = IndentOptions {
            shiftwidth: sw,
            tabstop: ts,
            smart_indent_cap: true,
        };
        let chars = GuideChars {
            indent: '▎',
            tab: list.then_some(('»', ' ', None)),
            trail: list.then_some('·'),
        };
        let got: Vec<(usize, String, String)> = compute(&lines, 0, opts, chars, None)
            .iter()
            .enumerate()
            .filter(|(_, drawn)| !drawn.cells.is_empty())
            .map(|(row, drawn)| {
                let s = drawn.cells.iter().map(|c| c.ch).collect();
                let h = drawn
                    .cells
                    .iter()
                    .map(|c| {
                        if c.color == GuideColor::Indent {
                            'I'
                        } else {
                            'w'
                        }
                    })
                    .collect();
                (row, s, h)
            })
            .collect();
        let want: Vec<(usize, String, String)> = want
            .iter()
            .map(|&(r, s, h)| (r, s.to_owned(), h.to_owned()))
            .collect();
        if got != want {
            failures.push(format!("[{name}]\n  got  {got:?}\n  want {want:?}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
