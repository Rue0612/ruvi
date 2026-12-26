use ruvi_core::coords::BufferRow;
use ruvi_core::editor::{EditorState, WindowOptions};
use ruvi_core::registers::{RegisterKind, RegisterName};
use ruvi_modal::{
    Action, DispatchOutcome, KeyCode, KeyModifiers, KeyPress, KeyScope, KeySequence,
    MAX_MACRO_DEPTH, MAX_MACRO_STEPS, ModalEngine, ModalError, Mode, ScopeContext,
};

use super::harness::{TempOracleDir, assert_matches_oracle, oracle_enabled, run_nvim, run_ruvi};

fn press(engine: &mut ModalEngine, editor: &mut EditorState, notation: &str) {
    let seq = KeySequence::parse(notation).unwrap();
    for &kp in seq.as_slice() {
        let mut ctx = ScopeContext::new(editor.active_buffer_id());
        if let Some(ft) = editor.active_buffer().filetype() {
            ctx = ctx.with_filetype(ft);
        }
        for a in engine.handle_key(kp, &ctx) {
            let _ = engine.execute_action(a, editor);
        }
    }
}

#[test]
#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
fn oracle_operators_counts_and_word_rules() {
    assert_matches_oracle("dw_basic", "foo bar baz", "dw", "bar baz", 0, 0, "NORMAL");
    assert_matches_oracle(
        "2dw",
        "one two three four",
        "2dw",
        "three four",
        0,
        0,
        "NORMAL",
    );
    assert_matches_oracle(
        "d2w",
        "one two three four",
        "d2w",
        "three four",
        0,
        0,
        "NORMAL",
    );
    assert_matches_oracle("2d2w", "a b c d e", "2d2w", "e", 0, 0, "NORMAL");
    assert_matches_oracle(
        "dw_trailing_ws_eol",
        "foo   \nbar",
        "dw",
        "\nbar",
        0,
        0,
        "NORMAL",
    );
    assert_matches_oracle("cw_non_ws", "foo bar", "cwX<Esc>", "X bar", 0, 0, "NORMAL");
    assert_matches_oracle(
        "cW_punct",
        "foo.bar baz",
        "cW!<Esc>",
        "! baz",
        0,
        0,
        "NORMAL",
    );
    assert_matches_oracle(
        "cw_punct",
        "foo.bar baz",
        "cw!<Esc>",
        "!.bar baz",
        0,
        0,
        "NORMAL",
    );
    assert_matches_oracle(
        "dd_mid",
        "one\ntwo\nthree",
        "jdd",
        "one\nthree",
        1,
        0,
        "NORMAL",
    );
    assert_matches_oracle(
        "2dd",
        "one\ntwo\nthree\nfour",
        "2dd",
        "three\nfour",
        0,
        0,
        "NORMAL",
    );
    assert_matches_oracle("dd_last_line", "one\ntwo", "jdd", "one", 0, 0, "NORMAL");
    assert_matches_oracle(
        "cc_indent",
        "  hello\nworld",
        "ccbye<Esc>",
        "  bye\nworld",
        0,
        4,
        "NORMAL",
    );
    assert_matches_oracle("D_shorthand", "abcdef", "2lD", "ab", 0, 1, "NORMAL");
    assert_matches_oracle(
        "C_shorthand",
        "abcdef",
        "2lCXY<Esc>",
        "abXY",
        0,
        3,
        "NORMAL",
    );
    assert_matches_oracle(
        "Y_neovim_default_y_dollar",
        "abcdef",
        "2lY$p",
        "abcdefcdef",
        0,
        9,
        "NORMAL",
    );
    assert_matches_oracle(
        "S_shorthand",
        "  abc\ndef",
        "Sxy<Esc>",
        "  xy\ndef",
        0,
        3,
        "NORMAL",
    );
    assert_matches_oracle(
        "s_shorthand",
        "abcdef",
        "l2sXYZ<Esc>",
        "aXYZdef",
        0,
        3,
        "NORMAL",
    );
    assert_matches_oracle("X_shorthand", "abcdef", "3l2X", "adef", 0, 1, "NORMAL");
    assert_matches_oracle("r_replace", "abcdef", "2l3rZ", "abZZZf", 0, 4, "NORMAL");
    assert_matches_oracle(
        "J_join",
        "abc\n   def\nghi",
        "J",
        "abc def\nghi",
        0,
        3,
        "NORMAL",
    );
    assert_matches_oracle("gJ_join", "abc\n   def", "gJ", "abc   def", 0, 3, "NORMAL");
    assert_matches_oracle("tilde_case", "aBcDe", "3~", "AbCDe", 0, 3, "NORMAL");
    assert_matches_oracle(
        "indent_dedent",
        "abc\ndef",
        ">><lt><lt>0",
        "abc\ndef",
        0,
        0,
        "NORMAL",
    );
}

