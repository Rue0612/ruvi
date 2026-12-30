//! The column `j` and `k` go back to: a command that moves the cursor or
//! changes the text sets it, as a motion does.

use super::harness::assert_matches_oracle as same;

const N: &str = "NORMAL";
const DOC: &str = "aaa bbb (ccc) 1\naaa bbb (ccc) 1\naaa bbb (ccc) 1";

/// Runs `keys` on the first line of [`DOC`] and then `j`, which has to land on
/// `col` of the second line.
fn lands(keys: &str, first_line: &str, col: usize) {
    let text = DOC.replacen("aaa bbb (ccc) 1", first_line, 1);
    same(keys, DOC, &format!("{keys}j"), &text, 1, col, N);
}

#[test]
fn oracle_changes_set_the_column() {
    lands("0<C-a>", "aaa bbb (ccc) 2", 14);
    lands("~", "Aaa bbb (ccc) 1", 1);
    lands("5lD", "aaa b", 4);
    lands("5lx", "aaa bb (ccc) 1", 5);
    lands("$x", "aaa bbb (ccc) ", 13);
    lands("5ldiw", "aaa  (ccc) 1", 4);
    lands("ylp", "aaaa bbb (ccc) 1", 1);
    lands("xp", "aaa bbb (ccc) 1", 1);
    lands("5lrX", "aaa bXb (ccc) 1", 5);
    lands("5lgUiw", "aaa BBB (ccc) 1", 4);
}

#[test]
fn oracle_moves_without_a_motion_set_the_column() {
    lands("5lyiw", "aaa bbb (ccc) 1", 4);
    lands("/ccc<CR>", "aaa bbb (ccc) 1", 9);
    lands("vllo<Esc>", "aaa bbb (ccc) 1", 0);
    lands("5lmajj`a", "aaa bbb (ccc) 1", 5);
}

#[test]
fn oracle_shifted_lines_keep_the_column() {
    same(
        "indent",
        "abcdef\nabcdef",
        "4l>>j",
        "    abcdef\nabcdef",
        1,
        4,
        N,
    );
    same(
        "yk",
        "abcdef\nabcdef\nab",
        "4ljykj",
        "abcdef\nabcdef\nab",
        1,
        4,
        N,
    );
}

#[test]
fn oracle_a_macro_stops_on_the_last_line() {
    let keys = "qa0<C-a>jq9@a";
    same("macro", "x 1\nx 1\nx 1", keys, "x 2\nx 2\nx 2", 2, 2, N);
}
