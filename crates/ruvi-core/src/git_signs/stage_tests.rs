//! Staging, undoing it and resetting, each in a repository of its own.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use tempfile::TempDir;

use super::GitSign::{Add, Change, Untracked};
use super::tests::{Rig, git, repository};
use super::{GitPick, GitSign};
use crate::coords::{ByteIdx, CharIdx};
use crate::editor::FloatInk;
use crate::tx::{ChangeSet, Edit, Transaction, TxOrigin};

const FILE: &str = "f.txt";
const FIVE: &str = "one\ntwo\nthree\nfour\nfive\n";
const EDITED: &str = "ONE\ntwo\nthree\nnew\nfour\nFIVE\n";
const WAIT: Duration = Duration::from_secs(10);

/// What `git` prints, byte for byte.
fn told(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(["-c", "core.fsmonitor=false"])
        .args(args)
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap()
}

fn staged(dir: &Path) -> String {
    told(dir, &["cat-file", "blob", ":f.txt"])
}

/// A repository with `committed`, and its file open with `text` on disk.
fn opened(committed: &str, text: &str) -> (TempDir, PathBuf, Rig) {
    let dir = repository(FILE, committed);
    let path = dir.path().join(FILE);
    fs::write(&path, text).unwrap();
    let mut rig = Rig::open(&path);
    rig.rows();
    (dir, path, rig)
}