#[test]
fn oracle_find_char_paragraphs_sentences_brackets_and_text_objects() {
    assert_matches_oracle("f_and_semi", "axbxcxd", "fx;rZ", "axbZcxd", 0, 3, "NORMAL");
    assert_matches_oracle("t_and_semi", "axbxc", "tx;rZ", "axZxc", 0, 2, "NORMAL");
    assert_matches_oracle("F_and_comma", "axbxc", "$Fb,rZ", "axZxc", 0, 2, "NORMAL");
    assert_matches_oracle("dFb", "abcdef", "$dFb", "af", 0, 1, "NORMAL");
    assert_matches_oracle("dTb", "abcdef", "$dTb", "abf", 0, 2, "NORMAL");
    assert_matches_oracle("dfc", "abcdef", "dfc", "def", 0, 0, "NORMAL");
    assert_matches_oracle("dtc", "abcdef", "dtc", "cdef", 0, 0, "NORMAL");

    assert_matches_oracle(
        "para_fwd",
        "a\nb\n\nc\nd",
        "}",
        "a\nb\n\nc\nd",
        2,
        0,
        "NORMAL",
    );
    assert_matches_oracle(
        "para_skip_ws",
        "a\n   \nb",
        "}",
        "a\n   \nb",
        2,
        0,
        "NORMAL",
    );
    assert_matches_oracle(
        "para_d_brace",
        "a\nb\n\nc\nd",
        "d}",
        "\nc\nd",
        0,
        0,
        "NORMAL",
    );
    assert_matches_oracle(
        "match_bracket",
        "ab(cd(e)f)g",
        "2l%",
        "ab(cd(e)f)g",
        0,
        9,
        "NORMAL",
    );
    assert_matches_oracle("visual_pct_del", "ab(cd)ef", "v%d", "ef", 0, 0, "NORMAL");

    // Text objects
    assert_matches_oracle("diw", "foo bar baz", "4ldiw", "foo  baz", 0, 4, "NORMAL");
    assert_matches_oracle("daw", "foo bar baz", "4ldaw", "foo baz", 0, 4, "NORMAL");
    assert_matches_oracle("diW", "foo.bar baz", "diW", " baz", 0, 0, "NORMAL");
    assert_matches_oracle("daW", "foo.bar baz", "daW", "baz", 0, 0, "NORMAL");
    assert_matches_oracle("dip", "a\nb\n\nc\nd", "dip", "\nc\nd", 0, 0, "NORMAL");
    assert_matches_oracle("dap", "a\nb\n\nc\nd", "dap", "c\nd", 0, 0, "NORMAL");
    assert_matches_oracle(
        "dis",
        "Hello world. Next one.",
        "dis",
        " Next one.",
        0,
        0,
        "NORMAL",
    );
    assert_matches_oracle(
        "das",
        "Hello world. Next one.",
        "das",
        "Next one.",
        0,
        0,
        "NORMAL",
    );
    assert_matches_oracle("dib", "fn(a, b)", "3ldib", "fn()", 0, 3, "NORMAL");
    assert_matches_oracle("dab", "fn(a, b)", "3ldab", "fn", 0, 1, "NORMAL");
    assert_matches_oracle("diB", "{ x + y }", "2ldiB", "{}", 0, 1, "NORMAL");
    assert_matches_oracle("di_angle", "<T, U>", "ldi<lt>", "<>", 0, 1, "NORMAL");
    assert_matches_oracle("di_bracket", "[1, 2]", "ldi[", "[]", 0, 1, "NORMAL");
    assert_matches_oracle(
        "di_dquote",
        "say \"hello\" now",
        "di\"",
        "say \"\" now",
        0,
        5,
        "NORMAL",
    );
    assert_matches_oracle("da_squote", "x='abc' y", "4lda'", "x=y", 0, 2, "NORMAL");
    assert_matches_oracle(
        "di_backtick",
        "use `code`",
        "5ldi`",
        "use ``",
        0,
        5,
        "NORMAL",
    );
}

