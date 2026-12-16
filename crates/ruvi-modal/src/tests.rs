use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use ruvi_core::coords::BufferRow;

use super::*;

struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(1);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("ruvi_modal_test_{}_{}", std::process::id(), n));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn ctx() -> ScopeContext {
    ScopeContext::new(BufferId(1))
}

fn editor_with(text: &str) -> EditorState {
    let mut ed = EditorState::new();
    ed.open_text(text, None);
    ed
}

fn press_seq(engine: &mut ModalEngine, editor: &mut EditorState, notation: &str) {
    let seq = KeySequence::parse(notation).unwrap();
    let c = ctx();
    for &kp in seq.as_slice() {
        let actions = engine.handle_key(kp, &c);
        for a in actions {
            let _ = engine.execute_action(a, editor);
        }
    }
}

#[test]
fn default_bindings_and_layered_scope_precedence() {
    let mut engine = ModalEngine::new();
    let mut editor = editor_with("hello");
    let base_ctx = ScopeContext::new(BufferId(1)).with_filetype("rust");

    let actions = press_notation_collect(&mut engine, "<leader>uw", &base_ctx);
    assert_eq!(actions, vec![Action::ToggleWrap]);
    for (keys, action) in [
        ("<leader>z", Action::FoldToggle(1)),
        ("<leader>Z", Action::FoldCloseAll),
        ("<leader>O", Action::FoldOpenAll),
    ] {
        assert_eq!(
            press_notation_collect(&mut engine, keys, &base_ctx),
            vec![action]
        );
    }
    assert!(engine.pending_timeout().is_none());

    assert_eq!(
        press_notation_collect(&mut engine, "<C-Left>", &base_ctx),
        vec![Action::FocusWindow(Direction::Left)]
    );
    assert_eq!(
        press_notation_collect(&mut engine, "<C-Down>", &base_ctx),
        vec![Action::FocusWindow(Direction::Down)]
    );
    assert_eq!(
        press_notation_collect(&mut engine, "<C-Up>", &base_ctx),
        vec![Action::FocusWindow(Direction::Up)]
    );
    assert_eq!(
        press_notation_collect(&mut engine, "<C-Right>", &base_ctx),
        vec![Action::FocusWindow(Direction::Right)]
    );
    assert_eq!(
        press_notation_collect(&mut engine, "<C-z>", &base_ctx),
        vec![Action::Suspend]
    );
    assert_eq!(
        press_notation_collect(&mut engine, "<Esc>", &base_ctx),
        vec![Action::ClearSearchHighlight]
    );

    let ft_action = Action::Custom(CommandId::new("ft"));
    let buf_action = Action::Custom(CommandId::new("buf"));
    let pop_action = Action::Custom(CommandId::new("pop"));

    engine
        .registry_mut()
        .bind_notation(
            KeyScope::ModeFiletype {
                mode: Mode::Normal,
                filetype: "rust".into(),
            },
            "<leader>k",
            ft_action.clone(),
            "filetype",
        )
        .unwrap();
    assert_eq!(
        press_notation_collect(&mut engine, "<leader>k", &base_ctx),
        vec![ft_action]
    );

    engine
        .registry_mut()
        .bind_notation(
            KeyScope::Buffer(BufferId(1)),
            "<leader>k",
            buf_action.clone(),
            "buffer",
        )
        .unwrap();
    assert_eq!(
        press_notation_collect(&mut engine, "<leader>k", &base_ctx),
        vec![buf_action]
    );

    let pop_ctx = base_ctx.with_popup(ruvi_core::editor::FloatId(9));
    engine
        .registry_mut()
        .bind_notation(
            KeyScope::Popup(ruvi_core::editor::FloatId(9)),
            "<leader>k",
            pop_action.clone(),
            "popup",
        )
        .unwrap();
    assert_eq!(
        press_notation_collect(&mut engine, "<leader>k", &pop_ctx),
        vec![pop_action]
    );

    let out = engine
        .execute_action(Action::ToggleWrap, &mut editor)
        .unwrap();
    assert_eq!(out, DispatchOutcome::ToggleWrap(false));
    assert!(!editor.active_window().options.wrap);
}

fn press_notation_collect(
    engine: &mut ModalEngine,
    notation: &str,
    ctx: &ScopeContext,
) -> Vec<Action> {
    let seq = KeySequence::parse(notation).unwrap();
    let mut out = Vec::new();
    for &kp in seq.as_slice() {
        out.extend(engine.handle_key(kp, ctx));
    }
    out
}

