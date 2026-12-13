use std::fs;

use ruvi_core::editor::{BufferId, EditorState};
use ruvi_modal::{Action, DispatchOutcome, ModalEngine, ModalError, ScopeContext};

use super::harness::{
    EditorOutcomeSnapshot, TempOracleDir, assert_matches_oracle, oracle_enabled,
    run_nvim_ex_on_file, run_ruvi,
};

#[test]
fn oracle_insert_entries_and_exits() {
    assert_matches_oracle("i_before", "abc", "liX<Esc>", "aXbc", 0, 1, "NORMAL");

    // Staying in Insert mode without `<Esc>` keeps `Mode::Insert` at column 2
    // (note: Neovim's `feedkeys(..., "tx")` auto-exits Insert mode on empty typeahead).
    let (stay_insert, _, _) = run_ruvi("abc", "liX");
    assert_eq!(
        stay_insert,
        EditorOutcomeSnapshot {
            text: "aXbc".to_owned(),
            row: 0,
            byte_col: 2,
            mode: "INSERT",
        }
    );

    assert_matches_oracle("a_after", "abc", "laX<Esc>", "abXc", 0, 2, "NORMAL");
    assert_matches_oracle("a_empty_line", "", "aZ<Esc>", "Z", 0, 0, "NORMAL");
    assert_matches_oracle("I_indented", "  abc", "$IX<Esc>", "  Xabc", 0, 2, "NORMAL");
    assert_matches_oracle("A_eol", "abc", "AX<Esc>", "abcX", 0, 3, "NORMAL");
    assert_matches_oracle(
        "o_autoindent",
        "  abc",
        "oXYZ<Esc>",
        "  abc\n  XYZ",
        1,
        4,
        "NORMAL",
    );
    assert_matches_oracle(
        "O_autoindent",
        "  abc",
        "OXYZ<Esc>",
        "  XYZ\n  abc",
        0,
        4,
        "NORMAL",
    );
    assert_matches_oracle("i_esc_at_col0", "abc", "i<Esc>", "abc", 0, 0, "NORMAL");
}

#[test]
fn oracle_backspace_newline_utf8_insert_and_x() {
    assert_matches_oracle("bs_midline", "abcd", "2li<BS><Esc>", "acd", 0, 0, "NORMAL");
    assert_matches_oracle(
        "bs_join_lines",
        "abc\ndef",
        "ji<BS><Esc>",
        "abcdef",
        0,
        2,
        "NORMAL",
    );
    assert_matches_oracle(
        "cr_autoindent",
        "  abc",
        "$i<CR>xy<Esc>",
        "  ab\n  xyc",
        1,
        3,
        "NORMAL",
    );
    assert_matches_oracle(
        "cr_inside_indent",
        "   abc",
        "li<CR>X<Esc>",
        " \n Xabc",
        1,
        1,
        "NORMAL",
    );
    assert_matches_oracle("utf8_insert_x", "a🦀b", "lx", "ab", 0, 1, "NORMAL");
    assert_matches_oracle(
        "utf8_insert_chars",
        "a🦀b",
        "lié<Esc>",
        "aé🦀b",
        0,
        1,
        "NORMAL",
    );
    assert_matches_oracle("x_single", "abcd", "lx", "acd", 0, 1, "NORMAL");
    assert_matches_oracle("3x", "abcdef", "l3x", "aef", 0, 1, "NORMAL");
    assert_matches_oracle("x_clamps_at_eol", "ab", "99x", "", 0, 0, "NORMAL");
}

