//! What a sending believes of the project, of the plugin and of the branch.

use super::*;

/// Git, SSH and the signing program are never looked up in a folder that is
/// relative to the current one, which can be the project.
#[test]
fn its_programs_are_the_systems() {
    let world = World::new();
    let end = Instant::now() + READ_LIMIT;
    let scratch = Scratch::new(&world.to().address, &Settings::default(), false, end).unwrap();
    let git = scratch.command();
    assert!(Path::new(git.get_program()).is_absolute());
    let mut set = git.get_envs();
    let path = set.find_map(|(name, value)| (name == "PATH").then_some(value?));
    let mut dirs = std::env::split_paths(path.unwrap());
    assert!(dirs.all(|dir| dir.is_absolute()));
}

/// The objects of a project say nothing of what is on the remote.
#[test]
fn the_texts_come_from_the_remote() {
    let world = World::new();
    let to = world.to();
    let id = |what: &str| world.git("project", &["rev-parse", what]).trim().to_owned();
    let place = |id: &str| {
        let objects = world.dir.path().join("project/.git/objects");
        objects.join(&id[..2]).join(&id[2..])
    };
    let held = id("HEAD:a.txt");
    world.write("a.txt", &format!("{LINES}more\n"));
    world.git("project", &["add", "a.txt"]);
    let other = id(":a.txt");
    fs::remove_file(place(&held)).unwrap();
    fs::copy(place(&other), place(&held)).unwrap();
    let after = LINES.replace("one", "ONE");
    let sent = to.send("T", &[world.change("a.txt", LINES, Some(&after))], None);
    assert_eq!(world.on(&sent.unwrap().branch, "a.txt"), after);
}

#[test]
fn a_file_with_a_filter_is_not_sent() {
    let refused = |world: &World, changes: &[Change]| {
        let why = world.to().send("T", changes, None).unwrap_err();
        assert!(why.contains("key goes through the Git filter `x`"), "{why}");
        assert_eq!(world.git("remote", &["branch", "--list", "ruvi/*"]), "");
    };
    let rule = "key filter=x\n";
    // In the project alone.
    let world = World::new();
    world.write(".gitattributes", rule);
    let key = |world: &World| world.change("in/key", "", Some("text\n"));
    refused(&world, &[key(&world)]);
    // On the branch alone, in a folder.
    let world = World::new();
    fs::create_dir(world.dir.path().join("project/in")).unwrap();
    world.write("in/.gitattributes", rule);
    world.git("project", &["add", "."]);
    world.commit_and_push("rule");
    fs::remove_file(world.dir.path().join("project/in/.gitattributes")).unwrap();
    refused(&world, &[key(&world)]);
    // In the review itself.
    let world = World::new();
    let rule = world.change(".gitattributes", "", Some(rule));
    refused(&world, &[rule, key(&world)]);
}

#[test]
fn the_users_own_list_of_ignored_files_counts() {
    let world = World::new();
    let list = world.path("list");
    fs::write(&list, ".env\n").unwrap();
    let theirs = world.path("theirs");
    fs::write(&theirs, "").unwrap();
    world.git("project", &["config", "core.excludesFile", &theirs]);
    let settings = Settings {
        hidden_ignores: Some(list),
        ..Settings::default()
    };
    let root = world.dir.path().join("project");
    let end = Instant::now() + READ_LIMIT;
    assert_eq!(is_ignored(&root, ".env", &settings, end), Ok(true));
    assert_eq!(is_ignored(&root, "a", &settings, end), Ok(false));
}

#[test]
fn who_commits_is_who_the_question_said() {
    let world = World::new();
    let to = world.to();
    let change = [world.change("n", "", Some("n\n"))];
    world.git("project", &["config", "user.email", "other@t"]);
    let why = to.send("T", &change, None).unwrap_err();
    assert!(why.contains("who commits"), "{why}");
    let github = "git@github.com:o/r.git";
    world.git("project", &["remote", "set-url", "origin", github]);
    let found = Destination::find(&to.root).unwrap();
    assert_eq!(found.identity.unwrap().email, "other@t");

    world.git("project", &["config", "user.signingkey", "other"]);
    let why = to.send("T", &change, None).unwrap_err();
    assert!(why.contains("user.signingkey"), "{why}");
}