#[test]
fn timeout_disarms_when_idle_and_flushes_exact_prefix() {
    let mut engine = ModalEngine::new();
    let c = ctx();
    assert!(engine.pending_timeout().is_none());

    engine
        .registry_mut()
        .bind_notation(
            KeyScope::Global(Mode::Normal),
            "za",
            Action::Custom(CommandId::new("short")),
            "short",
        )
        .unwrap();
    engine
        .registry_mut()
        .bind_notation(
            KeyScope::Global(Mode::Normal),
            "zab",
            Action::Custom(CommandId::new("long")),
            "long",
        )
        .unwrap();

    assert_eq!(engine.handle_key(KeyPress::char('z'), &c), [] as [_; 0]);
    assert!(engine.pending_timeout().is_some());
    assert_eq!(engine.handle_key(KeyPress::char('a'), &c), [] as [_; 0]);
    assert!(engine.pending_timeout().is_some());

    let flushed = engine.on_timeout();
    assert_eq!(flushed, vec![Action::Custom(CommandId::new("short"))]);
    assert!(engine.pending_timeout().is_none());

    assert_eq!(engine.handle_key(KeyPress::char('z'), &c), [] as [_; 0]);
    assert_eq!(engine.handle_key(KeyPress::char('a'), &c), [] as [_; 0]);
    let actions = engine.handle_key(KeyPress::char('l'), &c);
    assert_eq!(
        actions,
        vec![
            Action::Custom(CommandId::new("short")),
            Action::MoveRight(1),
        ]
    );
    assert!(engine.pending_timeout().is_none());
}

#[test]
fn zero_without_count_is_line_start_and_with_count_extends_count() {
    let mut engine = ModalEngine::new();
    let mut editor = editor_with("0123456789012345");

    press_seq(&mut engine, &mut editor, "10l");
    assert_eq!(editor.cursor(), CharIdx(10));

    press_seq(&mut engine, &mut editor, "0");
    assert_eq!(editor.cursor(), CharIdx(0));

    press_seq(&mut engine, &mut editor, "12l");
    assert_eq!(editor.cursor(), CharIdx(12));
}

#[test]
fn motions_match_neovim_curswant_sol_and_clamping() {
    let mut engine = ModalEngine::new();
    let mut editor = editor_with("abcdef\nx\n12345678");

    press_seq(&mut engine, &mut editor, "4l");
    assert_eq!(editor.cursor_row_byte_col(), (BufferRow(0), 4));
    press_seq(&mut engine, &mut editor, "j");
    assert_eq!(editor.cursor_row_byte_col(), (BufferRow(1), 0));
    press_seq(&mut engine, &mut editor, "j");
    assert_eq!(editor.cursor_row_byte_col(), (BufferRow(2), 4));

    press_seq(&mut engine, &mut editor, "gg0$");
    assert_eq!(editor.cursor_row_byte_col(), (BufferRow(0), 5));
    press_seq(&mut engine, &mut editor, "j");
    assert_eq!(editor.cursor_row_byte_col(), (BufferRow(1), 0));
    press_seq(&mut engine, &mut editor, "j");
    assert_eq!(editor.cursor_row_byte_col(), (BufferRow(2), 7));

    press_seq(&mut engine, &mut editor, "gg02$");
    assert_eq!(editor.cursor_row_byte_col(), (BufferRow(1), 0));
    press_seq(&mut engine, &mut editor, "gg03$");
    assert_eq!(editor.cursor_row_byte_col(), (BufferRow(2), 7));

    let mut ed2 = editor_with("  bcdef\na\n  xyz123");
    press_seq(&mut engine, &mut ed2, "5ljgg");
    assert_eq!(ed2.cursor_row_byte_col(), (BufferRow(0), 5));
    press_seq(&mut engine, &mut ed2, "G");
    assert_eq!(ed2.cursor_row_byte_col(), (BufferRow(2), 5));
    press_seq(&mut engine, &mut ed2, "2gg");
    assert_eq!(ed2.cursor_row_byte_col(), (BufferRow(1), 0));
    press_seq(&mut engine, &mut ed2, "99G");
    assert_eq!(ed2.cursor_row_byte_col(), (BufferRow(2), 5));

    let mut ed3 = editor_with("   ");
    press_seq(&mut engine, &mut ed3, "^");
    assert_eq!(ed3.cursor_row_byte_col(), (BufferRow(0), 2));
}

