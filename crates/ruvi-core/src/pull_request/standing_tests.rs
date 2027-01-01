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
