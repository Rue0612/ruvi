//! Where the cursor is after a paste of more than one line.

use super::harness::{Case, assert_cases};

const CASES: &[Case] = &[
    (
        "paste_lines_before",
        "ab cd\n  ef\ngh ij",
        "vjyP",
        "ab cd\n ab cd\n  ef\ngh ij",
        0,
        0,
    ),
    (
        "paste_lines_after",
        "ab cd\n  ef\ngh ij",
        "wvjdp",
        "ab cd\n  ef\ngh ij",
        0,
        3,
    ),
    (
        "paste_lines_twice",
        "ab cd\n  ef\ngh ij",
        "vjy2p",
        "aab cd\n ab cd\n b cd\n  ef\ngh ij",
        0,
        1,
    ),
    (
        "paste_and_go_past",
        "ab cd\n  ef\ngh ij",
        "vjygP",
        "ab cd\n ab cd\n  ef\ngh ij",
        1,
        1,
    ),
];

#[test]
fn oracle_paste_cursor() {
    assert_cases(CASES);
}