#[test]
fn word_motions_w_b_e_match_neovim() {
    let mut engine = ModalEngine::new();

    let mut ed = editor_with("foo.bar_baz + qux");
    press_seq(&mut engine, &mut ed, "w");
    assert_eq!(ed.cursor_row_byte_col(), (BufferRow(0), 3));
    press_seq(&mut engine, &mut ed, "w");
    assert_eq!(ed.cursor_row_byte_col(), (BufferRow(0), 4));
    press_seq(&mut engine, &mut ed, "w");
    assert_eq!(ed.cursor_row_byte_col(), (BufferRow(0), 12));
    press_seq(&mut engine, &mut ed, "w");
    assert_eq!(ed.cursor_row_byte_col(), (BufferRow(0), 14));
    press_seq(&mut engine, &mut ed, "w");
    assert_eq!(ed.cursor_row_byte_col(), (BufferRow(0), 16));

    press_seq(&mut engine, &mut ed, "b");
    assert_eq!(ed.cursor_row_byte_col(), (BufferRow(0), 14));
    press_seq(&mut engine, &mut ed, "b");
    assert_eq!(ed.cursor_row_byte_col(), (BufferRow(0), 12));
    press_seq(&mut engine, &mut ed, "b");
    assert_eq!(ed.cursor_row_byte_col(), (BufferRow(0), 4));

    let mut ed2 = editor_with("abc\n\n   def");
    press_seq(&mut engine, &mut ed2, "w");
    assert_eq!(ed2.cursor_row_byte_col(), (BufferRow(1), 0));
    press_seq(&mut engine, &mut ed2, "w");
    assert_eq!(ed2.cursor_row_byte_col(), (BufferRow(2), 3));
    press_seq(&mut engine, &mut ed2, "b");
    assert_eq!(ed2.cursor_row_byte_col(), (BufferRow(1), 0));

    let mut ed3 = editor_with("abc\n   \ndef");
    press_seq(&mut engine, &mut ed3, "w");
    assert_eq!(ed3.cursor_row_byte_col(), (BufferRow(2), 0));
    press_seq(&mut engine, &mut ed3, "b");
    assert_eq!(ed3.cursor_row_byte_col(), (BufferRow(0), 0));
    press_seq(&mut engine, &mut ed3, "e");
    assert_eq!(ed3.cursor_row_byte_col(), (BufferRow(0), 2));
    press_seq(&mut engine, &mut ed3, "e");
    assert_eq!(ed3.cursor_row_byte_col(), (BufferRow(2), 2));
}

#[test]
fn insert_modes_autoindent_paste_and_undo_group_coalescing() {
    let mut engine = ModalEngine::new();
    let mut editor = editor_with("  abc");

    press_seq(&mut engine, &mut editor, "ohello<Esc>");
    assert_eq!(editor.active_buffer().rope().to_string(), "  abc\n  hello");
    assert_eq!(editor.cursor_row_byte_col(), (BufferRow(1), 6));
    assert_eq!(editor.active_buffer().undo_depth(), 1);
    assert!(engine.insert_undo_group().is_none());

    editor.undo_active().unwrap();
    assert_eq!(editor.active_buffer().rope().to_string(), "  abc");
    assert_eq!(editor.cursor_row_byte_col(), (BufferRow(0), 0));

    let mut ed2 = editor_with("  abc");
    press_seq(&mut engine, &mut ed2, "Oxy<Esc>");
    assert_eq!(ed2.active_buffer().rope().to_string(), "  xy\n  abc");
    assert_eq!(ed2.cursor_row_byte_col(), (BufferRow(0), 3));

    press_seq(&mut engine, &mut ed2, "A");
    let paste_actions = engine.handle_paste("!\r\nline3".to_owned());
    for a in paste_actions {
        engine.execute_action(a, &mut ed2).unwrap();
    }
    press_seq(&mut engine, &mut ed2, "<Esc>");
    assert_eq!(
        ed2.active_buffer().rope().to_string(),
        "  xy!\nline3\n  abc"
    );
}

#[test]
fn x_and_ex_commands_behave_accurately() {
    let mut engine = ModalEngine::new();
    let mut editor = editor_with("abcd");

    press_seq(&mut engine, &mut editor, "lx");
    assert_eq!(editor.active_buffer().rope().to_string(), "acd");
    assert_eq!(editor.cursor(), CharIdx(1));

    press_seq(&mut engine, &mut editor, "5x");
    assert_eq!(editor.active_buffer().rope().to_string(), "a");
    assert_eq!(editor.cursor(), CharIdx(0));

    press_seq(&mut engine, &mut editor, ":q");
    let err = engine
        .execute_action(Action::SubmitCommand, &mut editor)
        .unwrap_err();
    assert!(matches!(err, ModalError::DirtyBuffer));
    assert!(engine.status_message().is_some());

    press_seq(&mut engine, &mut editor, ":q!");
    assert_eq!(engine.cmdline_snapshot().unwrap().text, "q!");
    let out = engine
        .execute_action(Action::SubmitCommand, &mut editor)
        .unwrap();
    assert_eq!(out, DispatchOutcome::Quit);
    assert_eq!(out.exit_code(), Some(0));

    press_seq(&mut engine, &mut editor, ":cq");
    let out = engine
        .execute_action(Action::SubmitCommand, &mut editor)
        .unwrap();
    assert_eq!(out, DispatchOutcome::CQuit);
    assert_eq!(out.exit_code(), Some(1));

    let dir = TestDir::new();
    let path = dir.0.join("out.txt");
    let cmd = format!(":w {}", path.display());
    press_seq(&mut engine, &mut editor, &cmd);
    let out = engine
        .execute_action(Action::SubmitCommand, &mut editor)
        .unwrap();
    assert_eq!(out, DispatchOutcome::Continue);
    assert!(!editor.any_dirty());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "a");

    press_seq(&mut engine, &mut editor, ":nosuchcmd");
    let err = engine
        .execute_action(Action::SubmitCommand, &mut editor)
        .unwrap_err();
    assert!(matches!(err, ModalError::UnknownCommand(ref c) if c == "nosuchcmd"));
}

