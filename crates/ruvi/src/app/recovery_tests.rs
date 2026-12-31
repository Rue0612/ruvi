use std::sync::mpsc;

use ruvi_core::persistence::{current_hostname, write_recovery_record};
use tempfile::{TempDir, tempdir};

use super::*;

/// A process number no system gives out.
const DEAD_PID: u32 = i32::MAX as u32;

struct Fixture {
    dir: TempDir,
    file: PathBuf,
    editor: EditorState,
    recovery: Recovery,
    start: Instant,
}

impl Fixture {
    fn new(text: &str) -> Self {
        let dir = tempdir().unwrap();
        let file = dir.path().join("notes.txt");
        std::fs::write(&file, text).unwrap();
        let mut editor = EditorState::new();
        editor.open_file(&file).unwrap();
        let recovery = Recovery::new(Some(dir.path().join("recovery")), mpsc::sync_channel(8).0);
        let mut fixture = Self {
            dir,
            file,
            editor,
            recovery,
            start: Instant::now(),
        };
        fixture.sync(Duration::ZERO);
        fixture
    }

    fn type_text(&mut self, text: &str) {
        let end = ByteIdx(self.editor.active_buffer().len_bytes());
        let edit = Edit::new(end, end, text);
        let changes = ChangeSet::single(edit, self.editor.active_buffer().rope()).unwrap();
        let tx = Transaction::new(changes, None, None, None, TxOrigin::User);
        self.editor.commit_active(tx).unwrap();
    }

    /// Runs one step of the event loop, `after` the start, and waits for the disk.
    fn sync(&mut self, after: Duration) {
        self.recovery.sync(&self.editor, true, self.start + after);
        self.recovery.writer.flush();
    }

    fn copies(&self, file: &Path) -> Vec<RecoveryRecord> {
        recovery_copies_of(&self.dir.path().join("recovery"), file)
            .unwrap()
            .iter()
            .map(|copy| read_recovery_record(copy).unwrap().0)
            .collect()
    }

    /// Leaves a copy with `content`, written by `pid` over `base`.
    fn leave_copy(&self, content: &str, base: &str, pid: u32, hostname: &str, secs: u64) {
        let record = RecoveryRecord {
            target_path: self.file.clone(),
            pid,
            hostname: hostname.to_owned(),
            timestamp_unix_secs: secs,
            base_sha256: rope_sha256(&Rope::from_str(base)),
            modified: true,
            content: content.to_owned(),
            cursor_char: 3,
        };
        let copy = new_recovery_path(&self.dir.path().join("recovery"), &self.file);
        write_recovery_record(&copy, &record).unwrap();
    }

    fn open_question(&mut self) -> Option<DialogSnapshot> {
        let id = self.editor.active_buffer_id();
        let buffer = self.editor.buffer(id).unwrap();
        assert_eq!(self.recovery.file_opened(id, &self.file, buffer), None);
        self.recovery.next_question(&self.editor)
    }

    fn text(&self) -> String {
        self.editor.active_buffer().rope().to_string()
    }
}

/// Regression: a terminal that closed lost what was typed since the last copy.
#[test]
fn a_ruvi_that_has_to_end_writes_the_copies_at_once() {
    let mut f = Fixture::new("one\n");
    f.type_text("two\n");
    f.sync(Duration::ZERO);
    assert_eq!(f.copies(&f.file).len(), 0);

    f.recovery.write_now(&f.editor, true);
    let copies = f.copies(&f.file);
    assert_eq!(copies.len(), 1);
    assert_eq!(copies[0].content, "one\ntwo\n");
}

/// Regression: nothing ever wrote the copies, so a crash lost the changes.
#[test]
fn unsaved_changes_are_copied_after_the_delay() {
    let mut f = Fixture::new("one\n");
    assert_eq!(f.recovery.wait(f.start), None, "an idle editor never wakes");

    f.type_text("two\n");
    f.sync(Duration::ZERO);
    assert_eq!(f.recovery.wait(f.start), Some(WRITE_DELAY));
    assert_eq!(f.copies(&f.file).len(), 0);

    // Typing on does not push the copy further away.
    f.type_text("three\n");
    f.sync(WRITE_DELAY);
    let copies = f.copies(&f.file);
    assert_eq!(copies.len(), 1);
    assert_eq!(copies[0].content, "one\ntwo\nthree\n");
    assert_eq!(copies[0].base_sha256, rope_sha256(&Rope::from_str("one\n")));
    assert_eq!(f.recovery.wait(f.start), None);

    f.type_text("four\n");
    f.sync(WRITE_DELAY);
    f.sync(WRITE_DELAY * 2);
    let copies = f.copies(&f.file);
    assert_eq!(copies.len(), 1, "a file has one copy per session");
    assert_eq!(copies[0].content, "one\ntwo\nthree\nfour\n");
}

