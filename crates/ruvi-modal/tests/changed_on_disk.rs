#![forbid(unsafe_code)]
//! Saving over a file that changed on disk since it was read asks first.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use ruvi_core::editor::EditorState;
use ruvi_modal::OverwriteAnswer::{Cancel, Overwrite, Skip};
use ruvi_modal::{
    DispatchOutcome, ExCommand, KeySequence, ModalEngine, ModalError, OverwriteAnswer, ScopeContext,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(1);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let name = format!("ruvi_changed_on_disk_{}_{id}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Session {
    dir: TempDir,
    editor: EditorState,
    modal: ModalEngine,
}

impl Session {
    /// Opens each of `names`, holding its own name, and edits it. The last
    /// one stays active.
    fn edited(names: &[&str]) -> Self {
        let mut session = Self {
            dir: TempDir::new(),
            editor: EditorState::new(),
            modal: ModalEngine::new(),
        };
        for name in names {
            let path = session.path(name);
            fs::write(&path, format!("{name}\n")).unwrap();
            session.editor.open_file(&path).unwrap();
            session.keys("Imine <Esc>").unwrap();
        }
        session
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap()
    }

    /// Writes `name` in place, as another editor or an agent does.
    fn change(&self, name: &str) {
        fs::write(self.path(name), "theirs\n").unwrap();
    }

    fn keys(&mut self, keys: &str) -> Result<DispatchOutcome, ModalError> {
        let mut last = Ok(DispatchOutcome::Continue);
        for &key in KeySequence::parse(keys).unwrap().as_slice() {
            let ctx = ScopeContext::new(self.editor.active_buffer_id());
            for action in self.modal.handle_key(key, &ctx) {
                last = self.modal.execute_action(action, &mut self.editor);
            }
        }
        last
    }

    fn answer(&mut self, answer: OverwriteAnswer) -> Result<DispatchOutcome, ModalError> {
        self.modal.execute_action(
            ruvi_modal::Action::RunEx(ExCommand::AnswerOverwrite(answer)),
            &mut self.editor,
        )
    }

    fn asked(&self) -> Option<String> {
        self.modal
            .overwrite_question()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
    }
}

#[test]
fn every_way_of_writing_asks_before_replacing_a_changed_file() {
    for command in [":w<CR>", ":wq<CR>", ":x<CR>", ":wa<CR>", ":wqa<CR>"] {
        let mut s = Session::edited(&["a"]);
        s.change("a");
        assert!(s.keys(command).is_err(), "{command}");
        assert_eq!(s.asked().as_deref(), Some("a"), "{command}");
        assert_eq!(s.read("a"), "theirs\n", "{command}");
    }
}

#[test]
fn yes_writes_and_finishes_the_command() {
    for (command, outcome) in [
        (":w<CR>", DispatchOutcome::Continue),
        (":wq<CR>", DispatchOutcome::Quit),
        (":wqa<CR>", DispatchOutcome::Quit),
    ] {
        let mut s = Session::edited(&["a"]);
        s.change("a");
        let _ = s.keys(command);
        assert_eq!(s.answer(Overwrite).unwrap(), outcome, "{command}");
        assert_eq!(s.read("a"), "mine a\n", "{command}");
        assert_eq!(s.asked(), None);
    }
}

#[test]
fn cancel_keeps_the_file_and_the_edits() {
    let mut s = Session::edited(&["a"]);
    s.change("a");
    let _ = s.keys(":wq<CR>");
    assert_eq!(s.answer(Cancel).unwrap(), DispatchOutcome::Continue);
    assert_eq!(s.read("a"), "theirs\n");
    assert!(s.editor.active_buffer().is_dirty());
    assert_eq!(s.asked(), None);
}

#[test]
fn write_all_saves_the_others_and_asks_about_each_changed_one() {
    let mut s = Session::edited(&["a", "b", "c"]);
    s.change("a");
    s.change("b");
    let _ = s.keys(":wqa<CR>");
    assert_eq!(s.read("c"), "mine c\n");
    assert_eq!(s.asked().as_deref(), Some("a"));
    assert!(s.modal.overwrite_has_more(&s.editor));
    let _ = s.answer(Skip);
    assert!(!s.modal.overwrite_has_more(&s.editor));
    assert_eq!(s.asked().as_deref(), Some("b"));
    assert_eq!(s.answer(Overwrite).unwrap(), DispatchOutcome::Continue);
    assert_eq!(s.asked(), None);
    assert_eq!(s.read("a"), "theirs\n");
    assert_eq!(s.read("b"), "mine b\n");
}

#[test]
fn cancel_stops_asking_about_the_other_files() {
    let mut s = Session::edited(&["a", "b"]);
    s.change("a");
    s.change("b");
    let _ = s.keys(":wqa<CR>");
    assert!(s.modal.overwrite_has_more(&s.editor));
    assert_eq!(s.answer(Cancel).unwrap(), DispatchOutcome::Continue);
    assert_eq!(s.asked(), None);
    assert_eq!(s.read("a"), "theirs\n");
    assert_eq!(s.read("b"), "theirs\n");
}

#[test]
fn a_second_change_while_asking_asks_again() {
    let mut s = Session::edited(&["a"]);
    s.change("a");
    let _ = s.keys(":w<CR>");
    fs::write(s.path("a"), "newer\n").unwrap();
    assert!(s.answer(Overwrite).is_err());
    assert_eq!(s.read("a"), "newer\n");
    assert_eq!(s.asked().as_deref(), Some("a"));
}

#[test]
fn confirm_save_asks_and_then_finishes() {
    let mut s = Session::edited(&["a"]);
    s.change("a");
    let _ = s.keys(":confirm q<CR>");
    let _ = s.keys("y");
    assert_eq!(s.asked().as_deref(), Some("a"));
    assert_eq!(s.answer(Overwrite).unwrap(), DispatchOutcome::Quit);
    assert_eq!(s.read("a"), "mine a\n");
}

#[test]
fn force_write_does_not_ask() {
    let mut s = Session::edited(&["a"]);
    s.change("a");
    s.keys(":w!<CR>").unwrap();
    assert_eq!(s.asked(), None);
    assert_eq!(s.read("a"), "mine a\n");
}

#[test]
fn the_same_text_written_again_and_a_deleted_file_save_without_asking() {
    let mut s = Session::edited(&["a"]);
    fs::write(s.path("a"), "a\n").unwrap();
    s.keys(":w<CR>").unwrap();
    assert_eq!(s.read("a"), "mine a\n");

    s.keys("Imore <Esc>").unwrap();
    fs::remove_file(s.path("a")).unwrap();
    s.keys(":w<CR>").unwrap();
    assert_eq!(s.asked(), None);
}

#[test]
fn a_file_created_after_a_new_buffer_opened_is_not_replaced_silently() {
    let mut s = Session::edited(&[]);
    s.editor.open_file(&s.path("new")).unwrap();
    s.keys("Imine<Esc>").unwrap();
    s.change("new");
    assert!(s.keys(":w<CR>").is_err());
    assert_eq!(s.asked().as_deref(), Some("new"));
    assert_eq!(s.read("new"), "theirs\n");
}

#[test]
fn writing_to_another_existing_file_needs_a_bang() {
    let mut s = Session::edited(&["a"]);
    s.change("other");
    let command = format!(":w {}<CR>", s.path("other").display());
    let err = s.keys(&command).unwrap_err().to_string();
    assert!(
        err.contains("E13: File exists (add ! to override)"),
        "{err}"
    );
    assert_eq!(s.asked(), None);
    assert_eq!(s.read("other"), "theirs\n");
    assert_eq!(s.editor.active_buffer().path(), Some(&s.path("a")));
    assert!(s.editor.active_buffer().is_dirty());

    s.keys(&command.replacen(":w", ":w!", 1)).unwrap();
    assert_eq!(s.read("other"), "mine a\n");
}

#[test]
fn a_buffer_without_a_name_does_not_replace_a_file_either() {
    let mut s = Session::edited(&[]);
    s.change("other");
    s.keys("Imine<Esc>").unwrap();
    let command = format!(":w {}<CR>", s.path("other").display());
    assert!(s.keys(&command).is_err());
    assert_eq!(s.read("other"), "theirs\n");
    assert_eq!(s.editor.active_buffer().path(), None);
}

#[test]
fn writing_to_the_own_file_by_name_needs_no_bang() {
    let mut s = Session::edited(&["a"]);
    let command = format!(":w {}<CR>", s.path("a").display());
    s.keys(&command).unwrap();
    assert_eq!(s.read("a"), "mine a\n");
}

#[test]
fn writing_to_another_name_leaves_the_buffer_on_its_file() {
    for command in [":w", ":w!"] {
        let mut s = Session::edited(&["a"]);
        let copy = s.path("copy");
        s.keys(&format!("{command} {}<CR>", copy.display()))
            .unwrap();
        assert_eq!(s.read("copy"), "mine a\n", "{command}");
        assert_eq!(s.read("a"), "a\n", "{command}");
        assert_eq!(s.editor.active_buffer().path(), Some(&s.path("a")));
        assert!(s.editor.active_buffer().is_dirty(), "{command}");

        s.keys("Imore <Esc>:w<CR>").unwrap();
        assert_eq!(s.read("a"), "more mine a\n", "{command}");
        assert_eq!(s.read("copy"), "mine a\n", "{command}");
    }
}

#[test]
fn a_buffer_without_a_name_takes_the_one_it_is_written_to() {
    let mut s = Session::edited(&[]);
    s.keys("Imine<Esc>").unwrap();
    s.keys(&format!(":w {}<CR>", s.path("new").display()))
        .unwrap();
    assert_eq!(s.editor.active_buffer().path(), Some(&s.path("new")));
    assert!(!s.editor.active_buffer().is_dirty());
}

#[test]
fn a_file_open_in_another_buffer_is_not_written_over() {
    for command in [":w", ":w!"] {
        let mut s = Session::edited(&["b", "a"]);
        let err = s
            .keys(&format!("{command} {}<CR>", s.path("b").display()))
            .unwrap_err()
            .to_string();
        assert!(err.contains("E139"), "{command}: {err}");
        assert_eq!(s.read("b"), "b\n", "{command}");
    }
}

#[cfg(unix)]
#[test]
fn writing_to_another_name_of_the_own_file_writes_the_own_file() {
    let mut s = Session::edited(&["a"]);
    fs::hard_link(s.path("a"), s.path("hard")).unwrap();
    s.keys(&format!(":w {}<CR>", s.path("hard").display()))
        .unwrap();
    assert_eq!(s.read("a"), "mine a\n");
    assert_eq!(s.editor.active_buffer().path(), Some(&s.path("a")));
    assert!(!s.editor.active_buffer().is_dirty());
}