#[test]
fn user_commands_dispatch_custom_with_their_arguments() {
    let mut editor = EditorState::new();
    let mut engine = ModalEngine::new();
    let id = CommandId::new("plugin.store.Store");
    assert!(engine.register_user_command("Store", UserCommand::new(id.clone(), "")));
    assert!(
        !engine.register_user_command("Store", UserCommand::new(CommandId::new("o"), "")),
        "a taken name stays with its first owner"
    );
    assert!(
        !engine.register_user_command("Packages", UserCommand::new(CommandId::new("o"), "")),
        "a built-in command cannot be shadowed"
    );

    press_seq(&mut engine, &mut editor, ":Store  install foo ");
    let out = engine
        .execute_action(Action::SubmitCommand, &mut editor)
        .unwrap();
    assert_eq!(out, DispatchOutcome::Custom(id));
    assert_eq!(engine.take_custom_args(), "install foo");
    assert_eq!(engine.take_custom_args(), "", "taken once");

    press_seq(&mut engine, &mut editor, ":Store");
    engine
        .execute_action(Action::SubmitCommand, &mut editor)
        .unwrap();
    assert_eq!(engine.take_custom_args(), "");
}

#[test]
fn operator_hook_registration_and_dispatch() {
    struct DummyHook(OperatorHookId, Arc<AtomicUsize>);
    impl OperatorHook for DummyHook {
        fn id(&self) -> &OperatorHookId {
            &self.0
        }
        fn execute(&self, ctx: &mut OperatorContext<'_>) -> Result<(), ModalError> {
            self.1.fetch_add(ctx.count, Ordering::SeqCst);
            Ok(())
        }
    }

    let mut engine = ModalEngine::new();
    let mut editor = editor_with("hello");
    let hits = Arc::new(AtomicUsize::new(0));
    let hook_id = OperatorHookId::new("surround.add");
    engine.register_operator_hook(Arc::new(DummyHook(hook_id.clone(), Arc::clone(&hits))));

    let out = engine
        .execute_action(Action::OperatorHook(hook_id.clone()), &mut editor)
        .unwrap();
    assert_eq!(out, DispatchOutcome::Continue);
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    assert!(engine.unregister_operator_hook(&hook_id).is_some());
    let err = engine
        .execute_action(Action::OperatorHook(hook_id), &mut editor)
        .unwrap_err();
    assert!(matches!(err, ModalError::HookError(_)));
}

#[test]
fn insert_positions_cr_bs_and_multibyte_utf8() {
    let mut engine = ModalEngine::new();

    let mut ed = editor_with("   abc");
    press_seq(&mut engine, &mut ed, "IX<Esc>");
    assert_eq!(ed.active_buffer().rope().to_string(), "   Xabc");
    assert_eq!(ed.cursor_row_byte_col(), (BufferRow(0), 3));

    let mut ws_only = editor_with("   ");
    press_seq(&mut engine, &mut ws_only, "IX<Esc>");
    assert_eq!(ws_only.active_buffer().rope().to_string(), "   X");
    assert_eq!(ws_only.cursor_row_byte_col(), (BufferRow(0), 3));

    let mut empty = editor_with("");
    press_seq(&mut engine, &mut empty, "i<Esc>");
    assert_eq!(empty.cursor(), CharIdx(0));
    press_seq(&mut engine, &mut empty, "aZ<Esc>");
    assert_eq!(empty.active_buffer().rope().to_string(), "Z");
    assert_eq!(empty.cursor(), CharIdx(0));

    let mut cr_ed = editor_with("   abc");
    press_seq(&mut engine, &mut cr_ed, "li<CR>X<Esc>");
    assert_eq!(cr_ed.active_buffer().rope().to_string(), " \n Xabc");
    assert_eq!(cr_ed.cursor_row_byte_col(), (BufferRow(1), 1));

    let mut bs_ed = editor_with("abc\ndef");
    let mut bs_engine = ModalEngine::new();
    press_seq(&mut bs_engine, &mut bs_ed, "ji<BS><Esc>");
    assert_eq!(bs_ed.active_buffer().rope().to_string(), "abcdef");
    assert_eq!(bs_ed.cursor_row_byte_col(), (BufferRow(0), 2));

    let mut utf_ed = editor_with("a🦀b c");
    press_seq(&mut engine, &mut utf_ed, "w");
    assert_eq!(utf_ed.cursor(), CharIdx(1));
    press_seq(&mut engine, &mut utf_ed, "e");
    assert_eq!(utf_ed.cursor(), CharIdx(2));
    press_seq(&mut engine, &mut utf_ed, "b");
    assert_eq!(utf_ed.cursor(), CharIdx(1));
    press_seq(&mut engine, &mut utf_ed, "w");
    assert_eq!(utf_ed.cursor(), CharIdx(2));
    press_seq(&mut engine, &mut utf_ed, "x");
    assert_eq!(utf_ed.active_buffer().rope().to_string(), "a🦀 c");
    assert_eq!(utf_ed.cursor(), CharIdx(2));
    press_seq(&mut engine, &mut utf_ed, "ha!<Esc>");
    assert_eq!(utf_ed.active_buffer().rope().to_string(), "a🦀! c");
    assert_eq!(utf_ed.cursor(), CharIdx(2));
}

