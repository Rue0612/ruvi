//! Every way of saving, checked by what is on disk afterwards.

use std::path::PathBuf;
use std::sync::mpsc;

use ruvi_modal::ConfirmChoice;

use super::tests::{UNFORMATTED, setup_editor_with_file, spawn_fake_lsp, type_ex_command};
use super::*;
use crate::app::services::lsp_tick;

const OLD: &str = "old\n";
const NEW: &str = "new\n";
/// Longer than any test takes, so the server never answers in time.
const NEVER_MS: u64 = 60_000;

/// An editor driven through the step the event loop runs for each action.
struct Session {
    dir: tempfile::TempDir,
    editor: EditorState,
    modal: ModalEngine,
    config: RuviConfig,
    grid: CellGrid,
    services: RuntimeServices,
    wake: Option<mpsc::Receiver<()>>,
}

impl Session {
    /// `name` holds `on_disk` and is open with `NEW` typed in front of it.
    fn editing(name: &str, on_disk: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (editor, _) = setup_editor_with_file(dir.path(), name, on_disk);
        let mut session = Self {
            dir,
            editor,
            modal: ModalEngine::new(),
            config: RuviConfig::default(),
            grid: CellGrid::new(80, 24),
            services: RuntimeServices::bare(PluginHost::new()),
            wake: None,
        };
        session.type_new();
        session
    }

    /// Starts a server that formats Rust after `delay_ms`. `None` without Python.
    fn with_server(mut self, delay_ms: u64) -> Option<Self> {
        let (lsp, wake) = spawn_fake_lsp(self.dir.path(), delay_ms)?;
        self.services.lsp = Some(lsp);
        self.wake = Some(wake);
        self.config.format.timeout_ms = 10_000;
        lsp_tick(
            &mut self.editor,
            &mut self.modal,
            &self.config,
            &mut self.services,
        );
        Some(self)
    }

    fn type_new(&mut self) {
        self.editor.set_cursor(ruvi_core::coords::CharIdx(0));
        let mut actions = vec![Action::EnterInsert(ruvi_modal::InsertPos::Before)];
        actions.extend(NEW.chars().map(Action::InsertChar));
        actions.push(Action::ExitInsert);
        for action in actions {
            assert_eq!(self.run(action), Step::Next);
        }
    }

    fn run(&mut self, action: Action) -> Step {
        run_action(
            action,
            &mut self.editor,
            &mut self.modal,
            &self.config,
            &mut self.grid,
            None,
            &mut self.services,
        )
        .unwrap()
    }

    fn ex(&mut self, command: &str) -> Step {
        type_ex_command(&mut self.modal, &mut self.editor, command);
        self.run(Action::SubmitCommand)
    }

