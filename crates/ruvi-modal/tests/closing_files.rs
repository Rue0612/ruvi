#![forbid(unsafe_code)]
//! Closing a file with unsaved changes asks first (decision 0048), whatever
//! closes it, and each answer does only what it says.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::io::IoError;
use ruvi_core::placement::{WindowOpen, WindowPlacement};
use ruvi_modal::{
    Action, ConfirmChoice, DispatchOutcome, ExCommand, KeyCode, KeyModifiers, KeyPress,
    KeySequence, ModalEngine, ModalError, ScopeContext,
};

struct Rig {
    dir: PathBuf,
    engine: ModalEngine,
    editor: EditorState,
}

impl Rig {
    fn new(files: &[&str]) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let count = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("ruvi_closing_{}_{count}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut rig = Self {
            dir,
            engine: ModalEngine::new(),
            editor: EditorState::new(),
        };
        rig.editor
            .set_window_placement(WindowPlacement::uniform(WindowOpen::Split));
        for name in files {
            fs::write(rig.path(name), name).unwrap();
            let id = rig.editor.open_file(&rig.path(name)).unwrap();
            rig.editor.pin(id);
        }
        rig
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    fn keys(&mut self, keys: &str) {
        for &key in KeySequence::parse(keys).unwrap().as_slice() {
            let ctx = ScopeContext::new(self.editor.active_buffer_id());
            for action in self.engine.handle_key(key, &ctx) {
                let _ = self.engine.execute_action(action, &mut self.editor);
            }
        }
    }

    fn answer(&mut self, choice: ConfirmChoice) {
        let answer = Action::RunEx(ExCommand::AnswerConfirm(choice));
        let _ = self.engine.execute_action(answer, &mut self.editor);
    }

    fn asked_about(&self) -> Option<BufferId> {
        self.engine.save_question().and_then(|q| q.closing)
    }