#[test]
fn oracle_visual_char_line_block_and_dot_repeat_and_undo() {
    assert_matches_oracle("v_o_swap", "abcdef", "2lv2lolx", "abcf", 0, 3, "NORMAL");
    assert_matches_oracle(
        "V_d",
        "one\ntwo\nthree",
        "jVd",
        "one\nthree",
        1,
        0,
        "NORMAL",
    );
    assert_matches_oracle(
        "gv_reselect",
        "abcdef",
        "lv2l<Esc>gvd",
        "aef",
        0,
        1,
        "NORMAL",
    );

    // Block Visual (`<C-v>`): O horizontal swap, r, I, A, $, p/P, single undo
    assert_matches_oracle(
        "block_O_r",
        "abc\ndef",
        "<C-v>jlO$rX",
        "aXX\ndXX",
        0,
        1,
        "NORMAL",
    );
    assert_matches_oracle(
        "block_I",
        "abcde\nfgh",
        "<C-v>j2lI!<Esc>",
        "!abcde\n!fgh",
        0,
        0,
        "NORMAL",
    );
    assert_matches_oracle(
        "block_A_eol",
        "ab\ncdef",
        "<C-v>j$A!<Esc>",
        "ab!\ncdef!",
        0,
        0,
        "NORMAL",
    );
    assert_matches_oracle(
        "block_A_pad",
        "ab\ncdef",
        "l<C-v>j2lA!<Esc>",
        "ab  !\ncdef!",
        0,
        1,
        "NORMAL",
    );
    assert_matches_oracle(
        "block_p_pad",
        "abc\nxy",
        "<C-v>jlyggj$p",
        "abc\nxyab\n  xy",
        1,
        2,
        "NORMAL",
    );
    assert_matches_oracle(
        "block_I_single_undo",
        "abc\ndef\nghi",
        "<C-v>2jI><Esc>u",
        "abc\ndef\nghi",
        0,
        0,
        "NORMAL",
    );

    // Undo after A...<Esc> returns the cursor to where "A" was typed (Neovim 0.13)
    assert_matches_oracle("A_undo_clamp", "abc", "Adef<Esc>u", "abc", 0, 0, "NORMAL");

    // Dot-repeat across operators, insert sessions, and Visual block
    assert_matches_oracle("dot_dw", "one two three", "dw.", "three", 0, 0, "NORMAL");
    assert_matches_oracle("dot_insert", "a\nb", "A!<Esc>j.", "a!\nb!", 1, 1, "NORMAL");
    assert_matches_oracle("dot_override_count", "abcdef", "x2.", "def", 0, 0, "NORMAL");
    assert_matches_oracle(
        "dot_cw",
        "foo bar baz",
        "cwX<Esc>w.",
        "X X baz",
        0,
        2,
        "NORMAL",
    );
}

