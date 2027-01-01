//! A pull request that doesn't fit on the newest base branch, solved by a
//! review that starts from the user's file.

use super::*;

/// What the base branch has by now: another word on the same line.
fn theirs() -> String {
    LINES.replace("one", "uno")
}

/// Both changes on that line.
fn both() -> String {
    LINES.replace("one", "uno ONE")
}

/// A pull request whose line of `a.txt` changed on the base branch too, with
/// `more` files there.
fn in_conflict(more: &[(&str, &str)]) -> Later {
    let mut later = Later::new();
    later.earlier.accept("a.txt".to_owned(), Some(&later.first));
    for (name, text) in [&[("a.txt", &*theirs())], more].concat() {
        later.world.write(name, text);
    }
    later.world.git("project", &["add", "."]);
    later.world.commit_and_push("theirs");
    later
}

impl Later {
    fn solve(&self, before: &str, after: Option<&str>) -> Result<Sent, String> {
        let change = self.world.change("a.txt", before, after);
        self.to.send("Solved", &[change], Some(&self.earlier))
    }

    /// Whether GitHub could merge `branch`.
    fn fits(&self, branch: &str) -> bool {
        let mut merge = Command::new("git");
        merge.current_dir(self.world.path("remote"));
        merge.args(["merge-tree", "--write-tree", "main", branch]);
        merge.output().unwrap().status.success()
    }
}

#[test]
fn a_solved_conflict_brings_the_base_into_the_branch() {
    let later = in_conflict(&[("theirs.txt", "new\n")]);
    let branch = &later.earlier.branch;
    let (tip, main) = (later.head(branch), later.head("main"));
    assert!(!later.fits(branch));

    let sent = later.solve(&theirs(), Some(&both())).unwrap();
    assert_eq!((&sent.branch, sent.joined.len()), (branch, 0));
    assert_eq!(later.world.on(branch, "a.txt"), both());
    assert_eq!(later.world.on(branch, "theirs.txt"), "new\n");
    assert_eq!(later.head(&format!("{branch}^1")), tip);
    assert_eq!(later.head(&format!("{branch}^2")), main);
    assert!(later.fits(branch));
    // Only what the review showed is new on the base branch.
    let differ = later
        .world
        .git("remote", &["diff", "--name-only", "main", branch]);
    assert_eq!(differ, "a.txt\n");
}

/// The review can choose the other side too, or no file at all.
#[test]
fn a_conflict_can_end_without_the_file() {
    let later = in_conflict(&[]);
    let branch = &later.earlier.branch;
    later.solve(&theirs(), None).unwrap();
    let files = later
        .world
        .git("remote", &["ls-tree", "--name-only", branch]);
    assert_eq!(files, "run.sh\n");
    assert!(later.fits(branch));
}

/// The file is gone on the base branch, and comes back changed.
#[test]
fn a_file_that_the_base_deleted_can_come_back() {
    let mut later = Later::new();
    later.earlier.accept("a.txt".to_owned(), Some(&later.first));
    later.world.git("project", &["rm", "-q", "a.txt"]);
    later.world.commit_and_push("theirs");
    later.solve("", Some("back\n")).unwrap();
    let branch = &later.earlier.branch;
    assert_eq!(later.world.on(branch, "a.txt"), "back\n");
    assert!(later.fits(branch));
}

#[test]
fn a_conflict_that_was_not_reviewed_stops_it() {
    let mut later = Later::new();
    let script = later.world.change("run.sh", "true\n", Some("false\n"));
    let sent = later
        .to
        .send("More", &[script], Some(&later.earlier))
        .unwrap();
    later.earlier = later.earlier.clone().moved(sent.branch, sent.commit);
    later.earlier.accept("a.txt".to_owned(), Some(&later.first));
    later.world.write("a.txt", &theirs());
    later.world.write("run.sh", "theirs\n");
    later.world.commit_and_push("theirs");
    let tip = later.head(&later.earlier.branch);
    let why = later.solve(&theirs(), Some(&both())).unwrap_err();
    assert!(
        why.contains("run.sh was changed there and in the pull request"),
        "{why}"
    );
    assert_eq!(later.head(&later.earlier.branch), tip);
}

#[test]
fn the_users_file_has_to_be_as_the_newest_base() {
    let later = in_conflict(&[]);
    let branch = &later.earlier.branch;
    let tip = later.head(branch);
    // It was not pulled, so it lacks their change of the line.
    let why = later.solve(LINES, Some(&later.first)).unwrap_err();
    assert!(why.contains("a.txt doesn't fit"), "{why}");
    assert_eq!(later.head(branch), tip);
}