    fn on_disk(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap()
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

const WAYS: [&str; 6] = [
    ":q<CR>",
    ":close<CR>",
    ":tabclose<CR>",
    ":bd<CR>",
    "<C-w>c",
    "<C-w>q",
];

#[test]
fn every_way_of_closing_asks_and_cancel_keeps_the_file() {
    for way in WAYS {
        let mut rig = Rig::new(&["a", "b"]);
        let b = rig.editor.active_buffer_id();
        rig.keys("A!<Esc>");
        rig.keys(way);
        assert_eq!(rig.asked_about(), Some(b), "{way}");
        rig.answer(ConfirmChoice::Cancel);
        assert_eq!(rig.editor.active_buffer_id(), b, "{way}");
        assert!(rig.editor.active_buffer().is_dirty(), "{way}");
        assert_eq!(rig.editor.tab_count(), 2, "{way}");
        assert_eq!(rig.on_disk("b"), "b", "{way}");
    }
}

/// A tab shows a count of errors in place of the dot of unsaved changes
/// (decision 0127), so closing it from the mouse has to ask from any tab.
#[test]
fn closing_a_tab_in_the_background_goes_there_and_asks() {
    let mut rig = Rig::new(&["a", "b"]);
    let (b, tab) = (rig.editor.active_buffer_id(), rig.editor.active_tab_id());
    rig.keys("A!<Esc>gT");
    assert_ne!(rig.editor.active_tab_id(), tab);
    rig.engine.close_tab(tab, &mut rig.editor).unwrap();
    assert_eq!(rig.asked_about(), Some(b));
    assert_eq!(rig.editor.active_tab_id(), tab);
    assert!(rig.editor.active_buffer().is_dirty());
}

#[test]
fn save_writes_only_that_file_and_closes_it() {
    for way in WAYS {
        let mut rig = Rig::new(&["a", "b"]);
        let b = rig.editor.active_buffer_id();
        rig.keys("gTA*<Esc>gtA!<Esc>");
        rig.keys(way);
        rig.answer(ConfirmChoice::Save);
        assert!(rig.editor.buffer(b).is_none(), "{way}");
        assert_eq!(rig.on_disk("b"), "b!", "{way}");
        assert_eq!(rig.on_disk("a"), "a", "{way}");
        assert!(rig.editor.active_buffer().is_dirty(), "{way}");
    }
}

#[test]
fn discard_drops_only_that_file() {
    for way in WAYS {
        let mut rig = Rig::new(&["a", "b"]);
        let b = rig.editor.active_buffer_id();
        rig.keys("gTA*<Esc>gtA!<Esc>");
        rig.keys(way);
        rig.answer(ConfirmChoice::Discard);
        assert!(rig.editor.buffer(b).is_none(), "{way}");
        assert_eq!(rig.on_disk("b"), "b", "{way}");
        assert!(rig.editor.active_buffer().is_dirty(), "{way}");
    }
}

#[test]
fn a_tab_with_two_unsaved_files_asks_about_each() {
    let mut rig = Rig::new(&["a", "b"]);
    fs::write(rig.path("c"), "c").unwrap();
    let c = rig.path("c");
    rig.keys("A!<Esc>");
    rig.keys(&format!(":vsplit {}<CR>A?<Esc>", c.display()));
    assert_eq!(rig.editor.active_tab_window_count(), 2);
    rig.keys(":tabclose<CR>");
    let first = rig.asked_about().unwrap();
    rig.answer(ConfirmChoice::Discard);
    let second = rig.asked_about().unwrap();
    assert_ne!(first, second);
    rig.answer(ConfirmChoice::Save);
    assert_eq!(rig.editor.tab_count(), 1);
    let saved = (rig.on_disk("b"), rig.on_disk("c"));
    assert!(
        saved == ("b!".to_owned(), "c".to_owned()) || saved == ("b".to_owned(), "c?".to_owned()),
        "{saved:?}"
    );
}

#[test]
fn a_file_without_a_name_is_not_lost_when_it_cannot_be_saved() {
    let mut rig = Rig::new(&["a"]);
    rig.keys(":tabnew<CR>inotes<Esc>:q<CR>");
    let notes = rig.asked_about().unwrap();
    rig.answer(ConfirmChoice::Save);
    assert_eq!(rig.editor.active_buffer_id(), notes);
    assert_eq!(rig.editor.active_buffer().rope().to_string(), "notes");
}

#[test]
fn the_answer_is_about_the_file_asked_even_if_the_user_was_moved() {
    let mut rig = Rig::new(&["a", "b"]);
    let b = rig.editor.active_buffer_id();
    rig.keys("A!<Esc>:tabclose<CR>");
    let first = rig.editor.tab_order()[0];
    rig.editor.switch_tab(first);
    rig.answer(ConfirmChoice::Save);
    assert_eq!(rig.on_disk("b"), "b!");
    assert!(rig.editor.buffer(b).is_none());
    assert_eq!(rig.editor.tab_order(), [first]);
}

#[test]
fn saving_a_file_that_changed_on_disk_still_asks() {
    let mut rig = Rig::new(&["a", "b"]);
    rig.keys("A!<Esc>");
    fs::write(rig.path("b"), "theirs").unwrap();
    rig.keys(":q<CR>");
    rig.answer(ConfirmChoice::Save);
    assert!(rig.engine.overwrite_question().is_some());
    assert_eq!(rig.on_disk("b"), "theirs");
    assert!(rig.editor.active_buffer().is_dirty());
}

#[test]
fn only_and_quit_with_force() {
    let mut rig = Rig::new(&["a", "b"]);
    fs::write(rig.path("c"), "c").unwrap();
    let c = rig.path("c");
    rig.keys(&format!("A!<Esc>:split {}<CR>:only<CR>", c.display()));
    assert_eq!(rig.editor.active_tab_window_count(), 2, "b is not saved");
    rig.keys("<C-w>w:q!<CR>");
    assert_eq!(rig.on_disk("b"), "b");
    assert_eq!(rig.editor.active_tab_window_count(), 1);
}

#[test]
fn bnext_and_bprevious_walk_the_tabs() {
    let mut rig = Rig::new(&["a", "b", "c"]);
    let name = |rig: &Rig| rig.editor.active_buffer().rope().to_string();
    rig.keys(":bn<CR>");
    assert_eq!(name(&rig), "a");
    rig.keys(":bp<CR>:bp<CR>");
    assert_eq!(name(&rig), "b");
    assert_eq!(rig.editor.tab_count(), 3);
}

#[test]
fn opening_from_a_file_with_unsaved_changes_does_not_ask() {
    let mut rig = Rig::new(&["a", "b"]);
    rig.engine.set_confirm_on_ex(true);
    let a = rig.path("a");
    rig.keys(&format!("A!<Esc>:e {}<CR>", a.display()));
    assert!(rig.engine.save_question().is_none());
    assert_eq!(rig.editor.active_buffer().path(), Some(&a));
    assert!(rig.editor.any_dirty());
}

#[test]
fn pin_and_its_key_keep_the_preview_tab() {
    for keys in [":pin<CR>", "<Space>k"] {
        let mut rig = Rig::new(&[]);
        fs::write(rig.path("a"), "a").unwrap();
        let id = rig.editor.open_file(&rig.path("a")).unwrap();
        assert!(rig.editor.is_preview(id), "{keys}");
        rig.keys(keys);
        assert!(!rig.editor.is_preview(id), "{keys}");
    }
}

#[test]
fn a_file_asked_for_in_a_new_tab_is_not_a_preview() {
    let mut rig = Rig::new(&[]);
    fs::write(rig.path("a"), "a").unwrap();
    rig.keys(&format!(":tabnew {}<CR>", rig.path("a").display()));
    assert!(!rig.editor.is_preview(rig.editor.active_buffer_id()));
}

/// Two changed files and a changed one that has no name, between them.
fn with_an_unnamed_change() -> Rig {
    let mut rig = Rig::new(&["a", "b"]);
    rig.keys("A!<Esc>");
    rig.editor.open_text("scratch", None);
    rig.keys("A!<Esc>");
    rig.editor.open_file(&rig.path("a")).unwrap();
    rig.keys("A!<Esc>");
    rig
}

fn run(rig: &mut Rig, command: ExCommand) -> Result<DispatchOutcome, ModalError> {
    rig.engine
        .execute_action(Action::RunEx(command), &mut rig.editor)
}

#[test]
fn saving_everything_tells_of_the_file_without_a_name() {
    for command in [ExCommand::WriteAll, ExCommand::WriteQuitAll] {
        let mut rig = with_an_unnamed_change();
        let result = run(&mut rig, command.clone());
        assert!(
            matches!(result, Err(ModalError::Io(IoError::NoFileName))),
            "{command:?}: {result:?}"
        );
        assert_eq!(rig.on_disk("a"), "a!", "{command:?}");
        assert_eq!(rig.on_disk("b"), "b!", "{command:?}");
        assert!(rig.editor.any_dirty(), "{command:?}");
    }
}

#[test]
fn one_key_does_not_discard_several_files() {
    let mut rig = Rig::new(&["a", "b"]);
    rig.engine.set_confirm_on_ex(true);
    rig.keys("A!<Esc>");
    rig.editor.open_file(&rig.path("a")).unwrap();
    rig.keys("A!<Esc>:qa<CR>");
    for key in ['d', 'n'] {
        let press = KeyPress::new(KeyCode::Char(key), KeyModifiers::default());
        let out = rig
            .engine
            .execute_action(Action::ConfirmKey(press), &mut rig.editor)
            .unwrap();
        assert_eq!(out, DispatchOutcome::Continue, "{key}");
        assert!(rig.engine.save_question().is_some(), "{key}");
    }
}