#[test]
fn literal_arg_substates_strictly_bypass_keymap_registry() {
    let mut engine = ModalEngine::new();
    let mut editor = EditorState::new();
    editor.open_text("hello world \"hi\" 'ok'", None);
    // `<leader>` (`<Space>`) is already bound via `<leader>uw` in Global(Normal)!
    // Bind `"` in Normal as well to confirm `"` inside `f"` / `r"` / `di"` bypasses registry.
    engine
        .registry_mut()
        .bind_notation(
            KeyScope::Global(Mode::Normal),
            "\"x",
            Action::ToggleWrap,
            "shadow quote",
        )
        .unwrap();

    // `f<Space>` must find the space in "hello world", NOT wait for `<leader>uw`!
    press(&mut engine, &mut editor, "f ");
    assert_eq!(editor.cursor_row_byte_col(), (BufferRow(0), 5));
    assert!(engine.pending_keys().is_empty());

    // `f"` finds '"' literally
    press(&mut engine, &mut editor, "f\"");
    assert_eq!(editor.cursor_row_byte_col(), (BufferRow(0), 12));

    // `di"` deletes inside quotes even though `"` has a registry binding
    press(&mut engine, &mut editor, "di\"");
    assert_eq!(
        editor.active_buffer().rope().to_string(),
        "hello world \"\" 'ok'"
    );

    // `r<Space>` replaces with literal space
    press(&mut engine, &mut editor, "0r ");
    assert_eq!(
        editor.active_buffer().rope().to_string(),
        " ello world \"\" 'ok'"
    );

    // `<Esc>` cancels `vf<Esc>` cleanly back to Normal
    press(&mut engine, &mut editor, "vf<Esc>");
    assert_eq!(engine.mode(), Mode::Normal);
    assert!(engine.visual_selection_snapshot(&editor).is_none());

    // `<C-c>` cancels `d' <C-c>` cleanly back to Normal
    press(&mut engine, &mut editor, "d'<C-c>");
    assert_eq!(engine.mode(), Mode::Normal);
    assert_eq!(
        editor.active_buffer().rope().to_string(),
        " ello world \"\" 'ok'"
    );
}

#[test]
fn display_line_motions_gj_gk_g0_gcaret_gdollar_use_display_map_and_visual_curswant() {
    let mut engine = ModalEngine::new();
    let mut editor = EditorState::new();
    // 10-char text viewport with wrap=true, breakindent=true:
    // "    abcdefghijklm\nnext"
    // vrow 0: "    abcdef" (cols 0..10)
    // vrow 1: breakindent(4) + "ghijklm" (cols 4..11 -> wraps at 10: "ghijkl" then "m")
    editor.open_text("    abcdefghij\nnext", None);
    let opts = WindowOptions {
        wrap: true,
        breakindent: true,
        number: false,
        signcolumn: false,
        ..WindowOptions::default()
    };
    editor.set_window_options(opts);
    editor.set_viewport(10, 10);

    // Move to col 6 ('c' on vrow 0)
    press(&mut engine, &mut editor, "6l");
    assert_eq!(editor.cursor_row_byte_col(), (BufferRow(0), 6));

    // `gj` moves down to visual row 1 at DisplayCol 6 (4 breakindent + 2 chars = 'i' at byte 12)
    press(&mut engine, &mut editor, "gj");
    assert_eq!(editor.cursor_row_byte_col(), (BufferRow(0), 12));

    // `g0` moves to start of visual row 1 (byte 10 'g')
    press(&mut engine, &mut editor, "g0");
    assert_eq!(editor.cursor_row_byte_col(), (BufferRow(0), 10));

    // `g$` moves to end of visual row 1 (byte 13 'j')
    press(&mut engine, &mut editor, "g$");
    assert_eq!(editor.cursor_row_byte_col(), (BufferRow(0), 13));

    // `gk` moves back up to visual row 0 at end (`visual_curswant == MAX` -> byte 9 'f')
    press(&mut engine, &mut editor, "gk");
    assert_eq!(editor.cursor_row_byte_col(), (BufferRow(0), 9));
}