#[test]
fn bracketed_paste_is_atomic_in_insert_and_ignored_in_normal() {
    let mut engine = ModalEngine::new();
    let mut editor = EditorState::new();
    editor.open_text("hello world", None);
    let ctx = ScopeContext::new(BufferId(1));

    // Normal mode ignores paste
    assert_eq!(engine.handle_paste("ignored".to_owned()), [] as [_; 0]);

    // Enter insert after 'hello' (`5la`)
    for kp in ruvi_modal::KeySequence::parse("4la").unwrap().as_slice() {
        for a in engine.handle_key(*kp, &ctx) {
            engine.execute_action(a, &mut editor).unwrap();
        }
    }

    let paste_actions = engine.handle_paste(",\r\nrust".to_owned());
    assert_eq!(
        paste_actions,
        vec![Action::InsertPaste(",\r\nrust".to_owned())]
    );
    for a in paste_actions {
        engine.execute_action(a, &mut editor).unwrap();
    }
    for kp in ruvi_modal::KeySequence::parse("<Esc>").unwrap().as_slice() {
        for a in engine.handle_key(*kp, &ctx) {
            engine.execute_action(a, &mut editor).unwrap();
        }
    }

    assert_eq!(
        editor.active_buffer().rope().to_string(),
        "hello,\nrust world"
    );
    // Coalesced with Insert session into a single undo entry
    assert_eq!(editor.active_buffer().undo_depth(), 1);
}

#[test]
fn ex_commands_write_quit_force_quit_wq_and_cquit_match_oracle() {
    // Clean `:q` succeeds with Quit (exit 0)
    let (_, clean_q, _) = run_ruvi("hello", ":q<CR>");
    assert_eq!(clean_q.unwrap(), DispatchOutcome::Quit);

    // Dirty `:q` refuses with ModalError::DirtyBuffer
    let (snap, dirty_q, is_dirty) = run_ruvi("hello", "x:q<CR>");
    assert!(is_dirty);
    assert_eq!(snap.text, "ello");
    assert!(matches!(dirty_q, Err(ModalError::DirtyBuffer)));

    // Dirty `:q!` succeeds with Quit (exit 0)
    let (_, force_q, _) = run_ruvi("hello", "x:q!<CR>");
    assert_eq!(force_q.unwrap(), DispatchOutcome::Quit);

    // Dirty `:cq` succeeds with CQuit (exit 1)
    let (_, cq, _) = run_ruvi("hello", "x:cq<CR>");
    let cq_out = cq.unwrap();
    assert_eq!(cq_out, DispatchOutcome::CQuit);
    assert_eq!(cq_out.exit_code(), Some(1));

    // `:w` and `:wq` write file atomically
    let dir = TempOracleDir::new("ruvi_ex");
    let file_path = dir.path().join("doc.txt");
    fs::write(&file_path, "start").unwrap();

    let mut engine = ModalEngine::new();
    let mut editor = EditorState::new();
    editor.open_file(&file_path).unwrap();
    let ctx = ScopeContext::new(editor.active_buffer_id());

    for kp in ruvi_modal::KeySequence::parse("A!<Esc>:w<CR>")
        .unwrap()
        .as_slice()
    {
        for a in engine.handle_key(*kp, &ctx) {
            let out = engine.execute_action(a, &mut editor).unwrap();
            assert_eq!(out, DispatchOutcome::Continue);
        }
    }
    assert!(!editor.any_dirty());
    assert_eq!(fs::read_to_string(&file_path).unwrap(), "start!");

    let mut wq_out = DispatchOutcome::Continue;
    for kp in ruvi_modal::KeySequence::parse("A?<Esc>:wq<CR>")
        .unwrap()
        .as_slice()
    {
        for a in engine.handle_key(*kp, &ctx) {
            wq_out = engine.execute_action(a, &mut editor).unwrap();
        }
    }
    assert_eq!(wq_out, DispatchOutcome::Quit);
    assert_eq!(wq_out.exit_code(), Some(0));
    assert_eq!(fs::read_to_string(&file_path).unwrap(), "start!?");

    if oracle_enabled() {
        let (code_q_bang, content_q_bang) = run_nvim_ex_on_file("start", "x:q!<CR>");
        assert_eq!(code_q_bang, Some(0));
        assert_eq!(content_q_bang, "start");

        let (code_wq, content_wq) = run_nvim_ex_on_file("start", "A!<Esc>:wq<CR>");
        assert_eq!(code_wq, Some(0));
        assert_eq!(content_wq, "start!");

        let (code_cq, content_cq) = run_nvim_ex_on_file("start", "A!<Esc>:cq<CR>");
        assert_eq!(code_cq, Some(1));
        assert_eq!(content_cq, "start");
    }
}
