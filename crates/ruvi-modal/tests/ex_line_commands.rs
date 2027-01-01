#![forbid(unsafe_code)]
//! What `:g`, `:norm`, `|` and the commands on lines do beyond the text they
//! leave, which `oracle/ex_commands.rs` compares with Neovim.

use std::fmt::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ruvi_core::editor::{BufferId, Clipboard, ClipboardError, EditorState, WindowOptions};
use ruvi_modal::{
    Action, CommandId, DispatchOutcome, ExCommand, InterruptSource, KeyScope, KeySequence,
    ModalEngine, ModalError, Mode, ScopeContext, UserCommand,
};

struct Session {
    editor: EditorState,
    modal: ModalEngine,
}

impl Session {
    fn new(text: &str) -> Self {
        let mut editor = EditorState::new();
        editor.open_text(text, None);
        let modal = ModalEngine::new();
        Self { editor, modal }
    }

    fn keys(&mut self, keys: &str) -> Result<DispatchOutcome, ModalError> {
        let ctx = ScopeContext::new(BufferId(1));
        let mut outcome = Ok(DispatchOutcome::Continue);
        for &key in KeySequence::parse(keys).unwrap().as_slice() {
            for action in self.modal.handle_key(key, &ctx) {
                outcome = self.modal.execute_action(action, &mut self.editor);
            }
        }
        outcome
    }

    /// Types a command line, with every character as it is.
    fn command(&mut self, line: &str) -> Result<DispatchOutcome, ModalError> {
        let editor = &mut self.editor;
        self.modal.execute_action(Action::EnterCommand, editor)?;
        for ch in line.chars() {
            self.modal
                .execute_action(Action::CommandInput(ch), editor)?;
        }
        self.modal.execute_action(Action::SubmitCommand, editor)
    }

    fn text(&self) -> String {
        self.editor.active_buffer().rope().to_string()
    }

    fn told(&self) -> &str {
        self.modal.status_message().unwrap_or_default()
    }
}

fn numbered(lines: usize) -> String {
    (0..lines).fold(String::new(), |mut text, n| {
        let _ = writeln!(text, "line {n}");
        text
    })
}

#[test]
fn the_newline_at_the_end_of_a_file_is_not_a_line() {
    for (line, want) in [
        ("%s/$/;/", "a;\nb;\n"),
        ("$d", "a\n"),
        ("%norm Ax", "ax\nbx\n"),
        ("g/^/s/$/!/", "a!\nb!\n"),
        ("g/^$/d", "a\nb\n"),
        ("sort!", "b\na\n"),
        ("1m$", "b\na\n"),
        ("1t$", "a\nb\na\n"),
        ("%j", "a b\n"),
    ] {
        let mut session = Session::new("a\nb\n");
        let _ = session.command(line);
        assert_eq!(session.text(), want, ":{line}");
    }
}

#[test]
fn each_command_line_is_one_undo_step() {
    let text = "b 1\na 2\nb 3\nc 4\n";
    for line in [
        "2,3d",
        "1m$",
        "%t0",
        "%>",
        "%j",
        "sort",
        "%norm xAx",
        "g/b/s/b/x/|t.|norm Ay",
        "v/b/m0",
        "s/b/x/|2d|$pu",
    ] {
        let mut session = Session::new(text);
        session.keys("xu").unwrap();
        session.command(line).unwrap();
        let changed = session.text();
        assert_ne!(changed, text, ":{line}");
        session.keys("u").unwrap();
        assert_eq!(session.text(), text, "u after :{line}");
        session.keys("<C-r>").unwrap();
        assert_eq!(session.text(), changed, "<C-r> after :{line}");
    }
}

struct CountingClipboard(Arc<Mutex<Vec<String>>>);

impl Clipboard for CountingClipboard {
    fn get_text(&mut self) -> Result<String, ClipboardError> {
        let written = self.0.lock().unwrap();
        Ok(written.last().cloned().unwrap_or_default())
    }

    fn set_text(&mut self, text: &str) -> Result<(), ClipboardError> {
        self.0.lock().unwrap().push(text.to_owned());
        Ok(())
    }
}

#[test]
fn global_writes_the_system_clipboard_once() {
    let written = Arc::new(Mutex::new(Vec::new()));
    let clipboard = Box::new(CountingClipboard(Arc::clone(&written)));
    let mut editor = EditorState::with_options(WindowOptions::default(), clipboard);
    editor.set_unnamedplus(true);
    editor.open_text("a1\nb\na2\nc\na3", None);
    let modal = ModalEngine::new();
    let mut session = Session { editor, modal };
    session.command("g/a/d").unwrap();
    assert_eq!(*written.lock().unwrap(), ["a3\n"]);
    session.command("$pu").unwrap();
    assert_eq!(session.text(), "b\nc\na3");
}

/// Says `<C-c>` was typed once asked `after` times.
struct StopsAfter {
    asked: AtomicUsize,
    after: usize,
}

impl InterruptSource for StopsAfter {
    fn reset(&self) {
        self.asked.store(0, Ordering::Relaxed);
    }

    fn interrupted(&self) -> bool {
        self.asked.fetch_add(1, Ordering::Relaxed) >= self.after
    }
}

