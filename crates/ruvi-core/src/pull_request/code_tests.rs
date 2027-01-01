//! Reading the code of a pull request (decision 0090).

use super::super::code::MAX_BODY_CHARS;
use super::*;

impl World {
    /// Makes pull request `number` of what `change` does to the project,
    /// from a branch that nobody else has.
    fn pull(&self, number: u32, change: impl FnOnce()) {
        self.git(
            "project",
            &["checkout", "-q", "-b", &format!("pull-{number}")],
        );
        change();
        self.git("project", &["add", "-A"]);
        self.git("project", &["commit", "-qm", "What it does\n\nAnd why."]);
        let to = format!("HEAD:refs/pull/{number}/head");
        self.git("project", &["push", "-q", "origin", &to]);
        self.git("project", &["checkout", "-q", "main"]);
    }

    fn folder(&self) -> PathBuf {
        self.dir.path().join("project")
    }
}

fn file<'a>(code: &'a PullRequestCode, path: &str) -> &'a CodeFile {
    let mut files = code.files.iter();
    files
        .find(|file| file.path == path)
        .unwrap_or_else(|| panic!("{path} is not in {:?}", code.files))
}

#[test]
fn reads_a_pull_request_and_the_project_stays() {
    let world = World::new();
    world.pull(7, || {
        world.write("a.txt", &LINES.replace("two", "TWO"));
        fs::create_dir_all(world.folder().join("new/src")).unwrap();
        world.write("new/src/b.rs", "fn b() {}\n");
        world.write("new/Cargo.toml", "[lib]\nproc-macro = true\n");
        fs::remove_file(world.folder().join("run.sh")).unwrap();
    });
    // What `main` got later is no part of it.
    world.write("late.txt", "late\n");
    world.git("project", &["add", "."]);
    world.commit_and_push("later");
    let to = world.to();
    let before = world.state();

    let code = to
        .code(7, None, Some(PullRequestText::new("Title", "Body")))
        .unwrap();
    assert_eq!(code.text.as_ref().unwrap().title, "Title");

    assert_eq!(world.state(), before);
    assert_eq!((code.number, &*code.repository), (7, "o/r"));
    assert_eq!((&*code.base, code.is_usual_base), ("main", true));
    assert_eq!(code.subject, "What it does");
    assert_eq!(code.page(), "https://github.com/o/r/pull/7");
    let paths: Vec<_> = code.files.iter().map(|file| &*file.path).collect();
    assert_eq!(paths, ["a.txt", "new/Cargo.toml", "new/src/b.rs", "run.sh"]);
    let changed = file(&code, "a.txt");
    assert_eq!(changed.change, CodeChange::Changed);
    assert_eq!(changed.before, LINES);
    assert_eq!(changed.after, LINES.replace("two", "TWO"));
    assert!(changed.is_text && changed.notes.is_empty());
    assert_eq!(file(&code, "new/src/b.rs").change, CodeChange::Added);
    let removed = file(&code, "run.sh");
    assert_eq!(removed.change, CodeChange::Removed);
    assert_eq!((&*removed.before, &*removed.after), ("true\n", ""));
    // From the pull request: the project doesn't have it.
    let manifest = &code.manifests["new/Cargo.toml"];
    assert!(manifest.contains("proc-macro"));
}

/// One that didn't change can name a changed file, from any folder.
#[test]
fn every_manifest_comes_with_it() {
    let world = World::new();
    world.pull(11, || {
        let other = "[package]\nbuild = \"../gen.rs\"\n";
        fs::create_dir_all(world.folder().join("other")).unwrap();
        world.write("other/Cargo.toml", other);
        world.write("Cargo.toml", "[workspace]\n");
        world.write("not-Cargo.toml", "x\n");
        world.git("project", &["add", "-A"]);
        world.git("project", &["commit", "-qm", "manifests"]);
        let base = "HEAD:refs/heads/with-manifests";
        world.git("project", &["push", "-q", "origin", base]);
        world.write("gen.rs", "fn main() {}\n");
    });
    let code = world.to().code(11, Some("with-manifests"), None).unwrap();
    assert_eq!(code.files.len(), 1);
    let manifests: Vec<_> = code.manifests.keys().collect();
    assert_eq!(manifests, ["Cargo.toml", "other/Cargo.toml"]);
}

