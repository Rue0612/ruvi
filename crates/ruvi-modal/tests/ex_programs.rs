#![forbid(unsafe_code)]
//! Who may run a program with `:!`, and what one that fails leaves behind.
//! `oracle/ex_cases/programs.txt` compares the rest with Neovim.

use ruvi_core::editor::{BufferId, EditorState};
use ruvi_modal::ex_run::{
    PROGRAM_OUTPUT_COMMAND, PROGRAM_START_COMMAND, ProgramEnd, ProgramOutput,
};
use ruvi_modal::keymap_spec::{BindEnv, resolve_action};
use ruvi_modal::{
    Action, CommandId, DispatchOutcome, ExCommand, KeySequence, ModalEngine, ModalError,
    ScopeContext,
};

struct Session {
    editor: EditorState,
    modal: ModalEngine,
    output: ProgramOutput,
    log: Vec<(String, Option<String>)>,
}

impl Session {
    fn new(text: &str, printed: &[u8], ended: ProgramEnd) -> Self {
        let mut editor = EditorState::new();
        editor.open_text(text, None);
        let modal = ModalEngine::new();
        Self {
            editor,
            modal,
            output: ProgramOutput {
                printed: printed.to_vec(),
                ended,
            },
            log: Vec::new(),
        }
    }

    /// A session whose programs print `out`.
    fn printing(text: &str) -> Self {
        Self::new(text, b"out\n", ProgramEnd::Code(0))
    }

    fn run(&mut self, action: Action) -> Result<DispatchOutcome, ModalError> {
        let outcome = self.modal.execute_action(action, &mut self.editor)?;
        if matches!(
            &outcome,
            DispatchOutcome::Custom(id) if id.as_str() == PROGRAM_START_COMMAND
        ) {
            let mut pending = self
                .modal
                .take_pending_program()
                .expect("PROGRAM_START_COMMAND must park a PendingProgram");
            let command = pending.command().to_owned();
            let input = pending.take_input();
            self.log.push((command, input));
            return self
                .modal
                .finish_program(pending, Ok(self.output.clone()), &mut self.editor);
        }
        Ok(outcome)
    }

    fn keys(&mut self, keys: &str) -> Result<DispatchOutcome, ModalError> {
        let ctx = ScopeContext::new(BufferId(1));
        let mut outcome = Ok(DispatchOutcome::Continue);
        for &key in KeySequence::parse(keys).unwrap().as_slice() {
            for action in self.modal.handle_key(key, &ctx) {
                outcome = self.run(action);
            }
        }
        outcome
    }

    fn text(&self) -> String {
        self.editor.active_buffer().rope().to_string()
    }

    fn told(&self) -> &str {
        self.modal.status_message().unwrap_or_default()
    }

    fn ran(&self) -> Vec<String> {
        self.log
            .iter()
            .map(|(command, _)| command.clone())
            .collect()
    }
}

fn shows() -> DispatchOutcome {
    DispatchOutcome::Custom(CommandId::new(PROGRAM_OUTPUT_COMMAND))
}

#[test]
fn a_typed_line_runs_the_program_and_shows_what_it_printed() {
    let mut session = Session::printing("a");
    assert_eq!(session.keys(":!ls -l | wc<CR>").unwrap(), shows());
    assert_eq!(session.ran(), ["ls -l | wc"]);
    assert_eq!(
        session.modal.take_program_output().as_deref(),
        Some("out\n")
    );
    assert_eq!(session.modal.take_program_output(), None, "taken once");
    assert_eq!(session.text(), "a");
}

#[test]
fn a_line_typed_after_a_bar_runs_too_also_when_it_waited_for_the_host() {
    let mut session = Session::printing("a\nb");
    session.keys(":1d|%!cat<CR>").unwrap();
    assert_eq!(session.text(), "out");
    session.keys(":pwd|!ls<CR>").unwrap();
    assert_eq!(session.ran(), ["cat"]);
    let rest = session.modal.take_queued_ex().expect("waits");
    assert_eq!(session.run(rest).unwrap(), shows());
    assert_eq!(session.ran(), ["cat", "ls"]);
}

#[test]
fn nothing_but_a_typed_line_runs_a_program() {
    for keys in [
        ":g/a/!ls<CR>",
        ":g/a/r !ls<CR>",
        ":g/a/s/a/b/|!ls<CR>",
        ":norm :!ls<lt>CR><CR>",
        ":norm :!ls<C-v><CR><CR>",
        ":norm :r !ls<C-v><CR><CR>",
        ":%norm :%!ls<C-v><CR><CR>",
        ":g/a/norm :!ls<C-v><CR><CR>",
        "qq:norm :!ls<C-v><CR><CR>q@q",
        ":g/a/w !ls<CR>",
        ":norm :w !ls<C-v><CR><CR>",
        ":norm !!ls<C-v><CR><CR>",
        ":g/a/norm !!ls<C-v><CR><CR>",
    ] {
        let mut session = Session::printing("a");
        let _ = session.keys(keys);
        assert!(session.ran().is_empty(), "{keys}");
    }
    for line in ["!ls", "%!ls", "r !ls", "w !ls", "1|!ls", "confirm !ls"] {
        let mut session = Session::printing("a");
        let command = ExCommand::parse(line).unwrap();
        let refused = session.run(Action::RunEx(command)).unwrap_err();
        assert!(
            refused.to_string().contains("you type"),
            "{line}: {refused}"
        );
        assert_eq!(session.text(), "a");
        assert!(session.ran().is_empty(), "{line}");
    }
}

