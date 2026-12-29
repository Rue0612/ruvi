//! The last line of a file (decision 0110). The harness runs every case on a
//! file that ends with a line break and on one that does not.

use super::harness::{EditorOutcomeSnapshot, oracle_enabled, run_nvim, run_ruvi};

/// Name, lines, keys, lines after, row, column. All end in Normal mode.
type Case = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    usize,
    usize,
);

const CASES: &[Case] = &[
    ("end_of_file", "a\nb", "G", "a\nb", 1, 0),
    ("down_stops", "a\nb", "9j", "a\nb", 1, 0),
    ("last_empty_line", "a\n", "G", "a\n", 1, 0),
    ("open_below", "a\nb", "Go<Esc>", "a\nb\n", 2, 0),
    ("open_and_type", "a", "ob<Esc>oc<Esc>", "a\nb\nc", 2, 0),
    ("open_and_join", "a", "o<BS>b<Esc>", "ab", 0, 1),
    ("delete_last", "a\nb", "Gdd", "a", 0, 0),
    ("delete_to_end", "a\nb\nc", "jdG", "a", 0, 0),
    ("delete_all", "a\nb", "dG", "", 0, 0),
    (
        "delete_all_and_type",
        "a\nb",
        "dGix<CR>y<Esc>",
        "x\ny",
        1,
        0,
    ),
    ("empty_last_line", "a\nb", "GD", "a\n", 1, 0),
    ("empty_and_delete", "a\nb", "GDdd", "a", 0, 0),
    ("paste_after_last", "a\nb", "yyGp", "a\nb\na", 2, 0),
    ("paste_before_empty", "a\n", "yyGP", "a\na\n", 1, 0),
    ("yank_with_last_empty", "a\n", "yjP", "a\n\na\n", 0, 0),
    ("delete_with_last_empty", "x\na\n", "jdjP", "a\n\nx", 0, 0),
    ("undo_open", "a", "ob<Esc>u", "a", 0, 0),
    ("undo_delete", "a\nb", "Gddu", "a\nb", 1, 0),
    ("redo_open", "a", "ob<Esc>u<C-r>", "a\nb", 1, 0),
    ("visual_line", "a\nb", "VGd", "", 0, 0),
    ("visual_char", "a\nb", "vGd", "", 0, 0),
    ("visual_paste_all", "a\nb", "yyVGp", "a", 0, 0),
    ("join_at_end", "a\nb", "GJ", "a\nb", 1, 0),
    ("change_last", "a\nb", "Gccx<Esc>", "a\nx", 1, 0),
    ("word_stops", "a\nb", "9w", "a\nb", 1, 0),
    ("sentence_stops", "a b", ")", "a b", 0, 2),
    ("paragraph_stops", "a b\nc d", "}", "a b\nc d", 1, 2),
    ("search_line_starts", "a\nb", "/^<CR>n", "a\nb", 0, 0),
    ("block_append", "a\nb", "<C-v>GAx<Esc>", "ax\nbx", 0, 0),
    ("move_last_line", "a\nb", ":2m0<CR>", "b\na", 0, 0),
];

/// Tells every difference at once: only CI has the Neovim to compare with.
#[test]
fn oracle_last_line() {
    let mut failures = Vec::new();
    for &(name, lines, keys, want, row, col) in CASES {
        let want = EditorOutcomeSnapshot {
            text: want.to_owned(),
            row,
            byte_col: col,
            mode: "NORMAL",
        };
        let (ruvi, _, _) = run_ruvi(lines, keys);
        if ruvi != want {
            failures.push(format!("{name}: want {want:?}\n  ruvi {ruvi:?}"));
        }
        if oracle_enabled() {
            let nvim = run_nvim(lines, keys);
            if nvim != want {
                failures.push(format!("{name}: want {want:?}\n  nvim {nvim:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