#[test]
fn another_branch_can_be_the_base() {
    let world = World::new();
    world.git("project", &["checkout", "-q", "-b", "below"]);
    world.write("below.txt", "below\n");
    world.git("project", &["add", "."]);
    world.git("project", &["commit", "-qm", "below"]);
    world.git(
        "project",
        &["push", "-q", "origin", "HEAD:refs/heads/below"],
    );
    world.pull(8, || world.write("above.txt", "above\n"));
    let to = world.to();
    assert_eq!(to.code(8, None, None).unwrap().files.len(), 2);
    let code = to.code(8, Some("below"), None).unwrap();
    assert_eq!((&*code.base, code.is_usual_base), ("below", false));
    assert_eq!(code.files.len(), 1);
}

#[test]
fn says_why_it_reads_nothing() {
    let world = World::new();
    world.pull(9, || world.write("a.txt", "x\n"));
    let to = world.to();
    let why = |number, base| to.code(number, base, None).unwrap_err();
    assert_eq!(why(10, None), "o/r has no pull request 10");
    assert_eq!(why(9, Some("nope")), "o/r has no branch nope");
    for bad in ["", "a:b", "x y", "+main", "a\nb"] {
        assert!(why(9, Some(bad)).contains("is not the name of a branch"));
    }
    world.git("project", &["merge", "-q", "pull-9"]);
    world.git("project", &["push", "-q", "origin", "HEAD:main"]);
    assert_eq!(why(9, None), "main has all of its code already");
    let elsewhere = Destination {
        gets_from: Some("outside GitHub".to_owned()),
        ..to.clone()
    };
    let why = elsewhere.code(9, None, None).unwrap_err();
    assert!(why.contains("gets its code from outside GitHub"), "{why}");
}

/// What a diff leaves out has words, so it is asked about too.
#[test]
#[cfg(unix)]
fn what_lines_do_not_show_is_said() {
    let world = World::new();
    world.write("mode.sh", "true\n");
    world.write("crlf.txt", "one\n");
    world.git("project", &["add", "."]);
    world.commit_and_push("more");
    world.pull(11, || {
        let folder = world.folder();
        std::os::unix::fs::symlink("/etc/passwd", folder.join("link")).unwrap();
        make_executable(&folder.join("mode.sh"));
        fs::write(folder.join("picture.png"), b"\x89PNG\0\x01").unwrap();
        fs::write(folder.join("latin.txt"), b"caf\xe9\n").unwrap();
        world.write("empty", "");
        world.write("crlf.txt", "one\r\n");
        world.write("return.txt", "one\rhidden\n");
        world.write("large.txt", &"line\n".repeat(300_000));
        let pointer = "version https://git-lfs.github.com/spec/v1\noid sha256:1\nsize 1\n";
        world.write("kept.bin", pointer);
        let commit = world.git("project", &["rev-parse", "HEAD"]);
        let module = format!("160000,{},vendor", commit.trim());
        world.git(
            "project",
            &["update-index", "--add", "--cacheinfo", &module],
        );
        fs::create_dir(folder.join("vendor")).unwrap();
    });
    let code = world.to().code(11, None, None).unwrap();
    let shows = |path: &str, words: &str| {
        let file = file(&code, path);
        assert!(file.after.starts_with(words), "{path}: {}", file.after);
        assert_ne!(file.before, file.after, "{path}");
        assert!(!file.is_text, "{path}");
    };
    shows("link", "A link to: /etc/passwd");
    shows("mode.sh", "Its mode: 100755");
    shows("picture.png", "Not text, so it isn't shown: 6 bytes");
    shows("latin.txt", "Not text, so it isn't shown: 5 bytes");
    shows("empty", "An empty file");
    shows("large.txt", "Too large to show: 1500000 bytes");
    shows("vendor", "Code of another repository");
    assert_eq!(
        file(&code, "mode.sh").notes,
        ["It can now be run as a program."]
    );
    assert_eq!(file(&code, "return.txt").after, "one␍hidden\n");
    assert!(file(&code, "kept.bin").notes[0].starts_with("Git LFS"));
    assert!(file(&code, "crlf.txt").notes[0].starts_with("Its line ends"));
}

