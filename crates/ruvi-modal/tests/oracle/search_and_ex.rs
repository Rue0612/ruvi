use ruvi_modal::{DispatchOutcome, ModalError};

use super::harness::{
    assert_matches_oracle, oracle_enabled, run_nvim_ex_on_file, run_ruvi,
};

#[test]
fn oracle_forward_and_backward_search_and_repeat_n_big_n() {
    assert_matches_oracle(
        "slash_n_N",
        "alpha beta\ngamma alpha\nalpha delta",
        "/alpha<CR>nN",
        "alpha beta\ngamma alpha\nalpha delta",
        1,
        6,
        "NORMAL",
    );

    assert_matches_oracle(
        "qmark_wrap",
        "one two\nthree one\nfour",
        "?one<CR>",
        "one two\nthree one\nfour",
        1,
        6,
        "NORMAL",
    );
}

#[test]
fn oracle_word_under_cursor_star_and_hash() {
    assert_matches_oracle(
        "star_hash",
        "foo bar foo\nbaz foo",
        "l*#",
        "foo bar foo\nbaz foo",
        0,
        0,
        "NORMAL",
    );
}

#[test]
fn oracle_operator_pending_search_d_slash() {
    assert_matches_oracle(
        "op_slash",
        "hello world\nnext line",
        "d/world<CR>",
        "world\nnext line",
        0,
        0,
        "NORMAL",
    );
}

#[test]
fn oracle_substitute_percent_g_ampersand_and_single_u_undo() {
    assert_matches_oracle(
        "sub_percent_g",
        "  foo one\n  foo two\n  baz",
        ":%s/foo/bar/g<CR>",
        "  bar one\n  bar two\n  baz",
        1,
        2,
        "NORMAL",
    );

    assert_matches_oracle(
        "sub_undo",
        "  foo one\n  foo two",
        ":%s/foo/bar/g<CR>u",
        "  foo one\n  foo two",
        0,
        0,
        "NORMAL",
    );

    assert_matches_oracle(
        "sub_ampersand",
        "foo one\nfoo two",
        ":%s/foo/[&]/g<CR>",
        "[foo] one\n[foo] two",
        1,
        0,
        "NORMAL",
    );
}

#[test]
fn oracle_ex_confirm_and_cquit_parity() {
    // Dirty `:cq` exits with code 1 without writing disk file
    let (_, cq, is_dirty) = run_ruvi("initial", "A!<Esc>:cq<CR>");
    assert!(is_dirty);
    let cq_out = cq.unwrap();
    assert_eq!(cq_out, DispatchOutcome::CQuit);
    assert_eq!(cq_out.exit_code(), Some(1));

    // Plain `:q` on dirty buffer refuses with E37
    let (_, q_err, _) = run_ruvi("initial", "x:q<CR>");
    assert!(matches!(q_err, Err(ModalError::DirtyBuffer)));

    // `:confirm q` followed by `d` discards changes and quits cleanly
    let (_, confirm_discard, _) = run_ruvi("initial", "A!<Esc>:confirm q<CR>d");
    assert_eq!(confirm_discard.unwrap(), DispatchOutcome::Quit);

    // `:confirm q` followed by `c` cancels and preserves dirty buffer
    let (cancel_snap, confirm_cancel, cancel_dirty) = run_ruvi("initial", "A!<Esc>:confirm q<CR>c");
    assert_eq!(confirm_cancel.unwrap(), DispatchOutcome::Continue);
    assert!(cancel_dirty);
    assert_eq!(cancel_snap.text, "initial!");

    if oracle_enabled() {
        let (code_cq, text_cq) = run_nvim_ex_on_file("initial", "A!<Esc>:cq<CR>");
        assert_eq!(code_cq, Some(1));
        assert_eq!(text_cq, "initial");

        let (code_q_bang, text_q_bang) = run_nvim_ex_on_file("initial", "A!<Esc>:q!<CR>");
        assert_eq!(code_q_bang, Some(0));
        assert_eq!(text_q_bang, "initial");
    }
}
