//! Keys that came after the first grammar: case, numbers, Insert mode's
//! control keys, `R`, `gi`, `gp`, `gn` and blank lines.

use super::harness::assert_matches_oracle as same;

const N: &str = "NORMAL";

#[test]
fn oracle_case_operators() {
    same("gUiw", "foo bar baz", "wgUiw", "foo BAR baz", 0, 4, N);
    same("guiw", "FOO BAR", "guiw", "foo BAR", 0, 0, N);
    same("g~w", "Foo bar", "g~w", "fOO bar", 0, 0, N);
    same("g?iw", "Hello you", "g?iw", "Uryyb you", 0, 0, N);
    same("gUU", "  foo bar", "$gUU", "  FOO BAR", 0, 2, N);
    same("gUU_in_indent", "    foo", "lgUU", "    FOO", 0, 1, N);
    same("gUgU", "foo", "gUgU", "FOO", 0, 0, N);
    same("guu", "FOO\nBAR", "guu", "foo\nBAR", 0, 0, N);
    same("g~~", "Foo", "g~~", "fOO", 0, 0, N);
    same("g??", "Foo", "g??", "Sbb", 0, 0, N);
    same(
        "2gUU",
        "  foo\nbar\nbaz",
        "$2gUU",
        "  FOO\nBAR\nbaz",
        0,
        4,
        N,
    );
    same("gUj", "foo\nbar\nbaz", "llgUj", "FOO\nBAR\nbaz", 0, 2, N);
    same("gUk", "foo\nbar", "jllgUk", "FOO\nBAR", 0, 2, N);
    same(
        "gUip",
        "foo\nbar\n\nbaz",
        "lgUip",
        "FOO\nBAR\n\nbaz",
        0,
        0,
        N,
    );
    same("gU$", "foo bar", "wgU$", "foo BAR", 0, 4, N);
    same("gU_dot", "aa bb cc", "gUiww.", "AA BB cc", 0, 3, N);
    same("gU_undo", "foo", "gUiwu", "foo", 0, 0, N);
}

#[test]
fn oracle_case_in_visual() {
    same("v_U", "foo bar", "wveU", "foo BAR", 0, 4, N);
    same("v_u", "FOO BAR", "wveu", "FOO bar", 0, 4, N);
    same("v_gU", "foo bar", "vegU", "FOO bar", 0, 0, N);
    same("v_g~", "Foo bar", "veg~", "fOO bar", 0, 0, N);
    same("v_g?", "Foo bar", "veg?", "Sbb bar", 0, 0, N);
    same("V_U", "foo\nbar\nbaz", "VjU", "FOO\nBAR\nbaz", 0, 0, N);
    same("block_U", "foo\nbar", "l<C-v>jU", "fOo\nbAr", 0, 1, N);
    same("v_U_dot", "foo bar", "veUw.", "FOO BAR", 0, 4, N);
}

#[test]
fn oracle_add_to_number() {
    same("ctrl_a", "x = 7", "<C-a>", "x = 8", 0, 4, N);
    same("ctrl_x", "x = 7", "<C-x>", "x = 6", 0, 4, N);
    same("ctrl_a_count", "n 95 z", "10<C-a>", "n 105 z", 0, 4, N);
    same("negative", "a -1", "<C-a>", "a 0", 0, 2, N);
    same("to_negative", "0", "<C-x>", "-1", 0, 1, N);
    same("minus_word", "a-1", "<C-x>", "a-2", 0, 2, N);
    same("zeros", "v007", "<C-a>", "v008", 0, 3, N);
    same("zeros_grow", "099", "<C-a>", "100", 0, 2, N);
    same("hex", "0xff", "<C-a>", "0x100", 0, 4, N);
    same("hex_upper", "0xAF", "<C-a>", "0xB0", 0, 3, N);
    same("hex_inside", "0x0f", "3l<C-a>", "0x10", 0, 3, N);
    same("binary", "0b101", "<C-a>", "0b110", 0, 4, N);
    same("second_number", "1 2", "l<C-a>", "1 3", 0, 2, N);
    same("on_last_digit", "12 5", "l<C-a>", "13 5", 0, 1, N);
    same("no_number", "abc", "<C-a>", "abc", 0, 0, N);
    same("dot", "1 5", "<C-a>w.", "2 6", 0, 2, N);
    same("dot_count", "1", "<C-a>5.", "7", 0, 0, N);
    same("visual", "1\n1\n1", "VG2<C-a>", "3\n3\n3", 0, 0, N);
    same("progressive", "0\n0\n0", "VGg<C-a>", "1\n2\n3", 0, 0, N);
}