struct FakeCompleter;
impl CmdlineCompleter for FakeCompleter {
    fn complete(&self, line: &str, _cx: &CompletionContext<'_>) -> Option<CompletionResult> {
        let (start, word) = line
            .rsplit_once(' ')
            .map_or((0, line), |(a, w)| (a.len() + 1, w));
        let items: Vec<CompletionItem> = ["write", "wq", "wall"]
            .iter()
            .filter(|n| n.starts_with(word))
            .map(|n| CompletionItem {
                text: (*n).to_owned(),
                label: String::new(),
                detail: "d".to_owned(),
            })
            .collect();
        Some(CompletionResult { start, items })
    }
}

#[test]
fn cmdline_completion_cycles_and_keeps_the_candidates() {
    let mut engine = ModalEngine::new();
    let mut editor = editor_with("x");
    engine.set_cmdline_completion(
        Some(Arc::new(FakeCompleter)),
        CmdlineCompletionSettings {
            visible_rows: 2,
            ..CmdlineCompletionSettings::default()
        },
    );
    press_seq(&mut engine, &mut editor, ":w");
    let snap = engine.cmdline_snapshot().unwrap().completion.unwrap();
    assert_eq!((snap.items.len(), snap.total, snap.selected), (2, 3, None));
    press_seq(&mut engine, &mut editor, "<Tab>");
    assert_eq!(engine.cmdline_snapshot().unwrap().text, "write");
    press_seq(&mut engine, &mut editor, "<Tab><Tab>");
    let snap = engine.cmdline_snapshot().unwrap();
    assert_eq!(snap.text, "wall");
    // Scrolled so the selection stays visible.
    assert_eq!(snap.completion.unwrap().selected, Some(1));
    // Past the last item the typed text returns, S-Tab goes back.
    press_seq(&mut engine, &mut editor, "<Tab>");
    assert_eq!(engine.cmdline_snapshot().unwrap().text, "w");
    press_seq(&mut engine, &mut editor, "<S-Tab>");
    assert_eq!(engine.cmdline_snapshot().unwrap().text, "wall");
    // Typing refilters from what is now on the line.
    press_seq(&mut engine, &mut editor, "<BS>");
    assert_eq!(engine.cmdline_snapshot().unwrap().text, "wal");
    // <C-e> closes the popup; Tab then does nothing.
    press_seq(&mut engine, &mut editor, "<C-e>");
    assert!(engine.cmdline_snapshot().unwrap().completion.is_none());
    press_seq(&mut engine, &mut editor, "<Tab>");
    assert_eq!(engine.cmdline_snapshot().unwrap().text, "wal");
}

#[test]
fn cmdline_completion_off_means_no_popup_and_ctrl_n_steps_history() {
    let mut engine = ModalEngine::new();
    let mut editor = editor_with("x");
    engine.set_cmdline_completion(
        Some(Arc::new(FakeCompleter)),
        CmdlineCompletionSettings {
            enabled: false,
            ..CmdlineCompletionSettings::default()
        },
    );
    press_seq(&mut engine, &mut editor, ":noh<CR>:w");
    assert!(engine.cmdline_snapshot().unwrap().completion.is_none());
    press_seq(&mut engine, &mut editor, "<Tab>");
    assert_eq!(engine.cmdline_snapshot().unwrap().text, "w");
    press_seq(&mut engine, &mut editor, "<C-p>");
    assert_eq!(engine.cmdline_snapshot().unwrap().text, "noh");
}

