use ruvi_core::coords::BufferRow;
use ruvi_core::editor::{EditorState, QfWindowKind};
use ruvi_core::layout::Rect;
use ruvi_core::quickfix::{DiagSeverity, QuickfixEntry};
use ruvi_modal::{
    Action, Direction, DispatchOutcome, KeySequence, ModalEngine, ModalError, Mode, ScopeContext,
};
use std::fmt::Write as _;

use super::harness::TempOracleDir;

fn press(
    engine: &mut ModalEngine,
    editor: &mut EditorState,
    notation: &str,
) -> Vec<Result<DispatchOutcome, ModalError>> {
    let seq = KeySequence::parse(notation).unwrap();
    let mut outcomes = Vec::new();
    for &kp in seq.as_slice() {
        let mut ctx = ScopeContext::new(editor.active_buffer_id());
        if let Some(ft) = editor.active_buffer().filetype() {
            ctx = ctx.with_filetype(ft);
        }
        for a in engine.handle_key(kp, &ctx) {
            outcomes.push(engine.execute_action(a, editor));
        }
    }
    outcomes
}

#[test]
fn splits_tabs_ctrl_arrows_and_visual_exit_on_focus_change() {
    let mut engine = ModalEngine::new();
    let mut editor = EditorState::new();
    editor.open_text("line1\nline2\nline3", None);
    editor.set_last_layout_area(Rect {
        row: 0,
        col: 0,
        width: 80,
        height: 23,
    });

    // `<C-w>v` vertical split, `<C-w>s` horizontal split
    let w1 = editor.active_window_id();
    press(&mut engine, &mut editor, "<C-w>v");
    let w2 = editor.active_window_id();
    assert_ne!(w1, w2);
    assert_eq!(editor.active_tab_window_count(), 2);

    // Visual mode exits automatically on `<C-Left>` and moves focus to w1!
    press(&mut engine, &mut editor, "vl");
    assert_eq!(engine.mode(), Mode::Visual(ruvi_modal::VisualKind::Char));
    assert!(engine.visual_selection_snapshot(&editor).is_some());

    let res = press(&mut engine, &mut editor, "<C-Left>");
    assert_eq!(
        res.last().unwrap().as_ref().unwrap(),
        &DispatchOutcome::FocusWindow(Direction::Left)
    );
    assert_eq!(editor.active_window_id(), w1);
    assert_eq!(engine.mode(), Mode::Normal);
    assert!(engine.visual_selection_snapshot(&editor).is_none());

    // `<C-w>l`, `<C-w>w`, `<C-w>W`, `<C-w>=`, `<C-w><`, `<C-w>>`, `<C-w>+`, `<C-w>-`
    press(&mut engine, &mut editor, "<C-w>l");
    assert_eq!(editor.active_window_id(), w2);
    press(&mut engine, &mut editor, "<C-w>s");
    assert_eq!(editor.active_tab_window_count(), 3);
    press(&mut engine, &mut editor, "<C-w>k");
    assert_eq!(editor.active_window_id(), w2);
    press(&mut engine, &mut editor, "<C-w>w");
    assert_ne!(editor.active_window_id(), w2);
    press(&mut engine, &mut editor, "<C-w>W");
    assert_eq!(editor.active_window_id(), w2);
    press(
        &mut engine,
        &mut editor,
        "<C-w>><C-w>+<C-w>=<C-w><lt><C-w>-",
    );

    // `:tabnew`, `gt`, `gT`, Visual exits on `gt`
    press(&mut engine, &mut editor, ":tabnew<CR>");
    assert_eq!(editor.tab_count(), 2);
    press(&mut engine, &mut editor, "v");
    assert!(engine.mode().is_visual());
    press(&mut engine, &mut editor, "gt");
    assert_eq!(engine.mode(), Mode::Normal);
    press(&mut engine, &mut editor, "gT");
    assert_eq!(editor.tab_count(), 2);

    // `:q` on multi-tab closes tab without quitting editor
    let q_res = press(&mut engine, &mut editor, ":q<CR>");
    assert_eq!(
        q_res.last().unwrap().as_ref().unwrap(),
        &DispatchOutcome::Continue
    );
    assert_eq!(editor.tab_count(), 1);

    // `<C-w>o` closes all other splits; then `:q` on last window of last tab returns Quit (or E37 if dirty)
    press(&mut engine, &mut editor, "<C-w>o");
    assert_eq!(editor.active_tab_window_count(), 1);
    let close_err = engine
        .execute_action(Action::CloseWindow, &mut editor)
        .unwrap_err();
    assert!(matches!(close_err, ModalError::CannotCloseLastWindow));

    let final_q = press(&mut engine, &mut editor, ":q<CR>");
    assert_eq!(
        final_q.last().unwrap().as_ref().unwrap(),
        &DispatchOutcome::Quit
    );
}