#[test]
fn registers_append_special_and_marks_work_end_to_end() {
    let dir = TempOracleDir::new("modal_regs_marks");
    let f1 = dir.path().join("f1.txt");
    let f2 = dir.path().join("f2.txt");
    std::fs::write(&f1, "alpha\nbeta\ngamma").unwrap();
    std::fs::write(&f2, "one\ntwo").unwrap();

    let mut engine = ModalEngine::new();
    let mut editor = EditorState::new();
    let _ = editor.open_file(&f1).map(|id| editor.pin(id));

    // `"ayy` + `j"Ayy` appends linewise to `"a` and updates `""`
    press(&mut engine, &mut editor, "\"ayyj\"Ayy");
    let reg_a = editor.registers().get(RegisterName::Named('a')).unwrap();
    assert_eq!(reg_a.kind, RegisterKind::Linewise);
    assert_eq!(reg_a.text, "alpha\nbeta\n");
    assert_eq!(
        editor.registers().get(RegisterName::Unnamed).unwrap().text,
        "alpha\nbeta\n"
    );

    // Local mark `'a` and global mark `'A`
    press(&mut engine, &mut editor, "gg2jma");
    press(&mut engine, &mut editor, "ggmA");
    editor.open_file(&f2).unwrap();

    // `"%p` pastes current file path, `"#p` pastes alternate file path
    press(&mut engine, &mut editor, "G\"%p");
    assert!(
        editor
            .active_buffer()
            .rope()
            .to_string()
            .contains(&f2.display().to_string())
    );
    press(&mut engine, &mut editor, "G\"#p");
    assert!(
        editor
            .active_buffer()
            .rope()
            .to_string()
            .contains(&f1.display().to_string())
    );

    // `".p` pastes last inserted text, `":p` pastes last Ex command
    press(&mut engine, &mut editor, "oXYZ<Esc>0\".p");
    assert!(editor.active_buffer().rope().to_string().contains("XXYZ"));
    press(&mut engine, &mut editor, ":noh<CR>G\":p");
    assert!(editor.active_buffer().rope().to_string().contains("noh"));

    // Jump to global mark `'A` switches back to f1
    press(&mut engine, &mut editor, "'A");
    assert_eq!(editor.active_buffer().path(), Some(&f1));
    assert_eq!(editor.cursor_row_byte_col(), (BufferRow(0), 0));
    press(&mut engine, &mut editor, "'a");
    assert_eq!(editor.cursor_row_byte_col(), (BufferRow(2), 0));
}