#[test]
fn command_mode_editing_wq_noh_and_state_snapshot() {
    let mut engine = ModalEngine::new();
    let mut editor = editor_with("hello");
    engine.set_search_highlight_active(true);
    assert!(engine.search_highlight_active());

    assert_eq!(engine.handle_paste("ignored".to_owned()), [] as [_; 0]);

    press_seq(&mut engine, &mut editor, ":noh");
    let state = engine.state();
    assert_eq!(state.mode, Mode::Command);
    assert_eq!(state.cmdline.as_ref().unwrap().text, "noh");
    assert_eq!(state.cmdline.as_ref().unwrap().prompt, ':');
    engine
        .execute_action(Action::SubmitCommand, &mut editor)
        .unwrap();
    assert_eq!(engine.mode(), Mode::Normal);
    assert!(!engine.search_highlight_active());

    press_seq(&mut engine, &mut editor, ":x");
    assert_eq!(engine.cmdline_snapshot().unwrap().text, "x");
    press_seq(&mut engine, &mut editor, "<BS>");
    assert_eq!(engine.mode(), Mode::Command);
    assert_eq!(engine.cmdline_snapshot().unwrap().text, "");
    press_seq(&mut engine, &mut editor, "<BS>");
    assert_eq!(engine.mode(), Mode::Normal);

    press_seq(&mut engine, &mut editor, ":quit<Esc>");
    assert_eq!(engine.mode(), Mode::Normal);
    assert!(engine.cmdline_snapshot().is_none());

    press_seq(&mut engine, &mut editor, ":wq");
    assert!(matches!(
        engine.execute_action(Action::SubmitCommand, &mut editor),
        Err(ModalError::Io(_))
    ));

    let dir = TestDir::new();
    let path = dir.0.join("wq.txt");
    let mut named = EditorState::new();
    named.open_text("before", Some(path.clone()));
    press_seq(&mut engine, &mut named, "A!<Esc>:wq");
    let out = engine
        .execute_action(Action::SubmitCommand, &mut named)
        .unwrap();
    assert_eq!(out, DispatchOutcome::Quit);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "before!");

    assert_eq!(ExCommand::parse("   ").unwrap(), ExCommand::NoOp);
    assert!(matches!(
        ExCommand::parse(":q extra"),
        Err(ModalError::InvalidCommandArgs(_))
    ));
    assert!(matches!(
        ExCommand::parse(":bogus"),
        Err(ModalError::UnknownCommand(_))
    ));
}

#[test]
fn gg_pending_timeout_and_abort() {
    let mut engine = ModalEngine::new();
    let c = ctx();
    engine.set_timeoutlen(Duration::from_millis(300));
    assert_eq!(engine.timeoutlen(), Duration::from_millis(300));

    assert_eq!(engine.handle_key(KeyPress::char('5'), &c), [] as [_; 0]);
    assert_eq!(engine.handle_key(KeyPress::char('g'), &c), [] as [_; 0]);
    assert_eq!(engine.count(), Some(5));
    assert!(engine.pending_timeout().is_some());

    assert_eq!(engine.on_timeout(), [] as [_; 0]);
    assert!(engine.pending_timeout().is_none());
    assert_eq!(engine.count(), None);

    assert_eq!(engine.handle_key(KeyPress::char('5'), &c), [] as [_; 0]);
    assert_eq!(engine.handle_key(KeyPress::char('g'), &c), [] as [_; 0]);
    let actions = engine.handle_key(KeyPress::char('g'), &c);
    assert_eq!(actions, vec![Action::BufferStart(Some(5))]);
    assert!(engine.pending_timeout().is_none());
}

#[test]
fn autoindent_cleanup_graphemes_and_ex_xit_regressions() {
    let mut eng = ModalEngine::new();
    let mut ed = editor_with("  abc");
    press_seq(&mut eng, &mut ed, "o<Esc>");
    assert_eq!(ed.active_buffer().rope().to_string(), "  abc\n");
    assert_eq!(ed.cursor_row_byte_col(), (BufferRow(1), 0));
    ed.undo_active().unwrap();
    assert_eq!(ed.active_buffer().rope().to_string(), "  abc");

    let mut ed2 = editor_with("  abc");
    press_seq(&mut eng, &mut ed2, "O<Esc>");
    assert_eq!(ed2.active_buffer().rope().to_string(), "\n  abc");
    assert_eq!(ed2.cursor_row_byte_col(), (BufferRow(0), 0));

    let mut ed3 = editor_with("  abc");
    press_seq(&mut eng, &mut ed3, "o<CR>x<Esc>");
    assert_eq!(ed3.active_buffer().rope().to_string(), "  abc\n\n  x");
    assert_eq!(ed3.cursor_row_byte_col(), (BufferRow(2), 2));

    let mut ed4 = editor_with("  abc");
    press_seq(&mut eng, &mut ed4, "ox<BS><Esc>");
    assert_eq!(ed4.active_buffer().rope().to_string(), "  abc\n  ");

    let mut ed5 = editor_with("  abc");
    press_seq(&mut eng, &mut ed5, "o   <Esc>");
    assert_eq!(ed5.active_buffer().rope().to_string(), "  abc\n     ");
    assert_eq!(ed5.cursor_row_byte_col(), (BufferRow(1), 4));

    let mut g_ed = editor_with("e\u{0301}xy\na\ne\u{0301}zw");
    press_seq(&mut eng, &mut g_ed, "ljj");
    assert_eq!(g_ed.cursor_row_byte_col(), (BufferRow(2), 3));

    let mut bs_comb = editor_with("e\u{0301}a");
    press_seq(&mut eng, &mut bs_comb, "li<BS><Esc>");
    assert_eq!(bs_comb.active_buffer().rope().to_string(), "a");
    assert_eq!(bs_comb.cursor_row_byte_col(), (BufferRow(0), 0));

    let mut clean_ed = editor_with("");
    press_seq(&mut eng, &mut clean_ed, ":x");
    let out = eng
        .execute_action(Action::SubmitCommand, &mut clean_ed)
        .unwrap();
    assert_eq!(out, DispatchOutcome::Quit);

    let mut dirty_unnamed = editor_with("");
    press_seq(&mut eng, &mut dirty_unnamed, "ihi<Esc>:x");
    assert!(matches!(
        eng.execute_action(Action::SubmitCommand, &mut dirty_unnamed),
        Err(ModalError::Io(ruvi_core::io::IoError::NoFileName))
    ));

    let dir = TestDir::new();
    let path = dir.0.join("xit.txt");
    let mut dirty_named = EditorState::new();
    dirty_named.open_text("old", Some(path.clone()));
    press_seq(&mut eng, &mut dirty_named, "A!<Esc>:xit");
    let out = eng
        .execute_action(Action::SubmitCommand, &mut dirty_named)
        .unwrap();
    assert_eq!(out, DispatchOutcome::Quit);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "old!");
}