#[test]
fn quickfix_and_location_list_qf_cr_contract() {
    let dir = TempOracleDir::new("modal_qf");
    let fa = dir.path().join("a.rs");
    let fb = dir.path().join("b.rs");
    std::fs::write(&fa, "fn a0() {}\nfn a1() {}\nfn a2() {}\n").unwrap();
    std::fs::write(&fb, "fn b0() {}\nfn b1() {}\n").unwrap();

    let mut engine = ModalEngine::new();
    let mut editor = EditorState::new();
    let bid_a = editor.open_file(&fa).unwrap();
    let origin_win = editor.active_window_id();

    editor.quickfix_mut().set_entries(vec![
        QuickfixEntry {
            path: fa.clone(),
            buffer_id: Some(bid_a),
            row: BufferRow(1),
            col: 3,
            text: "first err".to_owned(),
            severity: DiagSeverity::Error,
            code: None,
        },
        QuickfixEntry {
            path: fb.clone(),
            buffer_id: None,
            row: BufferRow(1),
            col: 4,
            text: "second err".to_owned(),
            severity: DiagSeverity::Warning,
            code: None,
        },
    ]);

    // `:copen` opens qf split with `filetype = "qf"`
    press(&mut engine, &mut editor, ":copen<CR>");
    let qf_win = editor.active_window_id();
    assert_ne!(qf_win, origin_win);
    assert_eq!(editor.active_buffer().filetype(), Some("qf"));
    assert_eq!(editor.active_window().qf_kind, Some(QfWindowKind::Quickfix));
    assert_eq!(editor.active_window().qf_origin_window, Some(origin_win));

    // Move down to 2nd entry and press `<CR>` -> opens the file in its own tab
    // (decision 0048), leaving the `"qf"` split intact.
    press(&mut engine, &mut editor, "j<CR>");
    assert_eq!(editor.tab_count(), 2);
    assert_eq!(editor.active_buffer().path(), Some(&fb));
    assert_eq!(editor.cursor_row_byte_col(), (BufferRow(1), 4));
    assert!(editor.window(qf_win).is_some());

    // `:cfirst`, `:cnext`, `:cprev`, `:clast`, `:cclose`
    press(&mut engine, &mut editor, ":cfirst<CR>");
    assert_eq!(editor.active_buffer().path(), Some(&fa));
    press(&mut engine, &mut editor, ":cnext<CR>");
    assert_eq!(editor.active_buffer().path(), Some(&fb));
    press(&mut engine, &mut editor, ":cprev<CR>");
    assert_eq!(editor.active_buffer().path(), Some(&fa));
    press(&mut engine, &mut editor, ":clast<CR>");
    assert_eq!(editor.active_buffer().path(), Some(&fb));
    press(&mut engine, &mut editor, ":cclose<CR>");
    assert!(editor.window(qf_win).is_none());
    assert_eq!(editor.active_buffer().path(), Some(&fb));
    press(&mut engine, &mut editor, ":e ");
    press(&mut engine, &mut editor, &format!("{}<CR>", fa.display()));
    assert_eq!(editor.active_window_id(), origin_win);

    // Location list `:lopen`, `<CR>`, `:lclose`
    editor.active_loclist_mut().set_entries(vec![QuickfixEntry {
        path: fa.clone(),
        buffer_id: Some(bid_a),
        row: BufferRow(2),
        col: 3,
        text: "loc err".to_owned(),
        severity: DiagSeverity::Info,
        code: None,
    }]);
    press(&mut engine, &mut editor, ":lopen<CR>");
    assert_eq!(editor.active_tab_window_count(), 2);
    press(&mut engine, &mut editor, "<CR>");
    assert_eq!(editor.active_window_id(), origin_win);
    assert_eq!(editor.active_buffer().path(), Some(&fa));
    assert_eq!(editor.cursor_row_byte_col(), (BufferRow(2), 3));
    press(&mut engine, &mut editor, ":lclose<CR>");
    assert_eq!(editor.active_tab_window_count(), 1);
}