#[test]
fn neither_a_macro_nor_a_shortcut_runs_a_program() {
    let mut session = Session::printing("a");
    session.keys("qq:!ls<CR>q").unwrap();
    assert_eq!(session.ran().len(), 1, "typed while it was recorded");
    let _ = session.keys("@q");
    let _ = session.keys("3@q");
    assert_eq!(session.ran().len(), 1);

    for shortcut in [":!ls<CR>", ":w !ls<CR>", "!!ls<CR>", "V!ls<CR>"] {
        let fed = KeySequence::parse(shortcut).unwrap();
        let keys = fed.as_slice().to_vec();
        let refused = session.run(Action::FeedKeys(keys)).unwrap_err();
        assert!(refused.to_string().contains("you type"), "{refused}");
        assert_eq!(session.ran().len(), 1, "{shortcut}");
    }
}

#[test]
fn a_paste_into_the_command_line_runs_nothing_until_enter() {
    let mut session = Session::printing("a");
    session.keys(":").unwrap();
    let pasted = "!ls\n!rm -rf x\r\n\u{1b}:!id\r";
    for action in session.modal.handle_paste(pasted.to_owned()) {
        session.run(action).unwrap();
    }
    assert_eq!(session.ran(), Vec::<String>::new());
    let line = session.modal.cmdline_snapshot().expect("still typing");
    assert_eq!(line.text, "!ls!rm -rf x:!id");
}

/// `<C-v>` makes the `<CR>` after it part of the line, also after a paste.
#[test]
fn a_literal_enter_does_not_run_the_line() {
    let mut session = Session::printing("a");
    session.keys(":!ls<C-v><CR>").unwrap();
    assert_eq!(session.ran(), Vec::<String>::new());
    session.keys("<Esc>:<C-v>").unwrap();
    for action in session.modal.handle_paste("!ls\r".to_owned()) {
        session.run(action).unwrap();
    }
    session.keys("<CR>").unwrap();
    assert_eq!(session.ran(), Vec::<String>::new());
}

#[test]
fn a_program_that_fails_leaves_the_text() {
    for (ended, why) in [
        (ProgramEnd::Code(2), "ended with code 2: out"),
        (ProgramEnd::Killed, "killed"),
        (ProgramEnd::Stopped, "Ctrl-C"),
        (ProgramEnd::TooMuch, "too much"),
    ] {
        for keys in [":%!x<CR>", ":r !x<CR>"] {
            let mut session = Session::new("a\nb", b"out\nmore", ended);
            let told = session.keys(keys).unwrap_err().to_string();
            assert!(told.starts_with("The text was not changed."), "{told}");
            assert!(told.contains(why), "{told}");
            assert_eq!(session.text(), "a\nb");
            assert!(!session.editor.active_buffer().is_dirty());
        }
    }
    let mut session = Session::new("a", b"\xff\xfe", ProgramEnd::Code(0));
    let told = session.keys(":%!x<CR>").unwrap_err().to_string();
    assert!(told.contains("not text"), "{told}");
    assert_eq!(session.text(), "a");
}

#[test]
fn a_program_that_fails_still_shows_what_it_printed() {
    let mut session = Session::new("a", b"out", ProgramEnd::Code(2));
    assert_eq!(session.keys(":!x<CR>").unwrap(), shows());
    assert_eq!(session.told(), "The program ended with code 2");
}

#[test]
fn a_program_that_prints_nothing_opens_no_view() {
    let mut session = Session::new("a", b"\n", ProgramEnd::Code(0));
    assert_eq!(session.keys(":!x<CR>").unwrap(), DispatchOutcome::Continue);
    assert_eq!(session.told(), "The program printed nothing");
}

#[test]
fn a_bare_percent_reaches_the_program_and_is_told() {
    let mut session = Session::printing("a");
    session.keys(":!cat %<CR>").unwrap();
    assert_eq!(session.ran(), ["cat %"]);
    assert!(
        session.told().contains("in place of %"),
        "{}",
        session.told()
    );
    session.keys(":%!date +%F<CR>").unwrap();
    assert!(!session.told().contains("in place of %"));
}

#[test]
fn two_bangs_run_the_last_program_again() {
    let mut session = Session::printing("a");
    let none = session.keys(":!!<CR>").unwrap_err().to_string();
    assert!(none.contains("E34"), "{none}");
    session.keys(":!ls<CR>").unwrap();
    session.keys(":!! -l<CR>").unwrap();
    session.keys(":!!<CR>").unwrap();
    assert_eq!(session.ran(), ["ls", "ls -l", "ls -l"]);
}