#[test]
fn shifted_key_dispatch_control_char_guard_and_gt_notation() {
    let mut engine = ModalEngine::new();
    let mut editor = editor_with("line1\nline2");
    let c = ctx();

    let actions = engine.handle_key(KeyPress::new(KeyCode::Char('g'), KeyModifiers::SHIFT), &c);
    assert_eq!(actions, vec![Action::BufferEnd(None)]);
    for a in actions {
        engine.execute_action(a, &mut editor).unwrap();
    }
    assert_eq!(editor.cursor_row_byte_col(), (BufferRow(1), 0));

    let actions = engine.handle_key(KeyPress::new(KeyCode::Char(';'), KeyModifiers::SHIFT), &c);
    assert_eq!(actions, vec![Action::EnterCommand]);
    for a in actions {
        engine.execute_action(a, &mut editor).unwrap();
    }
    assert_eq!(engine.mode(), Mode::Command);

    assert_eq!(
        engine.handle_key(KeyPress::new(KeyCode::Char('1'), KeyModifiers::SHIFT), &c),
        vec![Action::CommandInput('!')]
    );
    engine
        .execute_action(Action::CancelCommand, &mut editor)
        .unwrap();

    engine
        .execute_action(Action::EnterInsert(InsertPos::LineEnd), &mut editor)
        .unwrap();
    assert_eq!(
        engine.handle_key(KeyPress::new(KeyCode::Char('a'), KeyModifiers::SHIFT), &c),
        vec![Action::InsertChar('A')]
    );
    assert_eq!(
        engine.handle_key(KeyPress::new(KeyCode::Char('1'), KeyModifiers::SHIFT), &c),
        vec![Action::InsertChar('!')]
    );
    assert_eq!(
        engine.handle_key(KeyPress::new(KeyCode::Char('é'), KeyModifiers::SHIFT), &c),
        vec![Action::InsertChar('É')]
    );

    for ctrl_ch in ['\x00', '\x01', '\x08', '\x1b', '\x7f', '\u{0085}'] {
        assert!(
            engine.handle_key(KeyPress::char(ctrl_ch), &c).is_empty(),
            "control char {ctrl_ch:?} must not insert in Insert mode"
        );
    }
    assert_eq!(
        engine.handle_key(KeyPress::new(KeyCode::Tab, KeyModifiers::NONE), &c),
        vec![Action::InsertChar('\t')]
    );
    assert_eq!(
        engine.handle_key(KeyPress::new(KeyCode::Enter, KeyModifiers::NONE), &c),
        vec![Action::Newline]
    );

    engine
        .registry_mut()
        .bind_notation(
            KeyScope::Global(Mode::Normal),
            "<gt>",
            Action::Custom(CommandId::new("indent")),
            "indent",
        )
        .unwrap();
    engine
        .execute_action(Action::ExitInsert, &mut editor)
        .unwrap();
    assert_eq!(
        engine.handle_key(KeyPress::char('>'), &c),
        vec![Action::Custom(CommandId::new("indent"))]
    );
}

#[test]
fn normal_multi_key_unmatched_recovery_and_g_abort() {
    let mut engine = ModalEngine::new();
    let c = ctx();

    assert_eq!(engine.handle_key(KeyPress::char(' '), &c), [] as [_; 0]);
    assert_eq!(engine.handle_key(KeyPress::char('u'), &c), [] as [_; 0]);
    assert_eq!(engine.pending_keys().len(), 2);
    let actions = engine.handle_key(KeyPress::char('j'), &c);
    assert_eq!(actions, vec![Action::MoveDown(1)]);
    assert!(engine.pending_keys().is_empty());
    assert!(engine.pending_timeout().is_none());

    assert_eq!(engine.handle_key(KeyPress::char(' '), &c), [] as [_; 0]);
    assert_eq!(engine.handle_key(KeyPress::char('u'), &c), [] as [_; 0]);
    assert_eq!(engine.handle_key(KeyPress::char('g'), &c), [] as [_; 0]);
    assert_eq!(engine.pending_keys().as_slice(), &[KeyPress::char('g')]);
    assert_eq!(
        engine.handle_key(KeyPress::char('g'), &c),
        vec![Action::BufferStart(None)]
    );

    assert_eq!(engine.handle_key(KeyPress::char(' '), &c), [] as [_; 0]);
    assert_eq!(engine.handle_key(KeyPress::char('u'), &c), [] as [_; 0]);
    assert_eq!(
        engine.handle_key(KeyPress::new(KeyCode::Esc, KeyModifiers::NONE), &c),
        [] as [_; 0]
    );
    assert!(engine.pending_keys().is_empty());

    // Built-in `'g'` prefix + unbound key (`'y'`) aborts both per Vim
    assert_eq!(engine.handle_key(KeyPress::char('g'), &c), [] as [_; 0]);
    assert_eq!(engine.handle_key(KeyPress::char('y'), &c), [] as [_; 0]);
    assert!(engine.pending_keys().is_empty());
    assert!(engine.pending_timeout().is_none());
}