#[test]
fn somebody_elses_change_on_the_branch_is_never_dropped() {
    let later = in_conflict(&[]);
    let branch = &later.earlier.branch;
    let fixed = later.world.path("other/a.txt");
    later.elsewhere(branch, &[]);
    fs::write(&fixed, later.first.replace("two", "TWO")).unwrap();
    later.world.git("other", &["commit", "-qam", "a fix"]);
    later.world.git("other", &["push", "-q"]);
    let tip = later.head(branch);
    let why = later.solve(&theirs(), Some(&both())).unwrap_err();
    assert!(why.contains("somebody else"), "{why}");
    assert_eq!(later.head(branch), tip);
}

/// Other files that both changed still go through the merge.
#[test]
fn a_file_of_the_pull_request_starts_from_the_merge() {
    let later = in_conflict(&[]);
    let branch = &later.earlier.branch;
    let mut more = later.world.change("b.txt", "", Some("b\n"));
    more.on_pull = true;
    let solved = later.world.change("a.txt", &theirs(), Some(&both()));
    let sent = later
        .to
        .send("Solved", &[solved, more], Some(&later.earlier))
        .unwrap();
    assert_eq!(later.world.on(&sent.branch, "b.txt"), "b\n");
    // Again: the branch has the newest base by now, so one commit is before.
    let mut earlier = later.earlier.clone().moved(sent.branch, sent.commit);
    earlier.accept("a.txt".to_owned(), Some(&both()));
    let last = both().replace("two", "dos");
    let change = later.world.change("a.txt", &theirs(), Some(&last));
    later.to.send("Again", &[change], Some(&earlier)).unwrap();
    assert_eq!(later.world.on(branch, "a.txt"), last);
    let parents = later
        .world
        .git("remote", &["log", "-1", "--format=%P", branch]);
    assert_eq!(parents.split_whitespace().count(), 1);
}

#[test]
fn multiple_solved_conflicts_update_the_index_in_one_batch() {
    let world = World::new();
    world.write("b.txt", "alpha\nbeta\n");
    world.write("c.txt", "remove\nme\n");
    world.git("project", &["add", "."]);
    world.commit_and_push("more files");

    let to = world.to();
    let first_a = LINES.replace("one", "ONE");
    let first_b = "ALPHA\nbeta\n";
    let first_c = "REMOVE\nme\n";
    let sent = to
        .send(
            "Multi conflict",
            &[
                world.change("a.txt", LINES, Some(&first_a)),
                world.change("b.txt", "alpha\nbeta\n", Some(first_b)),
                world.change("c.txt", "remove\nme\n", Some(first_c)),
            ],
            None,
        )
        .unwrap();
    let mut earlier = Continued::new(to.repository.clone(), sent.branch, sent.commit);
    earlier.accept("a.txt".to_owned(), Some(&first_a));
    earlier.accept("b.txt".to_owned(), Some(first_b));
    earlier.accept("c.txt".to_owned(), Some(first_c));

    let base_a = theirs();
    let base_b = "uno\nbeta\n";
    let base_c = "base\nme\n";
    world.write("a.txt", &base_a);
    world.write("b.txt", base_b);
    world.write("c.txt", base_c);
    world.commit_and_push("conflicting base");

    let branch = &earlier.branch;
    let (tip, main) = (
        world
            .git("remote", &["rev-parse", branch])
            .trim_end()
            .to_owned(),
        world
            .git("remote", &["rev-parse", "main"])
            .trim_end()
            .to_owned(),
    );

    // Solving only two of three conflicting files still rejects the unsolved third.
    let partial = to
        .send(
            "Partial",
            &[
                world.change("a.txt", &base_a, Some(&both())),
                world.change("b.txt", base_b, Some("uno ALPHA\nbeta\n")),
            ],
            Some(&earlier),
        )
        .unwrap_err();
    assert!(
        partial.contains("c.txt was changed there and in the pull request"),
        "{partial}"
    );

    // Solving all three (two edits and one deletion) succeeds in one batched update.
    let solved = to
        .send(
            "Solved all",
            &[
                world.change("a.txt", &base_a, Some(&both())),
                world.change("b.txt", base_b, Some("uno ALPHA\nbeta\n")),
                world.change("c.txt", base_c, None),
            ],
            Some(&earlier),
        )
        .unwrap();
    assert_eq!(solved.branch, *branch);
    assert_eq!(world.on(branch, "a.txt"), both());
    assert_eq!(world.on(branch, "b.txt"), "uno ALPHA\nbeta\n");
    let listed = world.git("remote", &["ls-tree", "--name-only", branch]);
    assert!(!listed.lines().any(|line| line == "c.txt"), "{listed}");
    assert_eq!(
        world
            .git("remote", &["rev-parse", &format!("{branch}^1")])
            .trim_end(),
        tip
    );
    assert_eq!(
        world
            .git("remote", &["rev-parse", &format!("{branch}^2")])
            .trim_end(),
        main
    );
}