/// What the code or the project's configuration names is a program that must
/// not run, and a filter's text is not what the pull request has.
#[test]
#[cfg(unix)]
fn nothing_that_the_code_names_runs() {
    let world = World::new();
    let ran = world.path("ran");
    let touch = format!("touch {ran}; cat");
    world.pull(12, || {
        world.write(".gitattributes", "* diff=evil filter=evil merge=evil\n");
        world.write("a.txt", "as it is\n");
        let module = format!("[submodule \"x\"]\n\tpath = x\n\turl = ext::sh -c \"touch {ran}\"\n");
        world.write(".gitmodules", &module);
    });
    for (key, value) in [
        ("filter.evil.smudge", touch.as_str()),
        ("filter.evil.clean", &touch),
        ("diff.evil.textconv", &touch),
        ("diff.evil.command", &touch),
        ("diff.external", &touch),
        ("core.fsmonitor", &touch),
        ("core.sshCommand", &touch),
        ("credential.helper", &format!("!{touch}")),
    ] {
        world.git("project", &["config", key, value]);
    }
    let hook = world.folder().join(".git/hooks/reference-transaction");
    fs::write(&hook, format!("#!/bin/sh\ntouch {ran}\n")).unwrap();
    make_executable(&hook);
    let to = Destination {
        identity: None,
        ..world.to()
    };
    // The hook ran for the test's own `git`.
    let _ = fs::remove_file(&ran);
    let code = to.code(12, None, None).unwrap();
    assert_eq!(file(&code, "a.txt").after, "as it is\n");
    assert!(!Path::new(&ran).exists());
}

/// Its folder is gone after it, also when it failed.
#[test]
fn leaves_no_folder() {
    let world = World::new();
    world.pull(13, || world.write("a.txt", "x\n"));
    let to = world.to();
    let deadline = Instant::now() + READ_LIMIT;
    let scratch = Scratch::to_read(&to.address, deadline).unwrap();
    let folder = scratch.env_value("HOME");
    assert!(Path::new(&folder).is_dir());
    drop(scratch);
    assert!(!Path::new(&folder).exists());
}

/// It is a stranger's, and a plugin brings it.
#[test]
fn the_text_of_a_pull_request_has_a_limit() {
    let long = "é".repeat(MAX_BODY_CHARS + 1);
    let text = PullRequestText::new(&long, &long);
    assert_eq!(text.title.chars().count(), MAX_TITLE_CHARS);
    assert_eq!(text.body.chars().count(), MAX_BODY_CHARS);
    assert!(text.is_cut);
    let short = PullRequestText::new("A title", "Why\n\nHow");
    assert!(!short.is_cut);
    assert_eq!((&*short.title, &*short.body), ("A title", "Why\n\nHow"));
}

/// Notes about a file that changed since they were written may be wrong.
#[test]
fn says_what_changed_after_the_text_was_written() {
    let world = World::new();
    let mut first = String::new();
    world.pull(13, || {
        world.write("a.txt", "one\n");
        world.write("b.txt", "one\n");
        world.git("project", &["add", "-A"]);
        world.git("project", &["commit", "-qm", "first"]);
        first = world
            .git("project", &["rev-parse", "HEAD"])
            .trim()
            .to_owned();
        world.write("b.txt", "two\n");
    });
    let to = world.to();
    let since = |commit: &str| {
        let mut text = PullRequestText::new("Title", "Body");
        text.written_for = Some(commit.to_owned());
        to.code(13, None, Some(text)).unwrap().changed_since
    };
    let changed = since(&first).unwrap();
    assert_eq!(changed.into_iter().collect::<Vec<_>>(), ["b.txt"]);
    let other = "0".repeat(first.len());
    for unknown in [&*other, &first[..7], "--all", "HEAD", "", "main"] {
        assert_eq!(since(unknown), None, "{unknown}");
    }
}
