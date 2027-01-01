#![forbid(unsafe_code)]
//! Which lines `:w !` and `!{motion}` give to a program, and what `:r` takes
//! from a file. `oracle/ex_cases/` compares the rest with Neovim.

use std::fs;

use ruvi_core::editor::{BufferId, EditorState};
use ruvi_modal::ex_run::{
    PROGRAM_OUTPUT_COMMAND, PROGRAM_START_COMMAND, ProgramEnd, ProgramOutput,
};
use ruvi_modal::{
    CommandId, DispatchOutcome, KeySequence, ModalEngine, ModalError, Mode, ScopeContext,
};
use tempfile::tempdir;

struct Session {
    editor: EditorState,
    modal: ModalEngine,
    /// The programs that ran, with the lines they got.
    ran: Vec<(String, String)>,
}

impl Session {
    fn new(text: &str) -> Self {
        let mut editor = EditorState::new();
        editor.open_text(text, None);
        Self {
            editor,
            modal: ModalEngine::new(),
            ran: Vec::new(),
        }
    }

    /// Sets `fixendofline`.
    fn saves_last_newline(&mut self, on: bool) {
        let id = self.editor.active_buffer_id();
        let buffer = self.editor.buffer_mut(id).unwrap();
        buffer.options_mut().insert_final_newline = on;
    }

    /// Types `keys`; every program prints `out`.
    fn keys(&mut self, keys: &str) -> Result<DispatchOutcome, ModalError> {
        let ctx = ScopeContext::new(BufferId(1));
        let mut outcome = Ok(DispatchOutcome::Continue);
        for &key in KeySequence::parse(keys).unwrap().as_slice() {
            for action in self.modal.handle_key(key, &ctx) {
                outcome = self.modal.execute_action(action, &mut self.editor);
                if outcome.as_ref().ok() != Some(&custom(PROGRAM_START_COMMAND)) {
                    continue;
                }
                let mut pending = self.modal.take_pending_program().expect("parked");
                let input = pending.take_input().unwrap_or_default();
                self.ran.push((pending.command().to_owned(), input));
                let output = ProgramOutput {
                    printed: b"out\n".to_vec(),
                    ended: ProgramEnd::Code(0),
                };
                outcome = self
                    .modal
                    .finish_program(pending, Ok(output), &mut self.editor);
            }
        }
        outcome
    }

    fn line(&self) -> String {
        self.modal.cmdline_snapshot().expect("still typing").text
    }

    fn text(&self) -> String {
        self.editor.active_buffer().rope().to_string()
    }

    /// The error that `keys` end with, which must leave the text.
    fn refused(&mut self, keys: &str) -> String {
        let before = self.text();
        let error = self.keys(keys).unwrap_err().to_string();
        assert_eq!(self.text(), before, "{keys}");
        error
    }
}

fn custom(id: &str) -> DispatchOutcome {
    DispatchOutcome::Custom(CommandId::new(id))
}

#[test]
fn write_gives_lines_to_a_program_and_shows_what_it_prints() {
    for (line, want) in [
        ("w !x", "a\nb\nc\n"),
        ("2w !x", "b\n"),
        ("2,$w !x", "b\nc\n"),
        ("w! !x", "a\nb\nc\n"),
        ("w!!x", "a\nb\nc\n"),
    ] {
        for text in ["a\nb\nc", "a\nb\nc\n"] {
            let mut session = Session::new(text);
            session.saves_last_newline(true);
            let outcome = session.keys(&format!(":{line}<CR>")).unwrap();
            assert_eq!(outcome, custom(PROGRAM_OUTPUT_COMMAND), ":{line}");
            assert_eq!(session.ran, [("x".to_owned(), want.to_owned())], ":{line}");
            assert_eq!(session.text(), text);
            assert!(!session.editor.any_dirty());
        }
    }
}