    /// Ticks as the event loop does until the parked save is over.
    fn settle(&mut self) -> Option<i32> {
        let give_up = Instant::now() + Duration::from_secs(20);
        while self.services.pending_save.is_some() {
            assert!(Instant::now() < give_up, "the save never finished");
            if let Some(wake) = &self.wake {
                let _ = wake.recv_timeout(Duration::from_millis(20));
            }
            let mut redraw = false;
            let code = tick_with_lsp(
                &mut self.editor,
                &mut self.modal,
                &self.config,
                &mut self.grid,
                None,
                &mut self.services,
                &mut redraw,
            )
            .unwrap();
            if code.is_some() {
                return code;
            }
        }
        None
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn on_disk(&self, name: &str) -> String {
        std::fs::read_to_string(self.path(name)).unwrap()
    }

    fn message(&self) -> &str {
        self.modal.status_message().unwrap_or_default()
    }
}

fn make_readonly(session: &mut Session) {
    let id = session.editor.active_buffer_id();
    session.editor.buffer_mut(id).unwrap().set_readonly(true);
}

#[test]
fn every_way_of_saving_reaches_the_disk_when_nothing_formats_the_file() {
    // An unknown type, a known one, and Rust with `lsp = false`.
    for name in ["LICENSE", ".bashrc", "notes.txt", "main.rs"] {
        for command in ["w", "w!", "wa"] {
            let mut session = Session::editing(name, OLD);
            assert_eq!(session.ex(command), Step::Next, ":{command} {name}");
            assert_eq!(session.on_disk(name), "new\nold\n", ":{command} {name}");
        }
        for command in ["wq", "wq!", "x", "x!", "wqa"] {
            let mut session = Session::editing(name, OLD);
            assert_eq!(session.ex(command), Step::Exit(0), ":{command} {name}");
            assert_eq!(session.on_disk(name), "new\nold\n", ":{command} {name}");
        }
        // The same as actions, for keys bound to them.
        for (action, step) in [
            (Action::WriteQuit, Step::Exit(0)),
            (Action::Write(None), Step::Next),
        ] {
            let mut session = Session::editing(name, OLD);
            assert_eq!(session.run(action.clone()), step, "{action:?} {name}");
            assert_eq!(session.on_disk(name), "new\nold\n", "{action:?} {name}");
        }
    }
}

#[test]
fn a_server_that_does_not_know_the_file_does_not_keep_it_from_being_saved() {
    for name in ["LICENSE", "notes.txt"] {
        let Some(mut session) = Session::editing(name, OLD).with_server(0) else {
            return;
        };
        session.ex("w");
        session.settle();
        assert_eq!(session.on_disk(name), "new\nold\n", "{name}");
    }
}

#[test]
fn a_new_file_is_saved_under_the_name_it_is_given() {
    let mut session = Session::editing("other.txt", OLD);
    let id = session.editor.open_text("", None);
    session.editor.go_to_buffer(id);
    session.type_new();

    assert_eq!(session.ex("wq"), Step::Next, "no name: it must stay open");
    assert_ne!(session.message(), "", "the refusal is told");
    assert!(session.editor.active_buffer().is_dirty());

    let path = session.path("fresh.rs");
    session.ex(&format!("w {}", path.display()));
    assert!(session.on_disk("fresh.rs").starts_with(NEW));
    assert!(!session.editor.active_buffer().is_dirty());
}

#[test]
fn a_refused_save_says_why_and_does_not_quit() {
    for name in ["LICENSE", "main.rs"] {
        for command in ["w", "wq", "x"] {
            let mut session = Session::editing(name, OLD);
            make_readonly(&mut session);
            assert_eq!(session.ex(command), Step::Next, ":{command} {name}");
            assert_ne!(session.message(), "", ":{command} {name}");
            assert_eq!(session.on_disk(name), OLD);
            assert!(session.editor.active_buffer().is_dirty());
        }
    }
}

#[test]
fn a_refused_late_write_quit_says_why_and_does_not_quit() {
    let Some(mut session) = Session::editing("main.rs", UNFORMATTED).with_server(0) else {
        return;
    };
    make_readonly(&mut session);
    session.ex("wq");
    assert_eq!(session.settle(), None);
    assert_ne!(session.message(), "");
    assert_eq!(session.on_disk("main.rs"), UNFORMATTED);
}

#[test]
fn a_server_that_goes_away_does_not_take_the_save_with_it() {
    let Some(mut session) = Session::editing("main.rs", UNFORMATTED).with_server(NEVER_MS) else {
        return;
    };
    session.ex("wq");
    assert!(session.services.pending_save.is_some());
    // `lsp = false` saved in config.toml while the save waits.
    session.services.lsp.take().unwrap().shutdown();
    assert_eq!(session.settle(), Some(0));
    assert_eq!(session.on_disk("main.rs"), format!("{NEW}{UNFORMATTED}"));
}

#[test]
fn quitting_while_a_save_waits_writes_it_first() {
    for quit in ["q", "q!", "qa", "qa!", "cq"] {
        let Some(mut session) = Session::editing("main.rs", UNFORMATTED).with_server(NEVER_MS)
        else {
            return;
        };
        session.ex("w");
        assert!(session.services.pending_save.is_some());
        assert!(matches!(session.ex(quit), Step::Exit(_)), ":{quit}");
        assert_eq!(
            session.on_disk("main.rs"),
            format!("{NEW}{UNFORMATTED}"),
            ":{quit}"
        );
    }
}

#[test]
fn a_forced_quit_does_not_run_when_the_save_before_it_fails() {
    for quit in [
        Action::ForceQuit,
        Action::CQuit,
        Action::RunEx(ExCommand::ForceQuitAll),
        Action::SubmitCommand,
    ] {
        let Some(mut session) = Session::editing("main.rs", UNFORMATTED).with_server(NEVER_MS)
        else {
            return;
        };
        make_readonly(&mut session);
        session.ex("w");
        if quit == Action::SubmitCommand {
            type_ex_command(&mut session.modal, &mut session.editor, "q!");
        }
        assert_eq!(session.run(quit.clone()), Step::Stop, "{quit:?}");
        assert!(session.message().contains("main.rs"), "{quit:?}");
        assert_eq!(session.modal.mode(), ruvi_modal::Mode::Normal);
        assert!(session.editor.active_buffer().is_dirty());
        // The user has read it now, so asking again quits.
        assert!(matches!(session.ex("q!"), Step::Exit(0)));
    }
}

#[test]
fn a_late_question_about_the_disk_is_answered_for_the_file_it_names() {
    let Some(mut session) = Session::editing("main.rs", UNFORMATTED).with_server(NEVER_MS) else {
        return;
    };
    let main = session.editor.active_buffer_id();
    session.editor.pin(main);
    session.ex("w");
    std::fs::write(session.path("main.rs"), "theirs\n").unwrap();
    // A click on another file's tab, which is no action.
    std::fs::write(session.path("other.txt"), OLD).unwrap();
    let other = session.path("other.txt");
    session.editor.open_file(&other).unwrap();
    session.type_new();

    assert_eq!(session.run(Action::NextTab(None)), Step::Stop);
    assert_eq!(session.on_disk("main.rs"), "theirs\n");
    session.editor.set_dialog(None);
    session.services.dialog = crate::app::dialog::DialogState::default();
    let yes = ExCommand::AnswerOverwrite(ruvi_modal::OverwriteAnswer::Overwrite);
    session.run(Action::RunEx(yes));
    assert_eq!(session.on_disk("main.rs"), format!("{NEW}{UNFORMATTED}"));
    assert_eq!(session.on_disk("other.txt"), OLD, "nobody saved this one");
}

#[test]
fn a_copy_that_was_not_written_because_its_file_closed_is_told() {
    let Some(mut session) = Session::editing("main.rs", UNFORMATTED).with_server(NEVER_MS) else {
        return;
    };
    session.ex(&format!("w {}", session.path("copy.rs").display()));
    let id = session.editor.active_buffer_id();
    session.editor.open_text(OLD, None);
    session.editor.close_file(id);
    session.services.pending_save.as_mut().unwrap().deadline = Instant::now();
    session.settle();
    assert!(!session.path("copy.rs").exists());
    assert_eq!(session.message(), CLOSED_MESSAGE);
}

#[test]
fn saving_from_the_question_about_unsaved_changes_reaches_the_disk() {
    let mut session = Session::editing("LICENSE", OLD);
    session.modal.set_confirm_on_ex(true);
    assert_eq!(session.ex("q"), Step::Next);
    let save = ExCommand::AnswerConfirm(ConfirmChoice::Save);
    assert_eq!(session.run(Action::RunEx(save)), Step::Exit(0));
    assert_eq!(session.on_disk("LICENSE"), "new\nold\n");
}

#[test]
fn a_save_still_waiting_when_the_event_loop_ends_is_written() {
    let Some(mut session) = Session::editing("main.rs", UNFORMATTED).with_server(NEVER_MS) else {
        return;
    };
    session.ex("w");
    finish(
        &mut session.editor,
        &mut session.modal,
        &session.config,
        &mut session.grid,
        &mut session.services,
    );
    assert_eq!(session.on_disk("main.rs"), format!("{NEW}{UNFORMATTED}"));
}

/// Opens `:q!`, then lets the parked save fail under it.
fn fail_under_a_command_line(session: &mut Session) {
    session.ex("w");
    make_readonly(session);
    type_ex_command(&mut session.modal, &mut session.editor, "q!");
    session.services.pending_save.as_mut().unwrap().deadline = Instant::now();
    assert_eq!(session.settle(), None);
}

#[test]
fn a_command_typed_over_a_failed_save_does_not_run() {
    let Some(mut session) = Session::editing("main.rs", UNFORMATTED).with_server(NEVER_MS) else {
        return;
    };
    fail_under_a_command_line(&mut session);

    assert_eq!(session.run(Action::SubmitCommand), Step::Stop);
    assert!(
        session.message().contains("read-only"),
        "{}",
        session.message()
    );
    assert!(session.modal.cmdline_snapshot().is_none());
    // Now that the error was read, the same command runs.
    assert_eq!(session.ex("q!"), Step::Exit(0));
}

#[test]
fn an_error_shown_by_leaving_the_command_line_does_not_stop_the_next_command() {
    let Some(mut session) = Session::editing("main.rs", UNFORMATTED).with_server(NEVER_MS) else {
        return;
    };
    fail_under_a_command_line(&mut session);

    assert_eq!(session.run(Action::CancelCommand), Step::Next);
    assert_eq!(session.run(Action::EnterCommand), Step::Next);
    session.run(Action::CommandInput('q'));
    session.run(Action::CommandInput('!'));
    assert_eq!(session.run(Action::SubmitCommand), Step::Exit(0));
}