#[test]
fn insert_and_command_pending_key_resolution_and_timeout() {
    let mut engine = ModalEngine::new();
    let mut editor = editor_with("hello");
    let c = ctx();

    engine
        .registry_mut()
        .bind_notation(
            KeyScope::Global(Mode::Insert),
            "jk",
            Action::ExitInsert,
            "exit insert",
        )
        .unwrap();
    engine
        .registry_mut()
        .bind_notation(
            KeyScope::Global(Mode::Insert),
            "abc",
            Action::Custom(CommandId::new("abc")),
            "three-key insert map",
        )
        .unwrap();

    engine
        .execute_action(Action::EnterInsert(InsertPos::LineEnd), &mut editor)
        .unwrap();

    assert_eq!(engine.handle_key(KeyPress::char('j'), &c), [] as [_; 0]);
    assert!(engine.pending_timeout().is_some());
    assert_eq!(
        engine.handle_key(KeyPress::char('k'), &c),
        vec![Action::ExitInsert]
    );
    assert!(engine.pending_timeout().is_none());

    assert_eq!(engine.handle_key(KeyPress::char('j'), &c), [] as [_; 0]);
    assert_eq!(
        engine.handle_key(KeyPress::char('z'), &c),
        vec![Action::InsertChar('j'), Action::InsertChar('z')]
    );
    assert!(engine.pending_timeout().is_none());

    assert_eq!(engine.handle_key(KeyPress::char('j'), &c), [] as [_; 0]);
    assert_eq!(
        engine.handle_key(KeyPress::char('a'), &c),
        vec![Action::InsertChar('j')]
    );
    assert!(engine.pending_timeout().is_some());
    assert_eq!(engine.handle_key(KeyPress::char('b'), &c), [] as [_; 0]);
    assert_eq!(
        engine.handle_key(KeyPress::char('c'), &c),
        vec![Action::Custom(CommandId::new("abc"))]
    );
    assert!(engine.pending_timeout().is_none());

    assert_eq!(engine.handle_key(KeyPress::char('j'), &c), [] as [_; 0]);
    assert_eq!(
        engine.handle_key(KeyPress::char('j'), &c),
        vec![Action::InsertChar('j')]
    );
    assert!(engine.pending_timeout().is_some());
    assert_eq!(
        engine.handle_key(KeyPress::char('k'), &c),
        vec![Action::ExitInsert]
    );
    assert!(engine.pending_timeout().is_none());

    assert_eq!(engine.handle_key(KeyPress::char('j'), &c), [] as [_; 0]);
    assert_eq!(engine.on_timeout(), vec![Action::InsertChar('j')]);
    assert!(engine.pending_timeout().is_none());

    assert_eq!(engine.handle_key(KeyPress::char('a'), &c), [] as [_; 0]);
    assert_eq!(engine.handle_key(KeyPress::char('b'), &c), [] as [_; 0]);
    assert_eq!(
        engine.on_timeout(),
        vec![Action::InsertChar('a'), Action::InsertChar('b')]
    );
    assert!(engine.pending_timeout().is_none());

    engine
        .registry_mut()
        .bind_notation(
            KeyScope::Global(Mode::Command),
            "qq",
            Action::CancelCommand,
            "cancel cmd",
        )
        .unwrap();
    engine
        .execute_action(Action::EnterCommand, &mut editor)
        .unwrap();

    assert_eq!(engine.handle_key(KeyPress::char('q'), &c), [] as [_; 0]);
    assert!(engine.pending_timeout().is_some());
    assert_eq!(
        engine.handle_key(KeyPress::char('q'), &c),
        vec![Action::CancelCommand]
    );
    assert!(engine.pending_timeout().is_none());

    assert_eq!(engine.handle_key(KeyPress::char('q'), &c), [] as [_; 0]);
    assert_eq!(
        engine.handle_key(KeyPress::char('w'), &c),
        vec![Action::CommandInput('q'), Action::CommandInput('w')]
    );

    assert_eq!(engine.handle_key(KeyPress::char('q'), &c), [] as [_; 0]);
    assert_eq!(engine.on_timeout(), vec![Action::CommandInput('q')]);
    assert!(engine.pending_timeout().is_none());
}
