//! Closed folds: `j`/`k` step over them and operators take them whole.

use ruvi_modal::ModalError;

use super::harness::{assert_folds_match_oracle, run_ruvi_with_folds};

const TEXT: &str = "a0\n  b1 {\n    c2\n    d3\n  }\ne5\nf6";
/// Outer fold rows 1..=4 with an inner fold rows 2..=3, both closed.
const FOLDS: &[(usize, usize)] = &[(1, 4), (2, 3)];

#[test]
fn oracle_j_and_k_step_over_closed_folds() {
    assert_folds_match_oracle("j_onto_fold", TEXT, FOLDS, "j", TEXT, 1, 0, "NORMAL");
    assert_folds_match_oracle("j_past_fold", TEXT, FOLDS, "jj", TEXT, 5, 0, "NORMAL");
    assert_folds_match_oracle("count_j", TEXT, FOLDS, "3j", TEXT, 6, 0, "NORMAL");
    assert_folds_match_oracle("k_onto_fold", TEXT, FOLDS, "G2k", TEXT, 1, 0, "NORMAL");
    assert_folds_match_oracle("plus_minus", TEXT, FOLDS, "+-", TEXT, 0, 0, "NORMAL");
}

#[test]
fn oracle_operators_take_closed_folds_whole() {
    assert_folds_match_oracle("dd_fold", TEXT, FOLDS, "jdd", "a0\ne5\nf6", 1, 0, "NORMAL");
    assert_folds_match_oracle("count_dd", TEXT, FOLDS, "2dd", "e5\nf6", 0, 0, "NORMAL");
    assert_folds_match_oracle("dj", TEXT, FOLDS, "dj", "e5\nf6", 0, 0, "NORMAL");
    assert_folds_match_oracle("dk_below", TEXT, FOLDS, "6Gdk", "a0\nf6", 1, 0, "NORMAL");
    assert_folds_match_oracle("dk", TEXT, FOLDS, "5Gdk", "e5\nf6", 0, 0, "NORMAL");
    assert_folds_match_oracle("x_on_fold", TEXT, FOLDS, "jx", "a0\ne5\nf6", 1, 0, "NORMAL");
    assert_folds_match_oracle(
        "yy_p",
        TEXT,
        FOLDS,
        "jyyGp",
        "a0\n  b1 {\n    c2\n    d3\n  }\ne5\nf6\n  b1 {\n    c2\n    d3\n  }",
        7,
        2,
        "NORMAL",
    );
}

#[test]
fn oracle_zo_za_zr_open_folds() {
    // `zo` opens one level: the inner fold stays closed.
    assert_folds_match_oracle("zo_j", TEXT, FOLDS, "jzoj", TEXT, 2, 0, "NORMAL");
    assert_folds_match_oracle("zo_jj", TEXT, FOLDS, "jzojj", TEXT, 4, 0, "NORMAL");
    assert_folds_match_oracle("za_jj", TEXT, FOLDS, "jzajj", TEXT, 4, 0, "NORMAL");
    assert_folds_match_oracle("zo_inner", TEXT, FOLDS, "3Gzoj", TEXT, 4, 0, "NORMAL");
    assert_folds_match_oracle("zo_count", TEXT, FOLDS, "3G2zoj", TEXT, 3, 0, "NORMAL");
    assert_folds_match_oracle("zR_jj", TEXT, FOLDS, "zRjj", TEXT, 2, 0, "NORMAL");
}

#[test]
fn zc_without_a_fold_is_e490() {
    let (snap, outcome, _) = run_ruvi_with_folds(TEXT, &[], "zc");
    assert!(
        matches!(outcome, Err(ModalError::NoFoldFound)),
        "{outcome:?}"
    );
    assert_eq!(snap.text, TEXT);
    let (_, outcome, _) = run_ruvi_with_folds(TEXT, FOLDS, "jzo");
    assert!(outcome.is_ok(), "{outcome:?}");
}
