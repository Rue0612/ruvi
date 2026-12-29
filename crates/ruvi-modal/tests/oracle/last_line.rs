//! The last line of a file (decision 0110). The harness runs every case on a
//! file that ends with a line break and on one that does not.

use super::harness::assert_matches_oracle;

/// Name, lines, keys, lines after, row, column, mode.
type Case = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    usize,
    usize,
    &'static str,
);

const CASES: &[Case] = &[
    ("end_of_file", "a\nb", "G", "a\nb", 1, 0, "NORMAL"),
    ("down_stops", "a\nb", "9j", "a\nb", 1, 0, "NORMAL"),
    ("last_empty_line", "a\n", "G", "a\n", 1, 0, "NORMAL"),
    ("open_below", "a\nb", "Go", "a\nb\n", 2, 0, "INSERT"),
    (
        "open_and_type",
        "a",
        "ob<Esc>oc<Esc>",
        "a\nb\nc",
        2,
        0,
        "NORMAL",
    ),
    ("open_and_join", "a", "o<BS>b", "ab", 0, 2, "INSERT"),
    ("delete_last", "a\nb", "Gdd", "a", 0, 0, "NORMAL"),
    ("delete_to_end", "a\nb\nc", "jdG", "a", 0, 0, "NORMAL"),
    ("delete_all", "a\nb", "dG", "", 0, 0, "NORMAL"),
    (
        "delete_all_and_type",
        "a\nb",
        "dGix<CR>y<Esc>",
        "x\ny",
        1,
        0,
        "NORMAL",
    ),
    ("empty_last_line", "a\nb", "GD", "a\n", 1, 0, "NORMAL"),
    ("empty_and_delete", "a\nb", "GDdd", "a", 0, 0, "NORMAL"),
    (
        "paste_after_last",
        "a\nb",
        "yyGp",
        "a\nb\na",
        2,
        0,
        "NORMAL",
    ),
    (
        "paste_before_empty",
        "a\n",
        "yyGP",
        "a\na\n",
        1,
        0,
        "NORMAL",
    ),
    (
        "yank_with_last_empty",
        "a\n",
        "yjP",
        "a\n\na\n",
        0,
        0,
        "NORMAL",
    ),
    (
        "delete_with_last_empty",
        "x\na\n",
        "jdjP",
        "a\n\nx",
        0,
        0,
        "NORMAL",
    ),
    ("undo_open", "a", "ob<Esc>u", "a", 0, 0, "NORMAL"),
    ("undo_delete", "a\nb", "Gddu", "a\nb", 1, 0, "NORMAL"),
    ("redo_open", "a", "ob<Esc>u<C-r>", "a\nb", 1, 0, "NORMAL"),
    ("visual_line", "a\nb", "VGd", "", 0, 0, "NORMAL"),
    ("visual_char", "a\nb", "vGd", "", 0, 0, "NORMAL"),
    ("visual_paste_all", "a\nb", "yyVGp", "a", 0, 0, "NORMAL"),
    ("join_at_end", "a\nb", "GJ", "a\nb", 1, 0, "NORMAL"),
    ("change_last", "a\nb", "Gccx<Esc>", "a\nx", 1, 0, "NORMAL"),
    ("word_stops", "a\nb", "9w", "a\nb", 1, 0, "NORMAL"),
    ("sentence_stops", "a b", ")", "a b", 0, 2, "NORMAL"),
    (
        "paragraph_stops",
        "a b\nc d",
        "}",
        "a b\nc d",
        1,
        2,
        "NORMAL",
    ),
    (
        "search_line_starts",
        "a\nb",
        "/^<CR>n",
        "a\nb",
        0,
        0,
        "NORMAL",
    ),
    (
        "block_append",
        "a\nb",
        "<C-v>GAx<Esc>",
        "ax\nbx",
        0,
        0,
        "NORMAL",
    ),
    ("move_last_line", "a\nb", ":2m0<CR>", "b\na", 0, 0, "NORMAL"),
];

#[test]
fn oracle_last_line() {
    for &(name, lines, keys, want, row, col, mode) in CASES {
        assert_matches_oracle(name, lines, keys, want, row, col, mode);
    }
}