#[test]
fn diff_commands_hunk_jumps_scrollbind_jumplist_and_changelist() {
    let dir = TempOracleDir::new("modal_diff_jl");
    let f_left = dir.path().join("left.txt");
    let f_right = dir.path().join("right.txt");
    let mut left_body = String::new();
    let mut right_body = String::new();
    for i in 0..30 {
        writeln!(left_body, "line {i:02}").unwrap();
        if i == 5 {
            right_body.push_str("line 05 MODIFIED\n");
        } else if i == 20 {
            right_body.push_str("line 20 MODIFIED\n");
        } else {
            writeln!(right_body, "line {i:02}").unwrap();
        }
    }
    std::fs::write(&f_left, left_body).unwrap();
    std::fs::write(&f_right, right_body).unwrap();

    let mut engine = ModalEngine::new();
    let mut editor = EditorState::new();
    editor.open_file(&f_left).unwrap();

    // `:diffsplit` opens vertical diff pair + scrollbind
    let cmd = format!(":diffsplit {}<CR>", f_right.display());
    press(&mut engine, &mut editor, &cmd);
    assert_eq!(editor.active_tab_window_count(), 2);
    assert!(editor.active_window().diff_mode);
    assert!(editor.active_window().scrollbind);

    // `]c` jumps to hunk at row 5, then row 20; `[c` jumps back to row 5
    press(&mut engine, &mut editor, "]c");
    assert_eq!(editor.cursor_row_byte_col().0, BufferRow(5));
    press(&mut engine, &mut editor, "]c");
    assert_eq!(editor.cursor_row_byte_col().0, BufferRow(20));
    press(&mut engine, &mut editor, "[c");
    assert_eq!(editor.cursor_row_byte_col().0, BufferRow(5));

    // `:diffoff!` disables diff and scrollbind across the tab
    press(&mut engine, &mut editor, ":diffoff!<CR>");
    assert!(!editor.active_window().diff_mode);
    assert!(!editor.active_window().scrollbind);

    // `:set scrollbind` / `:set noscrollbind`
    press(&mut engine, &mut editor, ":set scrollbind<CR>");
    assert!(editor.active_window().scrollbind);
    press(&mut engine, &mut editor, ":set noscb<CR>");
    assert!(!editor.active_window().scrollbind);

    // Jump list (`<C-o>` / `<C-i>`) and Change list (`g;` / `g,`)
    press(&mut engine, &mut editor, "gg15G25G");
    press(&mut engine, &mut editor, "<C-o>");
    assert_eq!(editor.cursor_row_byte_col().0, BufferRow(14));
    press(&mut engine, &mut editor, "<C-o>");
    assert_eq!(editor.cursor_row_byte_col().0, BufferRow(0));
    press(&mut engine, &mut editor, "<C-i>");
    assert_eq!(editor.cursor_row_byte_col().0, BufferRow(14));

    press(&mut engine, &mut editor, "ggA!<Esc>10GA?<Esc>");
    assert_eq!(editor.cursor_row_byte_col().0, BufferRow(9));
    press(&mut engine, &mut editor, "g;");
    assert_eq!(editor.cursor_row_byte_col().0, BufferRow(9));
    press(&mut engine, &mut editor, "g;");
    assert_eq!(editor.cursor_row_byte_col().0, BufferRow(0));
    press(&mut engine, &mut editor, "g,");
    assert_eq!(editor.cursor_row_byte_col().0, BufferRow(9));
}