#[test]
fn the_newline_at_the_end_of_a_file_is_not_a_line() {
    for (line, want) in [
        ("$r !x", "a\nb\nout\n"),
        ("%!x", "out\n"),
        ("$!x", "a\nout\n"),
    ] {
        let mut session = Session::printing("a\nb\n");
        session.keys(&format!(":{line}<CR>")).unwrap();
        assert_eq!(session.text(), want, ":{line}");
        session.keys("u").unwrap();
        assert_eq!(session.text(), "a\nb\n", "u after :{line}");
    }
}

#[test]
fn a_read_only_view_is_not_filtered() {
    let mut session = Session::printing("a");
    let id = session.editor.active_buffer_id();
    session.editor.set_scratch(id);
    let told = session.keys(":%!x<CR>").unwrap_err().to_string();
    assert!(told.contains("E21"), "{told}");
    assert!(session.ran().is_empty(), "refused before it ran");
}

#[test]
fn a_shortcut_that_runs_a_program_is_refused_by_the_config() {
    let env = BindEnv {
        popup: &|_| None,
        is_command: None,
    };
    for line in [":!ls", ":%!sort", ":!ls | wc", ":w !ls"] {
        let why = resolve_action(line, &env).unwrap_err();
        assert!(why.contains("runs a program"), "{why}");
    }
}

/// The config can't see past the first command, so this one is refused when
/// the key is pressed.
#[test]
fn a_shortcut_with_a_program_after_a_bar_does_not_run_it() {
    let mut session = Session::printing("a");
    let env = BindEnv {
        popup: &|_| None,
        is_command: None,
    };
    let action = resolve_action(":noh | !ls", &env).unwrap();
    let mut told = session.run(action);
    while let Some(rest) = session.modal.take_queued_ex() {
        told = session.run(rest);
    }
    assert!(told.unwrap_err().to_string().contains("you type"));
    assert_eq!(session.ran(), Vec::<String>::new());
}

fn starts() -> DispatchOutcome {
    DispatchOutcome::Custom(CommandId::new(PROGRAM_START_COMMAND))
}

#[test]
fn async_mode_parks_validated_program_and_applies_result_as_one_undo_step() {
    let mut editor = EditorState::new();
    editor.open_text("pear\napple\n", None);
    let mut modal = ModalEngine::new();

    let ctx = ScopeContext::new(editor.active_buffer_id());
    let mut outcome = Ok(DispatchOutcome::Continue);
    for &key in KeySequence::parse(":%!sort<CR>").unwrap().as_slice() {
        for action in modal.handle_key(key, &ctx) {
            outcome = modal.execute_action(action, &mut editor);
        }
    }
    assert_eq!(outcome.unwrap(), starts());
    let mut pending = modal.take_pending_program().expect("pending program");
    assert_eq!(pending.command(), "sort");
    assert_eq!(pending.take_input().as_deref(), Some("pear\napple\n"));

    let done = modal
        .finish_program(
            pending,
            Ok(ProgramOutput {
                printed: b"apple\npear\n".to_vec(),
                ended: ProgramEnd::Code(0),
            }),
            &mut editor,
        )
        .unwrap();
    assert_eq!(done, DispatchOutcome::Continue);
    assert_eq!(editor.active_buffer().rope().to_string(), "apple\npear\n");

    for &key in KeySequence::parse("u").unwrap().as_slice() {
        for action in modal.handle_key(key, &ctx) {
            modal.execute_action(action, &mut editor).unwrap();
        }
    }
    assert_eq!(editor.active_buffer().rope().to_string(), "pear\napple\n");
}

#[test]
fn async_finish_refuses_if_buffer_changed_and_drops_queued_commands_on_error() {
    let mut editor = EditorState::new();
    editor.open_text("one\ntwo\n", None);
    let mut modal = ModalEngine::new();

    let ctx = ScopeContext::new(editor.active_buffer_id());
    let mut outcome = Ok(DispatchOutcome::Continue);
    for &key in KeySequence::parse(":%!sort | 1d<CR>").unwrap().as_slice() {
        for action in modal.handle_key(key, &ctx) {
            outcome = modal.execute_action(action, &mut editor);
        }
    }
    assert_eq!(outcome.unwrap(), starts());
    let pending = modal.take_pending_program().expect("pending program");

    // Mutate buffer while program is in flight.
    for &key in KeySequence::parse("dd").unwrap().as_slice() {
        for action in modal.handle_key(key, &ctx) {
            modal.execute_action(action, &mut editor).unwrap();
        }
    }
    let err = modal
        .finish_program(
            pending,
            Ok(ProgramOutput {
                printed: b"one\ntwo\n".to_vec(),
                ended: ProgramEnd::Code(0),
            }),
            &mut editor,
        )
        .unwrap_err();
    assert!(err.to_string().contains("changed while the program ran"));
    assert_eq!(editor.active_buffer().rope().to_string(), "two\n");
    assert!(
        modal.take_queued_ex().is_none(),
        "queued | command must be dropped on failure"
    );
}