/// Stops `line` later and later, until it stops between two changes.
fn ctrl_c_stops_and_u_undoes(line: &str) {
    let text = numbered(20_000);
    let stopped_midway = (1..).find_map(|after| {
        let mut session = Session::new(&text);
        let asked = AtomicUsize::new(0);
        let source = StopsAfter { asked, after };
        session.modal.set_interrupt_source(Arc::new(source));
        let result = session.command(line);
        assert!(matches!(result, Err(ModalError::Interrupted)), "{result:?}");
        assert_eq!(session.told(), "Interrupted");
        (session.text() != text).then_some(session)
    });
    let mut session = stopped_midway.expect("a stop midway");
    assert!(session.text().ends_with("line 19999\n"), ":{line}");
    session.keys("u").unwrap();
    assert!(session.text() == text, "one u undoes :{line}");
}

#[test]
fn ctrl_c_stops_a_long_global_and_u_undoes_what_it_did() {
    ctrl_c_stops_and_u_undoes("g/line/s/line/x/");
}

#[test]
fn ctrl_c_stops_a_long_normal_and_u_undoes_what_it_did() {
    ctrl_c_stops_and_u_undoes("%norm Ax");
}

fn is_fast_on_a_big_file(line: &str) {
    // Generous for a debug build on a busy machine: a cost that grows with
    // the square of the lines takes minutes.
    const LIMIT: Duration = Duration::from_secs(20);
    let mut session = Session::new(&numbered(10_000));
    let start = Instant::now();
    session.command(line).unwrap();
    let took = start.elapsed();
    println!(":{line} took {took:?}");
    assert!(took < LIMIT, ":{line} took {took:?}");
}

#[test]
fn global_move_on_a_big_file_is_fast() {
    is_fast_on_a_big_file("g/7/m0");
}

#[test]
fn global_delete_on_a_big_file_is_fast() {
    is_fast_on_a_big_file("g/7/d");
}

#[test]
fn global_substitute_on_a_big_file_is_fast() {
    is_fast_on_a_big_file("g/7/s/line/x/");
}

#[test]
fn global_normal_on_a_big_file_is_fast() {
    is_fast_on_a_big_file("v/7/norm x");
}

#[test]
fn a_write_after_a_bar_waits_for_the_host() {
    let mut session = Session::new("a\nb\nc");
    session.command("1d|w|1d").unwrap();
    assert_eq!(session.text(), "b\nc");
    let waiting = session.modal.take_queued_ex().expect("the write waits");
    let Action::RunEx(ExCommand::Sequence { first, rest, .. }) = waiting else {
        panic!("{waiting:?}");
    };
    assert_eq!(*first, ExCommand::Write(None));
    assert_eq!(rest, "1d");
    assert_eq!(session.modal.take_queued_ex(), None);
}

#[test]
fn an_error_drops_the_commands_after_it() {
    let mut session = Session::new("a\nb\nc");
    let result = session.command("1d|zzz|1d");
    assert!(matches!(result, Err(ModalError::UnknownCommand(_))));
    assert_eq!(session.text(), "b\nc");
    assert_eq!(session.modal.take_queued_ex(), None);
}

#[test]
fn the_commands_after_a_question_wait_for_its_answer() {
    let mut session = Session::new("a a\na\nb");
    session.command("s/a/x/c|2d").unwrap();
    assert_eq!(session.modal.take_queued_ex(), None, "asking");
    session.keys("y").unwrap();
    assert_eq!(session.text(), "x a\na\nb");
    let rest = session.modal.take_queued_ex().expect("the rest");
    session
        .modal
        .execute_action(rest, &mut session.editor)
        .unwrap();
    assert_eq!(session.text(), "x a\nb");
}

#[test]
fn a_plugin_command_takes_the_whole_line_and_does_not_run_on_each_line() {
    let mut session = Session::new("a\na");
    let id = CommandId::new("demo.run");
    let command = UserCommand {
        id: id.clone(),
        desc: String::new(),
        args: Vec::new(),
        complete: false,
    };
    session.modal.register_user_command("Demo", command);
    let outcome = session.command("demo a|b").unwrap();
    assert_eq!(outcome, DispatchOutcome::Custom(id));
    assert_eq!(session.modal.take_custom_args(), "a|b");
    let refused = session.command("g/a/demo").unwrap_err().to_string();
    assert!(refused.contains("Only commands"), "{refused}");
}

#[test]
fn global_tells_its_substitutions_together() {
    let mut session = Session::new("a a\nb\na\nc a");
    session.command("g/a/s/a/x/g").unwrap();
    assert_eq!(session.told(), "4 substitutions on 3 lines");
}

#[test]
fn errors_leave_the_text_alone() {
    for (line, error) in [
        ("9d", "E16"),
        ("1,3m2", "E134"),
        ("m", "E14"),
        ("d!", "E477"),
        ("d 2 3", "E488"),
        ("2noh", "E481"),
        ("'zd", "E20"),
        ("pu z", "E353: Nothing in register z"),
        ("s", "E33"),
        ("norm", "E471"),
        ("g", "E148"),
        ("g/a/1g/a/d", "E147"),
        ("3,1d", "E16"),
    ] {
        let mut session = Session::new("a\nb\nc");
        let told = session.command(line).unwrap_err().to_string();
        assert!(told.contains(error), ":{line} told {told:?}");
        assert_eq!(session.text(), "a\nb\nc", ":{line}");
    }
}

#[test]
fn normal_with_a_bang_leaves_your_shortcuts_out() {
    let mut session = Session::new("abc");
    let command = ExCommand::parse("s/c/!/").unwrap();
    session
        .modal
        .registry_mut()
        .bind_notation(
            KeyScope::Global(Mode::Normal),
            "x",
            Action::RunEx(command),
            "",
        )
        .unwrap();
    session.command("norm! x").unwrap();
    assert_eq!(session.text(), "bc");
    session.command("norm x").unwrap();
    assert_eq!(session.text(), "b!");
}
