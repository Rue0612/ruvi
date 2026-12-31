use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use tempfile::{TempDir, tempdir};

use super::GitSign::{Add, Change, ChangeDelete, Delete, TopDelete, Untracked};
use super::base::{self, Base};
use super::*;
use crate::coords::ByteIdx;
use crate::editor::EditorState;
use crate::tx::{ChangeSet, Edit, Transaction, TxOrigin};

fn signs(indexed: &str, text: &str) -> Vec<(usize, GitSign)> {
    compare(indexed, text).signs.into_iter().collect()
}

#[test]
fn every_kind_of_change_has_its_sign() {
    assert_eq!(signs("a\nb\n", "a\nb\n"), []);
    assert_eq!(signs("a\n", "a\nb\nc\n"), [(1, Add), (2, Add)]);
    assert_eq!(signs("a\nb\nc\n", "a\nB\nc\n"), [(1, Change)]);
    assert_eq!(signs("a\nb\nc\n", "a\nc\n"), [(0, Delete)]);
    assert_eq!(signs("a\nb\nc\n", "b\nc\n"), [(0, TopDelete)]);
    assert_eq!(signs("a\n", ""), [(0, TopDelete)]);
    assert_eq!(signs("a\nb\nc\nd\n", "a\nX\nd\n"), [(1, ChangeDelete)]);
    assert_eq!(signs("a\nb\nc\n", "a\nX\nY\nc\n"), [(1, Change), (2, Add)]);
}

#[test]
fn changes_list_the_first_row_of_each_hunk() {
    let marks = compare("a\nb\nc\nd\ne\n", "a\nB\nB2\nc\ne\nf\n");
    assert_eq!(marks.changes, [1, 3, 5]);
}

#[test]
fn line_endings_and_a_bom_are_not_changes() {
    assert_eq!(signs("\u{feff}a\r\nb\r\n", "a\nb\n"), []);
    assert_eq!(signs("a\rb\r", "a\nb\n"), []);
}

#[test]
fn an_untracked_file_is_one_change() {
    let marks = untracked("a\nb\n");
    assert_eq!(marks.changes, [0]);
    assert_eq!(
        marks.signs.into_iter().collect::<Vec<_>>(),
        [(0, Untracked), (1, Untracked)]
    );
    assert_eq!(untracked(""), GitMarks::default());
}

/// What the index holds for the file at `path`, if it holds it.
fn indexed(path: &Path) -> Option<String> {
    match base::read(path) {
        Base::Indexed { text, .. } => Some(text.to_string()),
        _ => None,
    }
}

pub(super) fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A repository with `file` committed.
pub(super) fn repository(file: &str, text: &str) -> TempDir {
    let dir = tempdir().unwrap();
    git(dir.path(), &["init", "-q"]);
    std::fs::write(dir.path().join(file), text).unwrap();
    git(dir.path(), &["add", "--", file]);
    git(dir.path(), &["commit", "-qm", "one"]);
    dir
}

#[test]
fn the_base_is_what_the_index_holds() {
    let dir = repository("a*.txt", "one\n");
    let path = |name: &str| dir.path().join(name);
    std::fs::write(path(".gitignore"), "skipped\n").unwrap();
    std::fs::write(path("new"), "x\n").unwrap();
    std::fs::write(path("skipped"), "x\n").unwrap();
    std::fs::write(path("a*.txt"), "one\ntwo\n").unwrap();
    assert_eq!(indexed(&path("a*.txt")).as_deref(), Some("one\n"));
    assert_eq!(base::read(&path("new")), Base::Untracked);
    assert_eq!(base::read(&path("skipped")), Base::Nothing);
    assert_eq!(base::read(&path(".git/config")), Base::Nothing);
    git(dir.path(), &["add", "--", "a*.txt"]);
    assert_eq!(indexed(&path("a*.txt")).as_deref(), Some("one\ntwo\n"));
    let outside = tempdir().unwrap();
    std::fs::write(outside.path().join("f"), "x\n").unwrap();
    assert_eq!(base::read(&outside.path().join("f")), Base::Nothing);
}