impl Rig {
    /// Waits for the message of a command and the marks after it.
    fn message(&mut self) -> String {
        let end = Instant::now() + WAIT;
        while Instant::now() < end {
            self.worker.sync(&mut self.editor, true, false);
            if let Some(message) = self.worker.take_message() {
                return message;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!("no message");
    }

    fn stage(&mut self, pick: GitPick) -> String {
        let refused = self.worker.stage(&self.editor, pick);
        refused.unwrap_or_else(|| self.message())
    }

    fn undo_stage(&mut self) -> String {
        let refused = self.worker.undo_stage(&self.editor);
        refused.unwrap_or_else(|| self.message())
    }

    /// Waits until the signs are `rows`.
    fn shows(&mut self, rows: &[(usize, GitSign)]) {
        let end = Instant::now() + WAIT;
        loop {
            self.worker.sync(&mut self.editor, true, false);
            let now: Vec<_> = self.marks().signs.into_iter().collect();
            if now == rows {
                return;
            }
            assert!(Instant::now() < end, "{now:?} is not {rows:?}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn text(&self) -> String {
        self.editor.active_buffer().rope().to_string()
    }

    fn insert(&mut self, at: usize, text: &str) {
        let rope = self.editor.active_buffer().rope().clone();
        let edit = Edit::new(ByteIdx(at), ByteIdx(at), text);
        let changes = ChangeSet::single(edit, &rope).unwrap();
        let tx = Transaction::new(changes, None, None, None, TxOrigin::User);
        self.editor.commit_active(tx).unwrap();
    }
}

#[test]
fn staging_moves_one_change_to_the_index_and_undo_takes_it_back() {
    let (dir, path, mut rig) = opened(FIVE, EDITED);
    assert_eq!(rig.stage(GitPick::Hunk(3)), "1 change staged");
    assert_eq!(staged(dir.path()), "one\ntwo\nthree\nnew\nfour\nfive\n");
    rig.shows(&[(0, Change), (5, Change)]);
    assert_eq!(rig.stage(GitPick::All), "2 changes staged");
    assert_eq!(staged(dir.path()), EDITED);
    rig.shows(&[]);

    assert_eq!(rig.undo_stage(), "2 changes no longer staged");
    assert_eq!(staged(dir.path()), "one\ntwo\nthree\nnew\nfour\nfive\n");
    assert_eq!(rig.undo_stage(), "1 change no longer staged");
    assert_eq!(staged(dir.path()), FIVE);
    rig.shows(&[(0, Change), (3, Add), (5, Change)]);
    assert_eq!(rig.undo_stage(), "Nothing staged here to undo");
    // None of it touched the file.
    assert_eq!(fs::read_to_string(&path).unwrap(), EDITED);
    assert_eq!(rig.text(), EDITED);
}

#[test]
fn a_row_with_no_change_stages_nothing() {
    let (dir, _, mut rig) = opened(FIVE, EDITED);
    assert!(rig.stage(GitPick::Hunk(1)).starts_with("No Git change"));
    assert!(rig.stage(GitPick::Rows(1, 2)).starts_with("No Git change"));
    assert_eq!(staged(dir.path()), FIVE);
}

#[test]
fn unsaved_text_is_staged_as_it_is_on_screen() {
    let (dir, path, mut rig) = opened(FIVE, EDITED);
    rig.insert(0, "zero\n");
    // The signs of this text are not back yet, and the command still counts
    // from the text on screen.
    assert_eq!(rig.stage(GitPick::Hunk(0)), "1 change staged");
    let now = staged(dir.path());
    assert_eq!(now, "zero\nONE\ntwo\nthree\nfour\nfive\n");
    assert_eq!(fs::read_to_string(&path).unwrap(), EDITED);
}

#[test]
fn only_the_chosen_rows_of_a_change_are_staged() {
    let (dir, _, mut rig) = opened("a\nb\nc\nd\n", "a\nB\nC\nX\nY\nd\n");
    rig.stage(GitPick::Rows(2, 2));
    assert_eq!(staged(dir.path()), "a\nb\nC\nd\n");
    rig.undo_stage();
    rig.stage(GitPick::Rows(4, 5));
    assert_eq!(staged(dir.path()), "a\nb\nc\nY\nd\n");
    rig.undo_stage();
    rig.stage(GitPick::Rows(0, 1));
    assert_eq!(staged(dir.path()), "a\nB\nc\nd\n");
}

#[test]
fn deleted_lines_are_staged_from_the_row_with_the_sign() {
    let (dir, _, mut rig) = opened(FIVE, "two\nthree\nfive\n");
    rig.stage(GitPick::Hunk(1));
    assert_eq!(staged(dir.path()), "one\ntwo\nthree\nfive\n");
    rig.stage(GitPick::Hunk(0));
    assert_eq!(staged(dir.path()), "two\nthree\nfive\n");
}

#[test]
fn line_breaks_and_the_end_of_the_file_stay_as_the_index_has_them() {
    for (committed, text, row, wanted) in [
        ("\u{feff}a\r\nb\r\n", "A\nb\n", 0, "\u{feff}A\r\nb\r\n"),
        ("a\nb\n", "a\r\nB\r\n", 1, "a\nB\n"),
        ("a\nb", "a\nb\nc\n", 1, "a\nb\nc\n"),
        ("a\nb\n", "a\nb\nc", 2, "a\nb\nc"),
        ("a\nb\n", "a\nb", 1, "a\nb"),
        ("a\r\nb\nc\n", "a\r\nb\nC\n", 2, "a\r\nb\nC\n"),
    ] {
        let (dir, _, mut rig) = opened(committed, text);
        rig.stage(GitPick::Hunk(row));
        assert_eq!(staged(dir.path()), wanted, "{committed:?} {text:?}");
    }
    // A part of the change at the end of a file with no last line break.
    let (dir, _, mut rig) = opened("a\nb", "a\nX\nY");
    rig.stage(GitPick::Rows(1, 1));
    assert_eq!(staged(dir.path()), "a\nX\n");
}

#[test]
fn a_new_file_is_added_and_undo_removes_it_from_the_index_only() {
    let dir = repository(FILE, FIVE);
    let names = ["a \"b\"\t\u{e9}*.txt", "-c", "empty"];
    fs::create_dir(dir.path().join("sub")).unwrap();
    for name in names {
        let path = dir.path().join("sub").join(name);
        let text = if name == "empty" { "" } else { "x\r\ny\r\n" };
        fs::write(&path, text).unwrap();
        let mut rig = Rig::open(&path);
        rig.worker.sync(&mut rig.editor, true, false);
        assert_eq!(rig.stage(GitPick::All), "1 change staged", "{name}");
        let listed = told(dir.path(), &["ls-files", "-z", "sub"]);
        assert_eq!(listed, format!("sub/{name}\0"));
        // The same object `git add` makes.
        let object = told(&dir.path().join("sub"), &["hash-object", "--", name]);
        let entry = told(dir.path(), &["ls-files", "-s", "sub"]);
        assert!(entry.contains(object.trim()), "{entry} {object}");
        assert_eq!(rig.undo_stage(), "1 change no longer staged");
        assert_eq!(told(dir.path(), &["ls-files", "sub"]), "");
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
    }
}

#[test]
fn a_new_file_gets_the_line_breaks_git_would_give_it() {
    let dir = repository(FILE, FIVE);
    let path = dir.path().join("new");
    fs::write(&path, "x\r\ny\r\n").unwrap();
    git(dir.path(), &["config", "core.autocrlf", "true"]);
    let mut rig = Rig::open(&path);
    rig.shows(&[(0, Untracked), (1, Untracked)]);
    rig.stage(GitPick::All);
    assert_eq!(told(dir.path(), &["cat-file", "blob", ":new"]), "x\ny\n");
    rig.shows(&[]);
}

#[cfg(unix)]
#[test]
fn the_mode_of_a_program_is_kept() {
    use std::os::unix::fs::PermissionsExt;

    let dir = repository(FILE, FIVE);
    let path = dir.path().join("run.sh");
    fs::write(&path, "a\n").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    let mut rig = Rig::open(&path);
    rig.shows(&[(0, Untracked)]);
    rig.stage(GitPick::All);
    rig.insert(0, "b\n");
    rig.stage(GitPick::All);
    let entry = told(dir.path(), &["ls-files", "-s", "run.sh"]);
    assert!(entry.starts_with("100755 "), "{entry}");
    assert_eq!(told(dir.path(), &["cat-file", "blob", ":run.sh"]), "b\na\n");
}

/// What someone else staged is never replaced, nor what `u` would bring back.
#[test]
fn an_index_that_changed_meanwhile_is_left_alone() {
    let (dir, path, mut rig) = opened(FIVE, EDITED);
    let theirs = "from another program\n";
    let add = |text: &str| {
        fs::write(&path, text).unwrap();
        git(dir.path(), &["add", FILE]);
        fs::write(&path, EDITED).unwrap();
    };
    add(theirs);
    assert!(rig.stage(GitPick::Hunk(0)).contains("index changed"));
    assert_eq!(staged(dir.path()), theirs);

    // The signs now show the new index, so the next try works.
    assert_eq!(rig.stage(GitPick::All), "1 change staged");
    assert_eq!(staged(dir.path()), EDITED);
    add(theirs);
    let refused = rig.undo_stage();
    assert!(refused.contains("does not match"), "{refused}");
    assert_eq!(staged(dir.path()), theirs);

    // `git` itself is writing the index.
    let lock = dir.path().join(".git/index.lock");
    fs::write(&lock, "").unwrap();
    let refused = rig.stage(GitPick::All);
    assert!(refused.contains("index.lock"), "{refused}");
    fs::remove_file(lock).unwrap();
    assert_eq!(staged(dir.path()), theirs);
}

#[test]
fn what_was_committed_is_not_undone() {
    let (dir, _, mut rig) = opened(FIVE, EDITED);
    rig.stage(GitPick::All);
    git(dir.path(), &["commit", "-qm", "two"]);
    assert!(rig.undo_stage().starts_with("Already committed"));
    assert_eq!(staged(dir.path()), EDITED);
    assert_eq!(rig.undo_stage(), "Nothing staged here to undo");
}

#[test]
fn files_git_rewrites_and_other_encodings_are_refused() {
    let (dir, path, mut rig) = opened(FIVE, EDITED);
    for attribute in ["filter=lfs", "ident", "working-tree-encoding=UTF-16"] {
        fs::write(
            dir.path().join(".gitattributes"),
            format!("*.txt {attribute}\n"),
        )
        .unwrap();
        let refused = rig.stage(GitPick::All);
        assert!(refused.starts_with("Git rewrites this file"), "{refused}");
        assert_eq!(staged(dir.path()), FIVE);
    }
    fs::remove_file(dir.path().join(".gitattributes")).unwrap();

    fs::write(&path, b"caf\xe9\n").unwrap();
    let mut lossy = Rig::open(&path);
    lossy.rows();
    assert!(lossy.stage(GitPick::All).contains("not UTF-8"));
    git(dir.path(), &["add", FILE]);
    let mut lossy = rig;
    lossy.worker.refresh_all();
    lossy.worker.sync(&mut lossy.editor, true, false);
    assert!(lossy.stage(GitPick::All).contains("not UTF-8"));
}

/// Nothing a repository's configuration names runs (decision 0040). Run this
/// with a real `git`: a wrapper may turn the programs off itself.
#[cfg(unix)]
#[test]
fn staging_in_a_hostile_repository_runs_nothing() {
    use std::os::unix::fs::PermissionsExt;

    let (dir, _, mut rig) = opened(FIVE, EDITED);
    let ran = dir.path().join("ran");
    let script = dir.path().join("evil.sh");
    let program = format!("#!/bin/sh\necho x >>'{}'\ncat\n", ran.display());
    fs::write(&script, program).unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let hooks = dir.path().join("hooks");
    fs::create_dir(&hooks).unwrap();
    for folder in [&hooks, &dir.path().join(".git/hooks")] {
        fs::create_dir_all(folder).unwrap();
        fs::copy(&script, folder.join("post-index-change")).unwrap();
    }
    let script = script.display().to_string();
    for key in [
        "core.fsmonitor",
        "filter.evil.clean",
        "filter.evil.process",
        "diff.external",
        "core.pager",
    ] {
        git(dir.path(), &["config", key, &script]);
    }
    let folder = hooks.display().to_string();
    git(dir.path(), &["config", "core.hooksPath", &folder]);
    // Settings that change how a patch applies.
    git(dir.path(), &["config", "apply.whitespace", "fix"]);
    git(dir.path(), &["config", "apply.ignoreWhitespace", "change"]);
    let _ = fs::remove_file(&ran);

    assert_eq!(rig.stage(GitPick::Hunk(0)), "1 change staged");
    assert_eq!(rig.undo_stage(), "1 change no longer staged");
    assert!(!ran.exists(), "the repository ran a program");

    fs::write(dir.path().join(".gitattributes"), "* filter=evil\n").unwrap();
    assert!(rig.stage(GitPick::All).starts_with("Git rewrites"));
    fs::remove_file(dir.path().join(".gitattributes")).unwrap();

    // Newer versions of `git` also take hooks from the configuration.
    git(dir.path(), &["config", "hook.evil.command", &script]);
    let _ = fs::remove_file(&ran);
    git(
        dir.path(),
        &["config", "hook.evil.event", "post-index-change"],
    );
    let refused = rig.stage(GitPick::All);
    assert!(refused.contains("post-index-change"), "{refused}");
    assert!(!ran.exists(), "the repository ran a program");
}

#[test]
fn reset_brings_back_the_indexed_lines_and_undo_the_edited_ones() {
    let (_dir, path, mut rig) = opened(FIVE, EDITED);
    let reset = rig.editor.reset_git_changes(GitPick::Hunk(3));
    assert_eq!(reset, "1 change reset (u brings it back)");
    assert_eq!(rig.text(), "ONE\ntwo\nthree\nfour\nFIVE\n");
    let reset = rig.editor.reset_git_changes(GitPick::All);
    assert_eq!(reset, "2 changes reset (u brings it back)");
    assert_eq!(rig.text(), FIVE);
    assert_eq!(fs::read_to_string(&path).unwrap(), EDITED, "not saved");
    rig.editor.undo_active().unwrap();
    rig.editor.undo_active().unwrap();
    assert_eq!(rig.text(), EDITED);
    let reset = rig.editor.reset_git_changes(GitPick::Hunk(1));
    assert!(reset.starts_with("No Git change"));
    rig.editor.reset_git_changes(GitPick::Rows(0, 0));
    assert_eq!(rig.text(), "one\ntwo\nthree\nnew\nfour\nFIVE\n");
}

#[test]
fn reset_keeps_the_line_breaks_of_the_buffer() {
    for (committed, text, wanted) in [
        ("a\nb\n", "a\r\nB\r\n", "a\nb\n"),
        ("a\r\nb\r\n", "a\nB\n", "a\nb\n"),
        ("a\r\nb\nc\n", "A\r\nb\nc\n", "a\r\nb\nc\n"),
        ("a\nb", "a\nb\nc\n", "a\nb"),
        ("a\nb\n", "", "a\nb\n"),
    ] {
        let (_dir, _, mut rig) = opened(committed, text);
        rig.editor.reset_git_changes(GitPick::All);
        assert_eq!(rig.text(), wanted, "{committed:?} {text:?}");
        rig.shows(&[]);
    }
}

#[test]
fn an_untracked_file_is_not_reset() {
    let dir = repository(FILE, FIVE);
    let path = dir.path().join("new");
    fs::write(&path, "work\n").unwrap();
    let mut rig = Rig::open(&path);
    rig.shows(&[(0, Untracked)]);
    let told = rig.editor.reset_git_changes(GitPick::All);
    assert!(told.starts_with("Git doesn't track"));
    assert_eq!(rig.text(), "work\n");
}

#[test]
fn the_preview_shows_the_lines_of_both_sides() {
    let (_dir, _, mut rig) = opened(FIVE, EDITED);
    let rope = rig.editor.active_buffer().rope().clone();
    rig.editor.set_cursor(CharIdx(rope.line_to_char(5)));
    assert_eq!(rig.editor.preview_git_change(), None);
    let snapshot = rig.editor.render_snapshot("NORMAL", None, None);
    let float = snapshot.cursor_float.unwrap();
    assert_eq!(float.title, "Hunk 3 of 3");
    assert_eq!(
        float.lines,
        [
            (FloatInk::Removed, "-five".to_owned()),
            (FloatInk::Added, "+FIVE".to_owned())
        ]
    );
    rig.editor.set_cursor(CharIdx(rope.line_to_char(1)));
    assert!(rig.editor.preview_git_change().is_some());
}