#[test]
fn writing_to_another_name_keeps_the_copy() {
    let mut f = Fixture::new("one\n");
    f.type_text("two\n");
    f.sync(Duration::ZERO);
    f.sync(WRITE_DELAY);
    let other = f.file.with_file_name("other.txt");
    f.editor.save_active(Some(&other), false).unwrap();
    f.sync(WRITE_DELAY * 2);
    let copies = f.copies(&f.file);
    assert_eq!(copies.len(), 1);
    assert_eq!(copies[0].content, "one\ntwo\n");
}

/// Something the user does to unsaved changes.
type Way<'a> = &'a dyn Fn(&mut Fixture);

#[test]
fn saving_undoing_closing_and_quitting_remove_the_copy() {
    let undo = |f: &mut Fixture| {
        let id = f.editor.active_buffer_id();
        f.editor.buffer_mut(id).unwrap().undo().unwrap();
    };
    let save = |f: &mut Fixture| {
        f.editor.save_active(None, false).unwrap();
    };
    let close = |f: &mut Fixture| {
        let id = f.editor.active_buffer_id();
        f.editor.close_file(id);
    };
    let quit = |f: &mut Fixture| f.recovery.finish();
    let ways: [(&str, Way<'_>); 4] = [
        ("undo", &undo),
        ("save", &save),
        ("close", &close),
        ("quit", &quit),
    ];
    for (name, way) in ways {
        let mut f = Fixture::new("one\n");
        f.type_text("two\n");
        f.sync(Duration::ZERO);
        f.sync(WRITE_DELAY);
        assert_eq!(f.copies(&f.file).len(), 1, "{name}");
        way(&mut f);
        if name != "quit" {
            f.sync(WRITE_DELAY);
        }
        assert!(f.copies(&f.file).is_empty(), "{name}");
    }
}

#[test]
fn a_renamed_file_takes_its_copy_along() {
    let mut f = Fixture::new("one\n");
    f.type_text("two\n");
    f.sync(Duration::ZERO);
    f.sync(WRITE_DELAY);
    let renamed = f.dir.path().join("renamed.txt");
    std::fs::rename(&f.file, &renamed).unwrap();
    f.editor.rename_open_buffer_path(&f.file, &renamed);
    f.sync(WRITE_DELAY);
    f.sync(WRITE_DELAY * 2);
    assert_eq!(f.copies(&f.file).len(), 0);
    assert_eq!(f.copies(&renamed)[0].content, "one\ntwo\n");
}

#[test]
fn turned_off_writes_nothing() {
    let mut f = Fixture::new("one\n");
    f.type_text("two\n");
    f.recovery.sync(&f.editor, false, f.start);
    assert_eq!(f.recovery.wait(f.start), None);
}

#[test]
fn recovering_can_be_undone_and_keeps_the_copy_until_saved() {
    let mut f = Fixture::new("one\n");
    f.leave_copy("older\n", "one\n", DEAD_PID, &current_hostname(), 1);
    f.leave_copy("one\nlost\n", "one\n", DEAD_PID, &current_hostname(), 2);
    let dialog = f.open_question().expect("a question");
    assert_eq!(dialog.body.len(), 1, "nothing else to warn about");

    f.recovery.answer(RECOVER_CHOICE, &mut f.editor);
    assert_eq!(f.text(), "one\nlost\n");
    assert_eq!(f.editor.cursor(), CharIdx(3));
    assert!(f.editor.active_buffer().is_dirty());
    f.sync(Duration::ZERO);
    f.sync(WRITE_DELAY);
    let mut copies = f.copies(&f.file);
    copies.sort_by_key(|copy| copy.timestamp_unix_secs);
    assert_eq!(copies.len(), 2, "the older copy waits for its own question");
    assert_eq!(copies[1].pid, std::process::id(), "the copy is ours now");
    assert_eq!(copies[1].content, "one\nlost\n");

    let id = f.editor.active_buffer_id();
    f.editor.buffer_mut(id).unwrap().undo().unwrap();
    assert_eq!(f.text(), "one\n");
}

#[test]
fn the_other_answers_leave_the_file_as_it_is() {
    for (choice, read_only, left) in [
        (READ_ONLY_CHOICE, true, 1),
        (EDIT_ANYWAY_CHOICE, false, 1),
        (DELETE_CHOICE, false, 0),
    ] {
        let mut f = Fixture::new("one\n");
        f.leave_copy("lost\n", "one\n", DEAD_PID, &current_hostname(), 1);
        f.open_question().expect("a question");
        f.recovery.answer(choice, &mut f.editor);
        // Changes made and saved after the answer never touch the old copy.
        f.type_text("two\n");
        f.sync(Duration::ZERO);
        f.sync(WRITE_DELAY);
        f.editor.save_active(None, true).unwrap();
        f.sync(WRITE_DELAY);
        assert_eq!(f.text(), "one\ntwo\n");
        assert_eq!(f.copies(&f.file).len(), left);
        if read_only {
            let mut f = Fixture::new("one\n");
            f.leave_copy("lost\n", "one\n", DEAD_PID, &current_hostname(), 1);
            f.open_question().expect("a question");
            f.recovery.answer(choice, &mut f.editor);
            assert!(f.editor.active_buffer().readonly());
        }
    }
}

#[test]
fn the_question_warns_about_a_changed_file_and_another_computer() {
    let mut f = Fixture::new("one\n");
    f.leave_copy("lost\n", "before\n", 1, "other-host.example", 1);
    let dialog = f.open_question().expect("a question");
    assert_eq!(dialog.body.len(), 3, "{:?}", dialog.body);

    // The copy may be in use there, so recovering does not take it over.
    f.recovery.answer(RECOVER_CHOICE, &mut f.editor);
    f.recovery.finish();
    assert_eq!(f.copies(&f.file).len(), 1);
}

#[test]
fn a_copy_equal_to_the_file_goes_away_without_a_question() {
    let mut f = Fixture::new("one\n");
    f.leave_copy("one\n", "one\n", DEAD_PID, &current_hostname(), 1);
    assert_eq!(f.open_question(), None);
    f.recovery.writer.flush();
    assert_eq!(f.copies(&f.file).len(), 0);
}

#[test]
fn a_running_ruvi_is_named_instead_of_asked_about() {
    let mut f = Fixture::new("one\n");
    let pid = std::process::id();
    f.leave_copy("theirs\n", "one\n", pid, &current_hostname(), 1);
    let id = f.editor.active_buffer_id();
    let buffer = f.editor.buffer(id).unwrap();
    let message = f.recovery.file_opened(id, &f.file, buffer).unwrap();
    assert!(message.contains(&pid.to_string()), "{message}");
    assert_eq!(f.recovery.next_question(&f.editor), None);
    assert_eq!(f.copies(&f.file).len(), 1);
}

#[test]
fn a_failed_write_is_reported_once() {
    let mut f = Fixture::new("one\n");
    let (events, received) = mpsc::sync_channel(8);
    // A file where the folder should be.
    f.recovery = Recovery::new(Some(f.file.clone()), events);
    f.type_text("two\n");
    f.recovery.sync(&f.editor, true, f.start);
    f.recovery.sync(&f.editor, true, f.start + WRITE_DELAY);
    f.type_text("three\n");
    f.recovery.sync(&f.editor, true, f.start + WRITE_DELAY);
    f.recovery.sync(&f.editor, true, f.start + WRITE_DELAY * 2);
    f.recovery.writer.flush();
    let messages: Vec<_> = received.try_iter().collect();
    assert_eq!(messages.len(), 1);
    assert!(matches!(&messages[0], AppEvent::StatusMessage(_)));
}

#[test]
fn ages_use_the_largest_whole_unit() {
    assert_eq!(age(59), "less than a minute ago");
    assert_eq!(age(60), "1 minute ago");
    assert_eq!(age(7_200), "2 hours ago");
    assert_eq!(age(90_000), "1 day ago");
}

/// A refused close keeps the copy: the changes are still there.
#[test]
fn a_tab_that_does_not_close_keeps_its_copy() {
    let mut f = Fixture::new("one\n");
    f.editor.new_tab();
    f.editor.prev_tab();
    f.type_text("two\n");
    f.sync(Duration::ZERO);
    f.sync(WRITE_DELAY);
    assert!(f.editor.close_tab().is_err());
    f.sync(WRITE_DELAY);
    assert_eq!(f.copies(&f.file).len(), 1);
}
