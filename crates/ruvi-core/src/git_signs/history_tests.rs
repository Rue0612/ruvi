//! Blame, the counts and the diff against earlier texts.

use std::fs;
use std::time::{Duration, Instant};

use super::tests::{Rig, git, repository};
use super::{Blame, DiffBase, GitCounts, compare};

const WAIT: Duration = Duration::from_secs(10);
const COMMITTED: &str = "one\ntwo\nthree\n";

impl Rig {
    /// Syncs until `done` says so.
    fn until(&mut self, line_blame: bool, done: impl Fn(&mut Self) -> bool) {
        let end = Instant::now() + WAIT;
        loop {
            self.worker.sync(&mut self.editor, true, line_blame);
            if done(self) {
                return;
            }
            assert!(Instant::now() < end, "it never happened");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn blame(&self) -> Option<std::sync::Arc<Blame>> {
        let buffer = self.editor.active_buffer_id();
        self.editor.git_marks_of(buffer).blame
    }

    /// The summary of the commit of `row`.
    fn summary(&self, row: usize) -> Option<String> {
        let blame = self.blame()?;
        blame.commit(row).map(|commit| commit.summary.clone())
    }
}

#[test]
fn lines_are_counted_as_gitsigns_counts_them() {
    let counts = |old, new| compare(old, new).counts;
    let of = |added, changed, removed| GitCounts {
        added,
        changed,
        removed,
    };
    assert_eq!(counts("a\n", "a\nb\nc\n"), of(2, 0, 0));
    assert_eq!(counts("a\nb\nc\n", "a\n"), of(0, 0, 2));
    assert_eq!(counts("a\nb\n", "A\nB\nC\n"), of(1, 2, 0));
    assert_eq!(counts("a\nb\nc\n", "A\n"), of(0, 1, 2));
}

#[test]
fn blame_names_the_commit_of_a_line_and_none_for_a_new_one() {
    let dir = repository("f.txt", COMMITTED);
    let path = dir.path().join("f.txt");
    fs::write(&path, "one\n2\nthree\n").unwrap();
    git(dir.path(), &["commit", "-qam", "second"]);
    // The buffer has a line no commit has, above the others.
    fs::write(&path, "new\none\n2\nthree\n").unwrap();
    let mut rig = Rig::open(&path);

    rig.until(true, |rig| rig.blame().is_some());
    assert_eq!(rig.summary(0), None);
    assert_eq!(rig.summary(2).as_deref(), Some("second"));
    assert_ne!(rig.summary(1), rig.summary(2));
    assert_eq!(rig.summary(1), rig.summary(3));

    rig.until(false, |rig| rig.blame().is_none());
}

#[test]
fn a_diff_against_the_index_or_the_last_commit_shows_that_text() {
    let dir = repository("f.txt", COMMITTED);
    let path = dir.path().join("f.txt");
    fs::write(&path, "one\nstaged\nthree\n").unwrap();
    git(dir.path(), &["add", "f.txt"]);
    let mut rig = Rig::open(&path);
    rig.rows();
    let file = rig.editor.active_buffer_id();

    for (base, text) in [
        (DiffBase::Index, "one\nstaged\nthree\n"),
        (DiffBase::Head, COMMITTED),
    ] {
        assert_eq!(rig.worker.diff(&rig.editor, base), None);
        rig.until(false, |rig| {
            rig.editor.tabs().values().flatten().count() == 2
        });
        // The cursor stays in the file, with the earlier text beside it.
        assert_eq!(rig.editor.active_buffer_id(), file);
        let shown: Vec<String> = rig
            .editor
            .buffer_ids()
            .filter(|&id| id != file)
            .filter_map(|id| rig.editor.buffer(id))
            .map(|buf| buf.rope().to_string())
            .collect();
        assert!(shown.iter().any(|shown| shown == text), "{shown:?}");
        assert!(rig.editor.in_diff_or_review());

        assert!(rig.editor.close_git_diff());
        assert!(!rig.editor.in_diff_or_review());
        assert_eq!(rig.editor.tabs().values().flatten().count(), 1);
    }
}
