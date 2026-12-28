use super::*;
use std::fs;
use std::process::Command;

use tempfile::TempDir;

/// A project whose `origin` is a folder, with a branch that Ruvi sends to.
struct World {
    dir: TempDir,
}

#[cfg(unix)]
fn make_executable(file: &Path) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
}

const LINES: &str = "one\ntwo\nthree\nfour\nfive\nsix\nseven\n";

impl World {
    fn new() -> Self {
        let world = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        let remote = world.path("remote");
        world.git(".", &["init", "-q", "--bare", "-b", "main", &remote]);
        world.git(".", &["init", "-q", "-b", "main", &world.path("project")]);
        world.git("project", &["remote", "add", "origin", &remote]);
        world.write("a.txt", LINES);
        world.write("run.sh", "true\n");
        #[cfg(unix)]
        make_executable(&world.dir.path().join("project/run.sh"));
        world.git("project", &["add", "."]);
        world.commit_and_push("start");
        world
    }

    fn path(&self, name: &str) -> String {
        self.dir.path().join(name).display().to_string()
    }

    fn write(&self, name: &str, text: &str) {
        fs::write(self.dir.path().join("project").join(name), text).unwrap();
    }

    fn commit_and_push(&self, title: &str) {
        self.git("project", &["commit", "-qam", title]);
        self.git("project", &["push", "-q", "origin", "HEAD:main"]);
    }