#[test]
fn oracle_insert_delete_keys() {
    same("ctrl_w", "", "ifoo bar<C-w>x<Esc>", "foo x", 0, 4, N);
    same("ctrl_w_spaces", "", "ifoo  <C-w>x<Esc>", "x", 0, 0, N);
    same(
        "ctrl_w_punct",
        "",
        "ifoo.bar;<C-w><Esc>",
        "foo.bar",
        0,
        6,
        N,
    );
    // It stops once where the insert began.
    same("ctrl_w_stop", "abc", "$iXY<C-w>z<Esc>", "abzc", 0, 2, N);
    same("ctrl_w_past", "abc def", "wi<C-w>X<Esc>", "Xdef", 0, 0, N);
    same("ctrl_w_join", "ab\ncd", "ji<C-w><Esc>", "abcd", 0, 1, N);
    same("ctrl_w_after", "foo bar", "A<C-w><Esc>", "foo ", 0, 3, N);
    same("ctrl_w_undo", "", "ifoo bar<C-w><Esc>u", "foo bar", 0, 6, N);
    same("ctrl_u", "", "ifoo bar<C-u>x<Esc>", "x", 0, 0, N);
    same("ctrl_u_stop", "abc", "Adef<C-u>x<Esc>", "abcx", 0, 3, N);
    same("ctrl_u_twice", "abc", "Adef<C-u><C-u>x<Esc>", "x", 0, 0, N);
    same("ctrl_u_indent", "    foo", "A<C-u>x<Esc>", "    x", 0, 4, N);
    same("ctrl_h", "", "iabc<C-h><Esc>", "ab", 0, 1, N);
    same("del", "abc", "i<Del><Esc>", "bc", 0, 0, N);
    same("del_join", "ab\ncd", "A<Del><Esc>", "abcd", 0, 1, N);
    same(
        "ctrl_w_dot",
        "a b",
        "Axx yy<C-w>z<Esc>.",
        "a bxx zxx z",
        0,
        10,
        N,
    );
}

#[test]
fn oracle_insert_other_keys() {
    same("ctrl_r", "foo", "yiwA <C-r>0<Esc>", "foo foo", 0, 6, N);
    same(
        "ctrl_r_lines",
        "foo",
        "yyA<C-r>\"x<Esc>",
        "foofoo\nx",
        1,
        0,
        N,
    );
    same("ctrl_o", "foo bar", "A<C-o>0x<Esc>", "xfoo bar", 0, 0, N);
    same("ctrl_o_eol", "foo", "A<C-o>hx<Esc>", "fxoo", 0, 1, N);
    same("ctrl_o_dw", "foo bar", "ix<C-o>dwy<Esc>", "xybar", 0, 1, N);
    same("ctrl_o_end", "foo", "i<C-o>$x<Esc>", "foox", 0, 3, N);
    same("ctrl_o_operator", "a b c", "wix<C-o>D<Esc>", "a x", 0, 2, N);
    same(
        "ctrl_o_visual",
        "foo bar",
        "i<C-o>vedx<Esc>",
        "x bar",
        0,
        0,
        N,
    );
    same("home", "foo", "A<Home>x<Esc>", "xfoo", 0, 0, N);
    same("end", "foo", "i<End>x<Esc>", "foox", 0, 3, N);
    same(
        "ctrl_left",
        "foo bar",
        "A<C-Left>x<Esc>",
        "foo xbar",
        0,
        4,
        N,
    );
    same(
        "ctrl_right",
        "foo bar",
        "i<C-Right>x<Esc>",
        "foo xbar",
        0,
        4,
        N,
    );
    same("ctrl_a", "", "ifoo<Esc>o<C-a><Esc>", "foo\nfoo", 1, 2, N);
    same("ctrl_c", "", "ifoo<C-c>x", "fo", 0, 1, N);
    same("ctrl_j", "", "ia<C-j>b<Esc>", "a\nb", 1, 0, N);
    same("ctrl_v_code", "", "i<C-v>u00e9x<Esc>", "éx", 0, 2, N);
    same("ctrl_v_decimal", "", "i<C-v>065<Esc>", "A", 0, 0, N);
    same(
        "ctrl_v_tab",
        "",
        ":set et<CR>i<C-v><Tab><Esc>",
        "\t",
        0,
        0,
        N,
    );
    same("ctrl_g_u", "", "iab<C-g>ucd<Esc>u", "ab", 0, 1, N);
}