/// The program gets the last newline that a save would write (decision 0112).
#[test]
fn write_adds_the_last_newline_only_when_a_save_does() {
    for (text, keys, want) in [
        ("a\nb", ":w !x<CR>", "a\nb"),
        ("a\nb", ":1w !x<CR>", "a\n"),
        ("a\nb\n", ":w !x<CR>", "a\nb\n"),
        ("", ":w !x<CR>", "\n"),
    ] {
        let mut session = Session::new(text);
        session.saves_last_newline(false);
        session.keys(keys).unwrap();
        assert_eq!(session.ran[0].1, want, "{text:?} {keys}");
    }
}

/// A view changes nothing, so its text may go to a program, but not come back.
#[test]
fn a_read_only_view_can_be_written_but_not_filtered_or_read_into() {
    let mut session = Session::new("a");
    let id = session.editor.active_buffer_id();
    session.editor.set_scratch(id);
    session.keys(":w !x<CR>").unwrap();
    assert_eq!(session.ran.len(), 1);
    for keys in ["!!", "V!", "<Esc>:r Cargo.toml<CR>"] {
        assert!(session.refused(keys).contains("E21"), "{keys}");
        assert_eq!(session.modal.mode(), Mode::Normal, "{keys}");
    }
}

#[test]
fn the_operator_writes_its_lines_and_waits_for_the_program() {
    for (keys, line) in [
        ("!!", ".!"),
        ("!j", ".,.+1!"),
        ("2!!", ".,.+1!"),
        ("!G", ".,$!"),
        ("G!gg", ".,$!"),
        ("vj!", "'<,'>!"),
    ] {
        let mut session = Session::new("a\nb\nc\n");
        session.keys(keys).unwrap();
        assert_eq!(session.line(), line, "{keys}");
        assert_eq!(session.ran, [], "{keys}");
        assert!(
            session
                .keys("<CR>")
                .unwrap_err()
                .to_string()
                .contains("E471")
        );
    }
}

/// Decision 0105: only a line that is typed and confirmed runs a program.
#[test]
fn a_dot_runs_no_program_and_nothing_older() {
    for keys in ["x!!y<CR>", "xV!y<CR>", "x!!<Esc>"] {
        let mut session = Session::new("abc\nb\n");
        session.keys(keys).unwrap();
        let ran = session.ran.len();
        for dot in [".", "3.", ":norm .<CR>"] {
            let told = session.refused(dot);
            assert!(told.contains("runs no program"), "{keys}{dot}: {told}");
        }
        assert_eq!(session.ran.len(), ran, "{keys}");
        session.keys("x").unwrap();
        session.keys(".").unwrap();
    }
}

#[test]
fn only_a_plain_text_file_is_read() {
    let folder = tempdir().unwrap();
    let path = |name: &str| folder.path().join(name);
    fs::write(path("latin1"), b"caf\xe9\n").unwrap();
    fs::write(path("binary"), b"a\0b\n").unwrap();
    let big = fs::File::create(path("big")).unwrap();
    big.set_len(ruvi_core::io::MAX_NORMAL_FILE_BYTES + 1)
        .unwrap();
    let mut session = Session::new("a\n");
    for (name, why) in [
        ("latin1", "not a text file"),
        ("binary", "not a text file"),
        ("big", "too big"),
        ("", "not a plain file"),
    ] {
        let told = session.refused(&format!(":r {}<CR>", path(name).display()));
        assert!(told.contains(why), "{name}: {told}");
    }
    #[cfg(unix)]
    {
        // Nothing writes to it, so reading it would never end.
        let pipe = path("pipe");
        let made = std::process::Command::new("mkfifo").arg(&pipe).status();
        assert!(made.unwrap().success());
        let told = session.refused(&format!(":r {}<CR>", pipe.display()));
        assert!(told.contains("not a plain file"), "{told}");
    }
}

#[test]
fn read_alone_takes_the_file_as_it_is_on_disk() {
    let folder = tempdir().unwrap();
    let path = folder.path().join("a.txt");
    fs::write(&path, "one\ntwo\n").unwrap();
    let mut session = Session::new("");
    session.editor.open_file(&path).unwrap();
    session.keys("ddG:r<CR>").unwrap();
    assert_eq!(session.text(), "two\none\ntwo\n");
    let told = session.modal.status_message().unwrap();
    assert!(told.ends_with("a.txt\" 2L, 8B"), "{told}");
}