#[test]
#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
fn macros_record_replay_literal_q_guards_and_error_propagation() {
    // 1. `qa` + `dfq` + `q` does NOT stop recording on literal `q` inside `dfq`!
    let (snap_lit, _, _) = run_ruvi("axqbyq", "qadfq0q@a");
    assert_eq!(snap_lit.text, "");
    let (snap_lit2, _, _) = run_ruvi("axqbyq", "qadfq$q@a");
    assert_eq!(snap_lit2.text, "byq");

    // 2. Oracle parity on `qa...q`, `qA...q`, `2@a`, `@@`
    assert_matches_oracle(
        "macro_append_and_replay",
        "one\ntwo\nthree",
        "qaI- <Esc>qjqAjqggj@a@@",
        "- one\n- two\n- three",
        2,
        1,
        "NORMAL",
    );

    if oracle_enabled() {
        let nvim = run_nvim("axqbyq", "qadfq0q@a");
        assert_eq!(nvim.text, "");
        let nvim2 = run_nvim("axqbyq", "qadfq$q@a");
        assert_eq!(nvim2.text, "byq");
    }

    // 3. Recursion depth guard (`MAX_MACRO_DEPTH = 64`)
    let mut engine = ModalEngine::new();
    let mut editor = EditorState::new();
    editor.open_text("hello", None);
    press(&mut engine, &mut editor, "qa@aq");
    let actions = engine.handle_key(
        KeyPress::char('@'),
        &ScopeContext::new(editor.active_buffer_id()),
    );
    assert_eq!(actions, [] as [_; 0]);
    let actions = engine.handle_key(
        KeyPress::char('a'),
        &ScopeContext::new(editor.active_buffer_id()),
    );
    let err = engine
        .execute_action(actions[0].clone(), &mut editor)
        .unwrap_err();
    assert!(matches!(err, ModalError::MacroLimitExceeded));
    assert_eq!(MAX_MACRO_DEPTH, 64);
    assert_eq!(MAX_MACRO_STEPS, 100_000);

    // 4. Step cap (`MAX_MACRO_STEPS`) guard on huge count loop
    let mut eng2 = ModalEngine::new();
    let mut ed2 = EditorState::new();
    ed2.open_text("abc", None);
    press(&mut eng2, &mut ed2, "qalhq");
    let err = eng2
        .execute_action(
            Action::PlayMacro {
                reg: Some('a'),
                count: 60_000,
            },
            &mut ed2,
        )
        .unwrap_err();
    assert!(matches!(err, ModalError::MacroLimitExceeded));

    // 5. Macro abort & propagation on Err (e.g. `:q` on dirty buffer) and Quit (`:q!`)
    let mut eng3 = ModalEngine::new();
    let mut ed3 = EditorState::new();
    ed3.open_text("abc", None);
    press(&mut eng3, &mut ed3, "qa:q!<CR>q");
    let out = eng3
        .execute_action(
            Action::PlayMacro {
                reg: Some('a'),
                count: 5,
            },
            &mut ed3,
        )
        .unwrap();
    assert_eq!(out, DispatchOutcome::Quit);

    // 6. Macro rebuilds `ScopeContext` before every replayed key (buffer switch mid-macro!)
    let dir = TempOracleDir::new("macro_scope");
    let f1 = dir.path().join("a.txt");
    let f2 = dir.path().join("b.rs");
    std::fs::write(&f1, "aaa").unwrap();
    std::fs::write(&f2, "bbb").unwrap();

    let mut eng4 = ModalEngine::new();
    let mut ed4 = EditorState::new();
    let b1 = ed4.open_file(&f1).unwrap();
    let b2 = ed4.open_file(&f2).unwrap();
    ed4.buffer_mut(b2)
        .unwrap()
        .set_filetype(Some("rust".into()));
    ed4.switch_buffer(b1);

    // Bind `X` in `ModeFiletype(rust)` to insert '!' instead of deleting backward
    eng4.registry_mut()
        .bind_notation(
            KeyScope::ModeFiletype {
                mode: Mode::Normal,
                filetype: "rust".into(),
            },
            "X",
            Action::EnterInsert(ruvi_modal::InsertPos::LineEnd),
            "rust X",
        )
        .unwrap();
    // Macro `a`: `:e <f2><CR>X!` -> switches to b2 (`filetype = rust`), then presses `X`,
    // which MUST resolve under b2's fresh `ScopeContext` (`rust`)!
    let macro_str = format!(":e {}<CR>X!<Esc>", f2.display());
    let seq = KeySequence::parse(&macro_str).unwrap();
    ed4.registers_mut().set(
        RegisterName::Named('a'),
        ruvi_core::registers::RegisterEntry {
            text: seq.to_notation(),
            kind: RegisterKind::Charwise,
            block_width: None,
        },
    );
    let out = eng4
        .execute_action(
            Action::PlayMacro {
                reg: Some('a'),
                count: 1,
            },
            &mut ed4,
        )
        .unwrap();
    assert_eq!(out, DispatchOutcome::Continue);
    assert_eq!(ed4.active_buffer().rope().to_string(), "bbb!");
    assert_eq!(KeyCode::Char('a'), KeyCode::Char('a'));
    let _ = KeyModifiers::NONE;
}
