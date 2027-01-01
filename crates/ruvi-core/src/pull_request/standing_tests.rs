//! A review that continues a pull request which GitHub says is no longer open.

use super::*;

impl Later {
    /// Sends a new file `b.txt`, with the pull request as `standing` says.
    fn send_other(&mut self, standing: Standing) -> Result<Sent, String> {
        self.earlier.standing = standing;
        let change = self.world.change("b.txt", "", Some("new\n"));
        self.to.send("Second", &[change], Some(&self.earlier))
    }

    /// Merges the branch, and then changes the same line once more.
    fn merged_and_changed(&self) {
        let theirs = format!("origin/{}", self.earlier.branch);
        self.elsewhere("main", &[&["merge", "-q", "--squash", &theirs]]);
        let newer = self.first.replace("ONE", "uno");
        self.world.write("../other/a.txt", &newer);
        self.world.git("other", &["commit", "-qam", "newer"]);
        self.world.git("other", &["push", "-q"]);
    }
}

/// The code of the base branch alone can't tell it: that line is another one
/// by now.
#[test]
fn a_merged_one_gets_nothing_more() {
    let mut later = Later::new();
    later.merged_and_changed();
    let tip = later.head(&later.earlier.branch);
    let sent = later.send_other(Standing::Merged).unwrap();
    assert_eq!(sent.branch, "ruvi/second");
    assert_eq!(later.head("ruvi/second^"), later.head("main"));
    assert_eq!(later.head(&later.earlier.branch), tip);
}

/// What the user accepted before is in the new one too, or its code would
/// miss a part. What others added to the closed one is not.
#[test]
fn a_closed_one_starts_again_from_what_was_sent() {
    for deleted in [false, true] {
        let mut later = Later::new();
        let branch = later.earlier.branch.clone();
        later.elsewhere(
            &branch,
            &[
                &["rm", "-q", "run.sh"],
                &["commit", "-qm", "theirs"],
                &["push", "-q"],
            ],
        );
        let tip = later.head(&branch);
        if deleted {
            later.world.git("remote", &["branch", "-qD", &branch]);
        }
        let sent = later.send_other(Standing::Closed).unwrap();
        assert_eq!(sent.branch, "ruvi/second");
        assert_eq!(later.head("ruvi/second^"), later.earlier.commit);
        assert_eq!(later.world.on("ruvi/second", "a.txt"), later.first);
        assert_eq!(later.world.on("ruvi/second", "b.txt"), "new\n");
        if !deleted {
            assert_eq!(later.head(&branch), tip);
        }
    }
}

/// Its code came in another way, so a new one only has what is new.
#[test]
fn a_closed_one_whose_code_is_in_starts_from_the_base() {
    let mut later = Later::new();
    let theirs = format!("origin/{}", later.earlier.branch);
    later.elsewhere("main", &[&["merge", "-q", "--squash", &theirs]]);
    later.world.git("other", &["commit", "-qm", "squashed"]);
    later.world.git("other", &["push", "-q"]);
    later.send_other(Standing::Closed).unwrap();
    assert_eq!(later.head("ruvi/second^"), later.head("main"));
}

/// Somebody's work from before Ruvi's last commit is among those it starts
/// from. The user hears of each file that is not as they accepted it.
#[test]
fn a_closed_one_names_what_no_review_showed() {
    let mut later = Later::new();
    later.earlier.accept("a.txt".to_owned(), Some(&later.first));
    let branch = later.earlier.branch.clone();
    later.elsewhere(
        &branch,
        &[
            &["rm", "-q", "run.sh"],
            &["mv", "a.txt", "moved.txt"],
            &["commit", "-qm", "theirs"],
            &["push", "-q"],
        ],
    );
    let sent = later.send_other(Standing::Open).unwrap();
    later.earlier = later.earlier.moved(sent.branch, sent.commit);
    later.earlier.accept("b.txt".to_owned(), Some("new\n"));
    later.earlier.standing = Standing::Closed;
    let change = later.world.change("c.txt", "", Some("more\n"));
    let third = later.to.send("Third", &[change], Some(&later.earlier));
    assert_eq!(third.unwrap().joined, ["a.txt", "moved.txt", "run.sh"]);
}

/// A text with other line ends, a deleted file and newer code of the base
/// branch are all as the user knows them.
#[test]
fn a_closed_one_with_only_accepted_code_names_nothing() {
    let mut later = Later::new();
    later.earlier.accept("a.txt".to_owned(), Some(&later.first));
    let gone = later.world.change("run.sh", "true\n", None);
    let sent = later.to.send("Gone", &[gone], Some(&later.earlier));
    let sent = sent.unwrap();
    later.earlier = later.earlier.moved(sent.branch, sent.commit);
    later.earlier.accept("run.sh".to_owned(), None);
    later.world.write("newer.txt", "newer\n");
    later.world.git("project", &["add", "newer.txt"]);
    later.world.commit_and_push("newer");
    let sent = later.send_other(Standing::Closed).unwrap();
    assert_eq!(sent.joined, [""; 0]);
}