/// Nothing a repository's configuration names runs (decision 0040).
#[cfg(unix)]
#[test]
fn a_hostile_repository_runs_nothing() {
    use std::os::unix::fs::PermissionsExt;

    let dir = repository("f.txt", "one\n");
    let path = |name: &str| dir.path().join(name);
    let ran = path("ran");
    let script = path("evil.sh");
    std::fs::write(
        &script,
        format!("#!/bin/sh\necho x >>'{}'\ncat\n", ran.display()),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let script = script.display().to_string();
    for key in [
        "core.fsmonitor",
        "core.pager",
        "core.sshCommand",
        "filter.evil.clean",
        "filter.evil.smudge",
        "filter.evil.process",
        "diff.evil.textconv",
        "diff.external",
    ] {
        git(dir.path(), &["config", key, &script]);
    }
    std::fs::write(path(".gitattributes"), "* filter=evil diff=evil\n").unwrap();
    std::fs::write(path("f.txt"), "two\n").unwrap();
    std::fs::write(path("new"), "x\n").unwrap();
    assert_eq!(indexed(&path("f.txt")).as_deref(), Some("one\n"));
    assert_eq!(base::read(&path("new")), Base::Untracked);
    assert!(!ran.exists(), "the repository ran a program");

    // A partial clone would fetch a missing object through its remote.
    // Its `cat` would answer the fetch with the request and hang it.
    let remote = path("remote.sh");
    std::fs::write(
        &remote,
        format!("#!/bin/sh\necho x >>'{}'\n", ran.display()),
    )
    .unwrap();
    std::fs::set_permissions(&remote, std::fs::Permissions::from_mode(0o755)).unwrap();
    git(
        dir.path(),
        &["config", "core.sshCommand", &remote.display().to_string()],
    );
    git(dir.path(), &["config", "extensions.partialClone", "origin"]);
    git(dir.path(), &["config", "core.repositoryformatversion", "1"]);
    git(dir.path(), &["config", "remote.origin.promisor", "true"]);
    git(
        dir.path(),
        &["config", "remote.origin.url", "ssh://host.invalid/repo"],
    );
    let entry = Command::new("git")
        .current_dir(dir.path())
        .args(["-c", "core.fsmonitor=false", "rev-parse", ":f.txt"])
        .output()
        .unwrap();
    let id = String::from_utf8_lossy(&entry.stdout).trim().to_owned();
    std::fs::remove_file(path(&format!(".git/objects/{}/{}", &id[..2], &id[2..]))).unwrap();
    assert_eq!(base::read(&path("f.txt")), Base::Nothing);
    assert!(!ran.exists(), "a missing object was fetched");
}

pub(super) struct Rig {
    pub(super) editor: EditorState,
    pub(super) worker: GitSignsWorker,
    woken: Receiver<()>,
}

impl Rig {
    pub(super) fn open(path: &Path) -> Self {
        let (wake, woken) = mpsc::channel();
        let mut editor = EditorState::new();
        editor.open_file(path).unwrap();
        let worker = GitSignsWorker::new(Arc::new(move || {
            let _ = wake.send(());
        }));
        Self {
            editor,
            worker,
            woken,
        }
    }

    /// Sends what changed and waits for the marks to differ.
    fn settle(&mut self) -> GitMarks {
        self.worker.sync(&mut self.editor, true, false);
        self.woken.recv_timeout(Duration::from_secs(10)).unwrap();
        self.worker.sync(&mut self.editor, true, false);
        self.marks()
    }

    pub(super) fn marks(&mut self) -> GitMarks {
        let snapshot = self.editor.render_snapshot("NORMAL", None, None);
        let signs = snapshot.windows[0].git_signs.iter();
        GitMarks {
            signs: signs.map(|(row, cell)| (row.0, cell.sign)).collect(),
            ..GitMarks::default()
        }
    }

    pub(super) fn rows(&mut self) -> Vec<(usize, GitSign)> {
        self.settle().signs.into_iter().collect()
    }
}

#[test]
fn marks_follow_the_buffer_the_index_and_the_option() {
    let dir = repository("f.txt", "one\ntwo\nthree\n");
    let path = dir.path().join("f.txt");
    std::fs::write(&path, "one\nTWO\nthree\nfour\n").unwrap();
    let mut rig = Rig::open(&path);
    assert_eq!(rig.rows(), [(1, Change), (3, Add)]);

    assert_eq!(
        rig.editor.jump_change(true, 1).as_deref(),
        Some("Hunk 1 of 2")
    );
    assert_eq!(rig.editor.cursor_row_byte_col().0.0, 1);
    assert_eq!(
        rig.editor.jump_change(true, 1).as_deref(),
        Some("Hunk 2 of 2")
    );
    assert_eq!(rig.editor.cursor_row_byte_col().0.0, 3);
    // Both ways wrap.
    assert_eq!(
        rig.editor.jump_change(true, 1).as_deref(),
        Some("Hunk 1 of 2")
    );
    assert_eq!(
        rig.editor.jump_change(false, 1).as_deref(),
        Some("Hunk 2 of 2")
    );
    assert_eq!(
        rig.editor.jump_change(false, 3).as_deref(),
        Some("Hunk 1 of 2")
    );

    git(dir.path(), &["add", "f.txt"]);
    std::fs::write(&path, "one\nTWO\nthree\nfour\n").unwrap();
    rig.worker.refresh_all();
    assert_eq!(rig.rows(), []);
    assert_eq!(rig.editor.jump_change(true, 1), None);

    let rope = rig.editor.active_buffer().rope().clone();
    let edit = Edit::new(ByteIdx(0), ByteIdx(0), "new\n");
    let changes = ChangeSet::single(edit, &rope).unwrap();
    let tx = Transaction::new(changes, None, None, None, TxOrigin::User);
    rig.editor.commit_active(tx).unwrap();
    assert_eq!(rig.rows(), [(0, Add)]);

    assert!(rig.worker.sync(&mut rig.editor, false, false));
    assert_eq!(rig.marks().signs.len(), 0);
}

#[test]
fn the_style_chooses_what_a_changed_line_shows() {
    let style = GitSignStyle::default();
    let cell = style.cell(Add);
    assert_eq!(
        (cell.glyph, cell.number, cell.line),
        (Some('+'), true, false)
    );
    assert!(!cell.backline);
    let style = GitSignStyle {
        signs: false,
        ..style
    };
    assert_eq!(style.cell(Add).glyph, None);
    assert_eq!(GitSignChars::parse("", Some('+')), None);
    assert_eq!(GitSignChars::parse("|", Some('+')), Some('|'));
    // Two characters, a wide one and a control character don't fit a cell.
    for text in ["++", "\u{4e2d}", "\u{7}"] {
        assert_eq!(GitSignChars::parse(text, Some('+')), Some('+'), "{text:?}");
    }
}
