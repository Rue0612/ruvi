//! `<Tab>`, `<BS>`, `>` and `<` against `expandtab`, `shiftwidth` and `tabstop`.

use super::harness::assert_matches_oracle;

/// Sets the options in both editors, so their different defaults do not matter.
const SPACES: &str = ":set et<CR>:set sw=4<CR>:set ts=8<CR>";
const TABS: &str = ":set noet<CR>:set sw=8<CR>:set ts=8<CR>";
const MIXED: &str = ":set noet<CR>:set sw=4<CR>:set ts=8<CR>";

fn check(name: &str, options: &str, text: &str, keys: &str, want: &str, row: usize, col: usize) {
    let keys = format!("{options}{keys}");
    assert_matches_oracle(name, text, &keys, want, row, col, "NORMAL");
}

#[test]
fn oracle_tab_follows_expandtab() {
    check(
        "tab_indent_spaces",
        SPACES,
        "x",
        "i<Tab><Esc>",
        "    x",
        0,
        3,
    );
    check(
        "tab_midline_spaces",
        SPACES,
        "abx",
        "2li<Tab><Esc>",
        "ab      x",
        0,
        7,
    );
    check("tab_hard", TABS, "x", "i<Tab><Esc>", "\tx", 0, 0);
    check("tab_mixed_one", MIXED, "x", "i<Tab><Esc>", "    x", 0, 3);
    check("tab_mixed_two", MIXED, "x", "i<Tab><Tab><Esc>", "\tx", 0, 0);
    check(
        "tab_mixed_midline",
        MIXED,
        "abx",
        "2li<Tab><Esc>",
        "ab\tx",
        0,
        2,
    );
    check(
        "tab_repeat",
        SPACES,
        "a\nb",
        "i<Tab><Esc>j0.",
        "    a\n    b",
        1,
        3,
    );
}

#[test]
fn oracle_backspace_removes_one_level_of_indent() {
    check("bs_level", SPACES, "        x", "I<BS><Esc>", "    x", 0, 3);
    check("bs_partial", SPACES, "      x", "I<BS><Esc>", "    x", 0, 3);
    check("bs_after_tab", SPACES, "x", "i<Tab><BS><Esc>", "x", 0, 0);
    check("bs_split_tab", MIXED, "\tx", "I<BS><Esc>", "    x", 0, 3);
    check(
        "bs_midline_one",
        SPACES,
        "a    x",
        "5li<BS><Esc>",
        "a   x",
        0,
        3,
    );
}

#[test]
fn oracle_shift_rewrites_the_indent() {
    check("shift_spaces", SPACES, "x", ">>", "    x", 0, 4);
    check("shift_adds_to_indent", SPACES, "  x", ">>", "      x", 0, 6);
    check("shift_hard", TABS, "x", ">>", "\tx", 0, 1);
    check("shift_mixed", MIXED, "    x", ">>", "\tx", 0, 1);
    check("unshift_mixed", MIXED, "\tx", "<lt><lt>", "    x", 0, 4);
    check("unshift_short", SPACES, "  x", "<lt><lt>", "x", 0, 0);
    check(
        "shift_count_is_lines",
        SPACES,
        "a\nb\nc\nd",
        "3>>",
        "    a\n    b\n    c\nd",
        0,
        4,
    );
    check("shift_motion", SPACES, "a\nb", ">j", "    a\n    b", 0, 4);
    check(
        "shift_skips_empty",
        SPACES,
        "a\n\nb",
        ">2j",
        "    a\n\n    b",
        0,
        4,
    );
    check(
        "shift_visual_count",
        SPACES,
        "a\nb",
        "Vj2>",
        "        a\n        b",
        0,
        8,
    );
    check(
        "shift_visual_repeat",
        SPACES,
        "a",
        "V2>.",
        "                a",
        0,
        16,
    );
    check(
        "unshift_visual",
        SPACES,
        "        a\n        b",
        "Vj<lt>",
        "    a\n    b",
        0,
        4,
    );
    check("shift_repeat", SPACES, "a", ">>.", "        a", 0, 8);
}