    /// The person's own `git`, in `folder`.
    fn git(&self, folder: &str, args: &[&str]) -> String {
        let mut command = Command::new("git");
        for name in crate::git_internals::REPOSITORY_ENV {
            command.env_remove(name);
        }
        let output = command
            .current_dir(self.dir.path().join(folder))
            .args(["-c", "user.name=T", "-c", "user.email=t@t"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .output()
            .unwrap();
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "git {args:?}: {errors}");
        String::from_utf8(output.stdout).unwrap()
    }

    fn to(&self) -> Destination {
        // Who commits, whatever the computer that runs this has.
        for (key, value) in [("user.name", "T"), ("user.email", "t@t")] {
            self.git("project", &["config", key, value]);
        }
        self.git("project", &["config", "commit.gpgsign", "false"]);
        Destination {
            root: self.dir.path().join("project").canonicalize().unwrap(),
            address: self.path("remote"),
            repository: "o/r".to_owned(),
            base: "main".to_owned(),
        }
    }

    fn change(&self, name: &str, before: &str, after: Option<&str>) -> Change {
        let root = self.dir.path().join("project").canonicalize().unwrap();
        Change {
            path: root.join(name),
            before: before.to_owned(),
            after: after.map(str::to_owned),
        }
    }

    fn on(&self, branch: &str, name: &str) -> String {
        self.git("remote", &["show", &format!("{branch}:{name}")])
    }

    /// Everything of the project that a sending must not touch.
    fn state(&self) -> Vec<String> {
        let mut state = vec![
            self.git("project", &["status", "--porcelain", "--branch"]),
            self.git("project", &["for-each-ref"]),
            self.git("project", &["count-objects", "-v"]),
        ];
        let mut files: Vec<_> = fs::read_dir(self.dir.path().join("project/.git"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        files.sort();
        state.extend(files);
        state
    }
}

#[test]
fn accepted_code_goes_to_a_new_branch_and_the_project_stays() {
    let world = World::new();
    let to = world.to();
    // The person's own work, not saved in any commit.
    world.write("a.txt", &format!("{LINES}mine\n"));
    let before = world.state();
    let changes = [
        world.change(
            "a.txt",
            &format!("{LINES}mine\n"),
            Some(&format!("ONE\n{}mine\n", &LINES[4..])),
        ),
        world.change("new/b.txt", "", Some("new\n")),
        world.change("run.sh", "true\n", Some("false\n")),
    ];
    let sent = to.send("Count: the lines!", &changes).unwrap();
    assert_eq!(sent.branch, "ruvi/count-the-lines");
    // Only the accepted change: the person's own line stays at home.
    assert_eq!(
        world.on(&sent.branch, "a.txt"),
        format!("ONE\n{}", &LINES[4..])
    );
    assert_eq!(world.on(&sent.branch, "new/b.txt"), "new\n");
    let mode = world.git("remote", &["ls-tree", &sent.branch, "run.sh"]);
    assert!(!cfg!(unix) || mode.starts_with("100755"), "{mode}");
    let title = world.git("remote", &["log", "-1", "--format=%s", &sent.branch]);
    assert_eq!(title, "Count: the lines!\n");
    assert_eq!(world.state(), before);

    // The name is taken now, and what is there stays.
    let changes = [world.change("run.sh", "true\n", None)];
    let again = to.send("Count the lines", &changes).unwrap();
    assert_eq!(again.branch, "ruvi/count-the-lines-2");
    let files = world.git("remote", &["ls-tree", "--name-only", &again.branch]);
    assert_eq!(files, "a.txt\n");
    let first = world.git("remote", &["rev-parse", &sent.branch]);
    assert_eq!(first.trim_end(), sent.commit);
}

#[test]
fn a_file_that_git_ignores_stays() {
    let world = World::new();
    let to = world.to();
    world.write(".gitignore", ".env\n");
    let secret = world.change(".env", "", Some("TOKEN=1\n"));
    let why = to.send("T", &[secret]).unwrap_err();
    assert!(why.contains(".env is ignored"), "{why}");
    assert_eq!(world.git("remote", &["branch", "--list", "ruvi/*"]), "");
}

#[test]
fn it_starts_from_the_newest_code_of_the_remote() {
    let world = World::new();
    let to = world.to();
    // Somebody else's work, which the project has not got yet.
    world.git(".", &["clone", "-q", &world.path("remote"), "other"]);
    let theirs = LINES.replace("seven", "SEVEN");
    fs::write(world.dir.path().join("other/a.txt"), &theirs).unwrap();
    world.git("other", &["commit", "-qam", "theirs"]);
    world.git("other", &["push", "-q"]);

    let ours = LINES.replace("one", "ONE");
    let sent = to
        .send("T", &[world.change("a.txt", LINES, Some(&ours))])
        .unwrap();
    assert_eq!(
        world.on(&sent.branch, "a.txt"),
        theirs.replace("one", "ONE")
    );

    // The same lines: nothing leaves.
    let ours = LINES.replace("seven", "7");
    let refused = to.send("U", &[world.change("a.txt", LINES, Some(&ours))]);
    assert_eq!(
        refused,
        Err("a.txt doesn't fit on the newest code there".to_owned())
    );
    // What is there already makes no commit.
    let same = to.send("V", &[world.change("a.txt", LINES, Some(&theirs))]);
    assert!(same.unwrap_err().contains("already"));
    let branches = world.git("remote", &["branch", "--format=%(refname:short)"]);
    assert_eq!(branches, format!("main\n{}\n", sent.branch));
}

#[test]
fn a_shallow_project_sends_too() {
    let world = World::new();
    world.write("a.txt", "newer\n");
    world.commit_and_push("second");
    let remote = format!("file://{}", world.path("remote"));
    world.git(".", &["clone", "-q", "--depth=1", &remote, "shallow"]);
    fs::rename(world.path("project"), world.path("old")).unwrap();
    fs::rename(world.path("shallow"), world.path("project")).unwrap();
    let change = world.change("a.txt", "newer\n", Some("newest\n"));
    let sent = world.to().send("T", &[change]).unwrap();
    assert_eq!(world.on(&sent.branch, "a.txt"), "newest\n");
}

#[test]
fn nothing_the_project_names_runs() {
    let world = World::new();
    let to = world.to();
    let ran = world.path("ran");
    let hooks = world.dir.path().join("project/.git/hooks");
    fs::create_dir_all(&hooks).unwrap();
    for hook in [
        "pre-push",
        "pre-commit",
        "commit-msg",
        "reference-transaction",
    ] {
        let file = hooks.join(hook);
        fs::write(&file, format!("#!/bin/sh\ntouch {ran}\n")).unwrap();
        #[cfg(unix)]
        make_executable(&file);
    }
    let evil = format!("touch {ran}; false");
    for key in ["filter.x.clean", "core.fsmonitor", "merge.x.driver"] {
        world.git("project", &["config", key, &evil]);
    }
    world.git(
        "project",
        &["config", "core.hooksPath", &hooks.display().to_string()],
    );
    fs::write(
        world.dir.path().join("project/.git/info/attributes"),
        "* filter=x merge=x\n",
    )
    .unwrap();
    let change = || world.change("a.txt", LINES, Some("x\n"));
    to.send("T", &[change()]).unwrap();
    assert!(!Path::new(&ran).exists());

    // One that the push would need is refused by name.
    world.git("project", &["config", "core.sshCommand", &evil]);
    let why = to.send("U", &[change()]).unwrap_err();
    assert!(why.contains("core.sshcommand"), "{why}");
    assert!(!Path::new(&ran).exists());
}

/// The person's own signing program signs, and when it can't, nothing is
/// sent.
#[cfg(unix)]
#[test]
fn the_commit_is_signed_as_the_person_does() {
    let world = World::new();
    let to = world.to();
    let gpg = world.path("gpg");
    let sign = "#!/bin/sh\ncat >/dev/null\necho '[GNUPG:] SIG_CREATED ' >&2\necho SIGNED\n";
    let signed = |script: &str| {
        fs::write(&gpg, script).unwrap();
        make_executable(Path::new(&gpg));
        let settings = Settings {
            pairs: [
                ("gpg.format", "openpgp"),
                ("gpg.program", gpg.as_str()),
                ("commit.gpgsign", "true"),
                ("user.name", "T"),
                ("user.email", "t@t"),
            ]
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .into(),
            partial: false,
        };
        let scratch = Scratch::new(&to.root, &settings).unwrap();
        let base = scratch.fetch(&to.address, "main").unwrap();
        let change = world.change("a.txt", LINES, Some("x\n"));
        scratch.add(&base, "a.txt", &change).unwrap();
        let commit = scratch.commit(&base, "T", settings.signs())?;
        scratch.push(&to.address, &commit, "ruvi/t")?;
        Ok::<_, String>(world.git("remote", &["cat-file", "-p", &commit]))
    };
    let failed = "#!/bin/sh\necho 'gpg: signing failed: No pinentry' >&2\nexit 2\n";
    let why = signed(failed).unwrap_err();
    assert!(why.contains("ssh-add") || why.contains("sign"), "{why}");
    let commit = signed(sign).unwrap();
    assert!(commit.contains("gpgsig SIGNED"), "{commit}");
}

#[test]
fn a_destination_needs_a_remote_on_github() {
    let world = World::new();
    let project = world.dir.path().join("project");
    assert_eq!(Destination::find(&project), None);
    let remote = "git@github.com:Rue0612/ruvi.git";
    world.git("project", &["remote", "set-url", "origin", remote]);
    let found = Destination::find(&project).unwrap();
    assert_eq!(found.repository, "Rue0612/ruvi");
    assert_eq!(found.base, "main");
    assert!(found.holds(&project.canonicalize().unwrap().join("a.txt")));
    assert!(!found.holds(world.dir.path()));
    // The address that the user pushes to is the one with their login.
    let theirs = "ssh://git@ssh.github.com:443/Rue0612/ruvi.git";
    world.git(
        "project",
        &["remote", "set-url", "--push", "origin", theirs],
    );
    assert_eq!(Destination::find(&project).unwrap().address, theirs);

    for (address, name) in [
        ("https://github.com/a/b", Some("a/b")),
        ("https://github.com/a/b.git/", Some("a/b")),
        ("ssh://git@github.com/a/b.c.git", Some("a/b.c")),
        ("https://github.com.evil.com/a/b", None),
        ("https://user:pass@github.com/a/b", None),
        ("git@github.com:a/b/c", None),
        ("git@github.com:a/..", None),
        ("git@github.com:a/b?x=1", None),
        ("ext::sh -c evil", None),
        ("/srv/a/b", None),
    ] {
        assert_eq!(on_github(address), name, "{address}");
    }
}

#[test]
fn names_and_addresses_have_only_plain_characters() {
    assert_eq!(branch_for("Count the lines"), "ruvi/count-the-lines");
    assert_eq!(branch_for("  --upload-pack=x ..~^:"), "ruvi/upload-pack-x");
    assert_eq!(branch_for("ação"), "ruvi/a-o");
    assert_eq!(branch_for("日本"), "ruvi/change");
    assert!(branch_for(&"ab ".repeat(90)).len() <= MAX_NAME_CHARS + BRANCH_PREFIX.len());
    let to = Destination {
        root: PathBuf::new(),
        address: String::new(),
        repository: "o/r".to_owned(),
        base: "main".to_owned(),
    };
    assert_eq!(
        to.page("ruvi/a", "A & b=ç"),
        "https://github.com/o/r/compare/main...ruvi/a?quick_pull=1&title=A%20%26%20b%3D%C3%A7"
    );
}