/// Code that the review didn't show is told.
#[test]
fn files_with_newer_code_are_named() {
    let world = World::new();
    let to = world.to();
    let shown = LINES.replace("seven", "SEVEN");
    let after = shown.replace("one", "ONE");
    let changes = [
        world.change("a.txt", &shown, Some(&after)),
        world.change("n", "", Some("n\n")),
    ];
    let sent = to.send("T", &changes, None).unwrap();
    assert_eq!(sent.joined, ["a.txt"]);
}

/// The name of a merged branch can be anybody's later.
#[test]
fn a_name_that_was_used_again_is_left_alone() {
    let later = Later::new();
    let branch = later.earlier.branch.clone();
    let remote = |args: &[&str]| later.world.git("remote", args);
    remote(&["branch", "-qf", "main", &branch]);
    remote(&["branch", "-qD", &branch]);
    later.elsewhere(
        "main",
        &[
            &["commit", "-q", "--allow-empty", "-m", "theirs"],
            &["rm", "-q", "run.sh"],
            &["commit", "-qm", "theirs"],
            &["push", "-q", "origin", &format!("HEAD:{branch}")],
        ],
    );
    let theirs = later.head(&branch);
    let sent = later.send().unwrap();
    assert_eq!(sent.branch, "ruvi/second");
    assert_eq!(later.head(&branch), theirs);
}

#[test]
fn a_push_whose_answer_was_lost_arrived() {
    let world = World::new();
    let to = world.to();
    let settings = Settings::read(&to.root, Instant::now() + READ_LIMIT).unwrap();
    let end = Instant::now() + SEND_LIMIT;
    let scratch = Scratch::new(&to.address, &settings, false, end).unwrap();
    let base = scratch.fetch("refs/heads/main").unwrap();
    world.git("remote", &["branch", "ruvi/there", "main"]);
    // The lease fails, and the branch has the commit all the same.
    assert_eq!(scratch.push(&base, "ruvi/there", ""), Ok(()));
    world.git("project", &["commit", "-q", "--allow-empty", "-m", "x"]);
    world.git("project", &["push", "-q", "origin", "HEAD:main"]);
    let newer = scratch.fetch("refs/heads/main").unwrap();
    assert!(scratch.push(&newer, "ruvi/there", "").is_err());
    fs::rename(world.path("remote"), world.path("away")).unwrap();
    let why = scratch.push(&newer, "ruvi/there", "").unwrap_err();
    assert!(why.contains("may have arrived"), "{why}");
}

#[test]
fn a_project_with_its_files_elsewhere_has_no_destination() {
    let dir = tempfile::tempdir().unwrap();
    let above = dir.path().canonicalize().unwrap();
    let project = above.join("project");
    fs::create_dir_all(project.join("in")).unwrap();
    let git = |args: &[&str]| {
        let mut command = Command::new("git");
        command.current_dir(&project).args(args);
        assert!(command.status().unwrap().success(), "{args:?}");
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["remote", "add", "origin", "git@github.com:o/r.git"]);
    let head = |name: &str| format!("refs/remotes/origin/{name}");
    let point = |name: &str| git(&["symbolic-ref", &head("HEAD"), &head(name)]);
    point("main");
    let found = Destination::find(&project.join("in")).unwrap();
    assert_eq!(found.root(), project);
    assert_eq!(found.gets_from, None);
    git(&[
        "remote",
        "set-url",
        "--push",
        "origin",
        "git@github.com:me/r.git",
    ]);
    let found = Destination::find(&project).unwrap();
    assert_eq!(found.repository, "me/r");
    assert_eq!(found.gets_from.as_deref(), Some("o/r"));

    git(&[
        "remote",
        "set-url",
        "origin",
        "https://me:secret@example.com/r",
    ]);
    let found = Destination::find(&project).unwrap();
    assert_eq!(found.gets_from.as_deref(), Some("outside GitHub"));

    // A name that doesn't read as it is.
    point("ma\u{200b}in");
    assert_eq!(Destination::find(&project), None);
    point("main");
    for elsewhere in [&above, &project.join("in")] {
        git(&["config", "core.worktree", elsewhere.to_str().unwrap()]);
        assert_eq!(Destination::find(&project), None);
    }
    // Also when that folder says that the repository is its own.
    fs::write(project.join("in/.git"), "gitdir: ../.git\n").unwrap();
    assert_eq!(Destination::find(&project), None);
}