#[test]
fn oracle_insert_shift() {
    let sw = ":set et<CR>:set sw=4<CR>:set ts=8<CR>";
    let check = |name, text, keys: &str, want, col| {
        same(name, text, &format!("{sw}{keys}"), want, 0, col, N);
    };
    check("ctrl_t", "foo", "A<C-t><Esc>", "    foo", 6);
    check("ctrl_t_round", "  foo", "A<C-t><Esc>", "    foo", 6);
    check("ctrl_d", "        foo", "A<C-d><Esc>", "    foo", 6);
    check("ctrl_d_round", "      foo", "A<C-d><Esc>", "    foo", 6);
    check("ctrl_d_none", "foo", "A<C-d><Esc>", "foo", 2);
}

#[test]
fn oracle_replace_mode() {
    same("R", "abcdef", "lRXY<Esc>", "aXYdef", 0, 2, N);
    same("R_past_end", "ab", "RXYZ<Esc>", "XYZ", 0, 2, N);
    same(
        "R_backspace",
        "abcdef",
        "RXYZ<BS><BS><Esc>",
        "Xbcdef",
        0,
        0,
        N,
    );
    same("R_backspace_added", "ab", "RXYZ<BS><Esc>", "XY", 0, 1, N);
    same("R_count", "abcdefgh", "3Rxy<Esc>", "xyxyxygh", 0, 5, N);
    same("R_dot", "abcdef", "RXY<Esc>l.", "XYXYef", 0, 3, N);
    same("R_newline", "abc", "RX<CR>Y<Esc>", "X\nYc", 1, 0, N);
    same("R_undo", "abcdef", "RXYZ<Esc>u", "abcdef", 0, 0, N);
    same("R_ctrl_u", "abcdef", "RXYZ<C-u><Esc>", "abcdef", 0, 0, N);
}

#[test]
fn oracle_insert_places() {
    same("gi", "foo\nbar", "Ax<Esc>jgiy<Esc>", "fooxy\nbar", 0, 4, N);
    same("gI", "  foo", "$gIx<Esc>", "x  foo", 0, 0, N);
}

#[test]
fn oracle_paste_and_move() {
    same("gp", "ab cd", "yiwgpx", "aab cd", 0, 3, N);
    same("gp_lines", "a\nb\nc", "yygp", "a\na\nb\nc", 2, 0, N);
    same("gP_lines", "a\nb", "yygP", "a\na\nb", 1, 0, N);
    same("gp_dot", "a\nb", "yygp.", "a\na\nb\na", 3, 0, N);
}

#[test]
fn oracle_search_match_object() {
    same("gn", "foo bar foo", "/bar<CR>0gnd", "foo  foo", 0, 4, N);
    same("dgn", "foo bar baz", "/bar<CR>dgn", "foo  baz", 0, 4, N);
    same("cgn_dot", "a x a x", "/x<CR>cgny<Esc>.", "a y a y", 0, 6, N);
    same("dgN", "x a x a", "/x<CR>$dgN", "x a  a", 0, 4, N);
    same("v_gn", "a x b x c", "/x<CR>0vgnd", " b x c", 0, 0, N);
}

#[test]
fn oracle_blank_lines() {
    same("below", "a\nb", "]<Space>", "a\n\nb", 0, 0, N);
    same("above", "a\nb", "j[<Space>", "a\n\nb", 2, 0, N);
    same("below_count", "ab", "l2]<Space>", "ab\n\n", 0, 1, N);
}

/// Neovim's `nostartofline`.
#[test]
fn oracle_deleting_lines_keeps_the_column() {
    let text = "one\n  two\nthree\nfour";
    same("dd", text, "2ldd", "  two\nthree\nfour", 0, 2, N);
    same(
        "dd_short",
        "abcdef\nxy\nabcdef",
        "4lddj",
        "xy\nabcdef",
        1,
        4,
        N,
    );
    same("dd_last", "abc\nxyz", "j2ldd", "abc", 0, 2, N);
    same("dj", text, "ldj", "three\nfour", 0, 1, N);
    same("dG", text, "j3ldG", "one", 0, 2, N);
    same("V_d", text, "lVd", "  two\nthree\nfour", 0, 1, N);
    same("dd_dot", text, "ldd.", "three\nfour", 0, 1, N);
    same("dip", "abc\n\nxyz", "ldip", "\nxyz", 0, 0, N);
    same("d_paragraph", "a\n\nxyz", "d}", "\nxyz", 0, 0, N);
}

#[test]
fn oracle_visual_whole_lines() {
    same("v_D", "foo\nbar", "lvD", "bar", 0, 1, N);
    same("v_X", "foo\nbar", "lvX", "bar", 0, 1, N);
    same("v_C", "foo\nbar", "lvCx<Esc>", "x\nbar", 0, 0, N);
    same("v_gJ", "foo\n  bar", "VjgJ", "foo  bar", 0, 3, N);
}
