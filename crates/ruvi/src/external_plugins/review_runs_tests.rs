//! Tests of finding the accepted files that can run on their own.

use std::fs;

use super::*;

const MACRO: &str = "[package]\nname = \"m\"\n[lib]\nproc-macro = true\n";

/// A review of `files` (path from `root`, whether accepted), each new.
fn review(root: &Path, files: &[(&str, &str, bool)]) -> ReviewSession {
    let files = files.iter().map(|(path, text, accepted)| {
        let mut file = ReviewFile::from_texts(root.join(path), None, None, "", text);
        if *accepted {
            file.hunks
                .iter_mut()
                .for_each(|h| h.decision = HunkDecision::Accepted);
        }
        file
    });
    ReviewSession {
        root: root.to_path_buf(),
        files: files.collect(),
        ..ReviewSession::default()
    }
}

fn paths(session: &ReviewSession) -> Vec<String> {
    running_files(session, &session.root)
        .into_iter()
        .map(|f| f.path)
        .collect()
}

#[test]
fn each_kind_of_file_is_known_by_its_path() {
    for (path, when) in [
        ("crates/x/build.rs", BUILD_CODE),
        ("Cargo.lock", BUILD_SETTINGS),
        ("crates/x/.cargo/config", BUILD_SETTINGS),
        (".Cargo/Config.toml", BUILD_SETTINGS),
        ("rust-toolchain.toml", BUILD_SETTINGS),
        ("rust-analyzer.toml", RUST_ANALYZER),
        (".husky/pre-commit", GIT_HOOK),
        (".vscode/tasks.json", CODE_EDITOR),
        (".claude/settings.json", AGENT_SETTINGS),
        (".mcp.json", AGENT_SETTINGS),
        ("docs/AGENTS.md", AGENT_TEXT),
        (".github/workflows/ci.yml", CI),
        ("Makefile", BUILD_SETTINGS),
        ("Justfile", BUILD_SETTINGS),
        ("CMakeLists.txt", BUILD_SETTINGS),
        ("package.json", BUILD_SETTINGS),
        ("pyproject.toml", BUILD_SETTINGS),
        ("setup.py", BUILD_CODE),
        ("conftest.py", BUILD_CODE),
        (".envrc", BUILD_SETTINGS),
        (".mise.toml", BUILD_SETTINGS),
        (".gitmodules", BUILD_SETTINGS),
        (".devcontainer/devcontainer.json", CONTAINER_SETTINGS),
        (".cursor/rules.md", AGENT_SETTINGS),
        (".cursorrules", AGENT_TEXT),
        (".windsurfrules", AGENT_TEXT),
        (".github/copilot-instructions.md", AGENT_TEXT),
    ] {
        assert_eq!(when_by_path(Path::new(path)), Some(when), "{path}");
    }
    for path in ["src/lib.rs", "README.md", "cargo/config.toml", "tools/a.sh"] {
        assert_eq!(when_by_path(Path::new(path)), None, "{path}");
    }
}

/// Rejected and undecided changes are not written, so they are not named.
/// Folders above the project don't count.
#[test]
fn only_accepted_files_inside_the_project_are_named() {
    let session = review(
        Path::new("/home/me/.claude/work"),
        &[
            ("build.rs", "fn main() {}\n", true),
            ("AGENTS.md", "Be good.\n", false),
            ("src/lib.rs", "fn a() {}\n", true),
        ],
    );
    assert_eq!(
        running_files(&session, &session.root),
        [RunningFile {
            path: "build.rs".to_owned(),
            when: BUILD_CODE,
        }]
    );
}

#[test]
fn a_procedural_macro_on_disk_or_in_the_review_runs_at_the_build() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("disk")).unwrap();
    fs::write(dir.path().join("disk/Cargo.toml"), MACRO).unwrap();
    let session = review(
        dir.path(),
        &[
            ("disk/src/lib.rs", "fn a() {}\n", true),
            ("disk/tests/a.rs", "fn a() {}\n", true),
            ("new/Cargo.toml", MACRO, true),
            ("new/src/lib.rs", "fn a() {}\n", true),
            ("refused/Cargo.toml", MACRO, false),
            ("refused/src/lib.rs", "fn a() {}\n", true),
        ],
    );
    assert_eq!(
        paths(&session),
        ["disk/src/lib.rs", "new/Cargo.toml", "new/src/lib.rs"]
    );
}

#[test]
fn a_build_script_with_another_name_runs_at_the_build() {
    let dir = tempfile::tempdir().unwrap();
    let manifest = "[package]\nname = \"a\"\nbuild = \"./gen/make.rs\"\n";
    fs::write(dir.path().join("Cargo.toml"), manifest).unwrap();
    let files = [
        ("gen/make.rs", "fn main() {}\n", true),
        ("src/make.rs", "fn a() {}\n", true),
    ];
    assert_eq!(paths(&review(dir.path(), &files)), ["gen/make.rs"]);
}

/// A file that goes runs no more, and what only its manifest made run is
/// ordinary code.
#[test]
fn a_deleted_file_runs_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join(MANIFEST_NAME), MACRO).unwrap();
    fs::write(root.join("build.rs"), "fn main() {}").unwrap();
    let mut session = review(root, &[("src/lib.rs", "new", true)]);
    for name in [MANIFEST_NAME, "build.rs"] {
        assert_eq!(paths(&session), ["src/lib.rs"], "{name}");
        let path = root.join(name);
        let on_disk = ruvi_core::io::load_file(&path).unwrap();
        let mut gone = ReviewFile::deletion_of(path, &on_disk);
        gone.hunks[0].decision = HunkDecision::Accepted;
        session.files.insert(0, gone);
        if name == MANIFEST_NAME {
            assert_eq!(paths(&session), [""; 0]);
            session.files.remove(0);
        }
    }
    assert_eq!(paths(&session), ["src/lib.rs"]);
}

/// A pull request has no files on disk: its manifests come with it, and one
/// can name a script outside its own folder (decision 0090).
#[test]
fn a_pull_request_brings_its_manifests() {
    let manifests = [
        ("m/Cargo.toml", MACRO),
        ("x/Cargo.toml", "[package]\nname = \"x\"\n"),
        ("y/Cargo.toml", "[package]\nbuild = \"../x/src/gen.rs\"\n"),
    ];
    let manifests = manifests.map(|(path, text)| (path.to_owned(), text.to_owned()));
    let manifests = manifests.into_iter().collect();
    let mut when = when_in(&manifests);
    assert_eq!(when("m/src/lib.rs"), Some(BUILD_CODE));
    assert_eq!(when("x/src/lib.rs"), None);
    assert_eq!(when("x/src/gen.rs"), Some(BUILD_CODE));
    assert_eq!(when("x/build.rs"), Some(BUILD_CODE));
    assert_eq!(when(".github/workflows/ci.yml"), Some(CI));
}

/// A file is marked before its yes when the manifest that makes it run waits
/// too, and one that was answered or that goes is not.
#[test]
fn a_file_that_waits_counts_with_the_manifest_as_proposed() {
    let dir = tempfile::tempdir().unwrap();
    let files = [
        (MANIFEST_NAME, MACRO, false),
        ("src/lib.rs", "fn a() {}\n", false),
        ("tests/a.rs", "fn a() {}\n", false),
        ("build.rs", "fn main() {}\n", true),
    ];
    let mut session = review(dir.path(), &files);
    let waiting = |session: &_| waiting_files(session, &BuildFiles::of_project(dir.path()));
    assert_eq!(waiting(&session), BTreeSet::from([0, 1]));
    assert_eq!(paths(&session), ["build.rs"], "the question is the same");

    session.files[0].decide(0, HunkDecision::Rejected, None);
    assert_eq!(waiting(&session), BTreeSet::new());
}

/// A manifest can name a script outside its own folder, on disk or in the
/// review, and the nearest manifest above the script says nothing of it.
#[test]
fn a_build_script_of_another_folder_runs_at_the_build() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let names = |script: &str| format!("[package]\nname = \"a\"\nbuild = {script}\n");
    for (folder, script) in [
        ("a", "\"../tools/gen.rs\"".to_owned()),
        ("b", "[\"one.rs\", \"./../tools/./x/../two.rs\"]".to_owned()),
        ("c", format!("{:?}", root.join("tools/whole.rs"))),
        ("d", "[\n  \"../tools/three.rs\",\n]".to_owned()),
        ("tools", "false".to_owned()),
    ] {
        fs::create_dir(root.join(folder)).unwrap();
        fs::write(root.join(folder).join(MANIFEST_NAME), names(&script)).unwrap();
    }
    let new = names("\"../tools/new.rs\"");
    let mut files = vec![
        ("tools/gen.rs", "fn main() {}\n", true),
        ("tools/two.rs", "fn main() {}\n", true),
        ("tools/whole.rs", "fn main() {}\n", true),
        ("tools/three.rs", "fn main() {}\n", true),
        ("tools/other.rs", "fn main() {}\n", true),
        ("new/Cargo.toml", &*new, true),
        ("tools/new.rs", "fn main() {}\n", true),
    ];
    let run = [
        "tools/gen.rs",
        "tools/two.rs",
        "tools/whole.rs",
        "tools/three.rs",
        "new/Cargo.toml",
        "tools/new.rs",
    ];
    assert_eq!(paths(&review(root, &files)), run);

    // On the map, a manifest that waits counts as proposed too.
    for file in &mut files {
        file.2 = false;
    }
    let session = review(root, &files);
    let waiting = waiting_files(&session, &BuildFiles::of_project(root));
    assert_eq!(waiting, BTreeSet::from([0, 1, 2, 3, 5, 6]));
}

/// What a manifest on disk names stops counting when the review changes or
/// deletes it.
#[test]
fn a_reviewed_manifest_replaces_the_one_on_disk() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("a")).unwrap();
    let path = root.join("a").join(MANIFEST_NAME);
    fs::write(&path, "[package]\nbuild = \"../gen.rs\"\n").unwrap();
    let files = [
        ("a/Cargo.toml", "[package]\nbuild = false\n", true),
        ("gen.rs", "fn main() {}\n", true),
    ];
    let mut session = review(root, &files);
    assert_eq!(paths(&session), ["a/Cargo.toml"]);
    let on_disk = ruvi_core::io::load_file(&path).unwrap();
    session.files[0] = ReviewFile::deletion_of(path, &on_disk);
    assert_eq!(paths(&session), ["gen.rs"], "the deletion still waits");
    session.files[0].hunks[0].decision = HunkDecision::Accepted;
    assert_eq!(paths(&session), [""; 0]);
}

/// Cargo knows a macro crate by its type too, and its source can be outside.
#[test]
fn every_way_to_declare_a_procedural_macro_counts() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for (folder, lib, is_macro) in [
        ("list", "crate-type = [\"proc-macro\"]", true),
        ("old", "crate_type = [\n  \"proc-macro\",\n]", true),
        ("text", "crate-type = \"proc-macro\"", true),
        ("quoted", "\"proc-macro\" = true", true),
        (
            "outside",
            "proc-macro = true\npath = \"../shared.rs\"",
            true,
        ),
        (
            "plain",
            "crate-type = [\"rlib\"]\npath = \"../lib.rs\"",
            false,
        ),
    ] {
        fs::create_dir(root.join(folder)).unwrap();
        fs::write(
            root.join(folder).join(MANIFEST_NAME),
            format!("[package]\nname = \"m\"\n[lib]\n{lib}\n"),
        )
        .unwrap();
        let source = format!("{folder}/src/lib.rs");
        let session = review(root, &[(&source, "fn a() {}\n", true)]);
        assert_eq!(!paths(&session).is_empty(), is_macro, "{folder}");
    }
    let files = [("shared.rs", "a\n", true), ("lib.rs", "a\n", true)];
    assert_eq!(paths(&review(root, &files)), ["shared.rs"]);
}

/// Nobody reads them, so a deletion counts too, and a manifest counts as it
/// was and as it will be.
#[test]
fn a_review_that_is_not_read_counts_more() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("old")).unwrap();
    fs::write(root.join("old/Cargo.toml"), MACRO).unwrap();
    let plain = "[package]\nname = \"m\"\n";
    let mut session = review(
        root,
        &[
            ("new/Cargo.toml", MACRO, false),
            ("new/src/lib.rs", "fn a() {}\n", false),
            ("old/src/lib.rs", "fn a() {}\n", false),
            ("src/lib.rs", "fn a() {}\n", false),
        ],
    );
    let file = |path: &str, before: &str, after: &str| {
        ReviewFile::from_texts(root.join(path), None, None, before, after)
    };
    let gone = root.join(".github/workflows/ci.yml");
    let gone = ReviewFile::deletion_from(gone, "on: push\n");
    session.files.push(file("old/Cargo.toml", MACRO, plain));
    session.files.push(gone);
    assert_eq!(paths(&session), [""; 0]);
    let unread = unread_files(&session, root);
    assert!(unread.is_sure);
    let unread: Vec<_> = unread.files.iter().map(|file| &*file.path).collect();
    assert_eq!(
        unread,
        [
            "new/Cargo.toml",
            "new/src/lib.rs",
            "old/src/lib.rs",
            "old/Cargo.toml",
            ".github/workflows/ci.yml",
        ]
    );
}

/// A search that ended early, or a manifest that can't be read, says so.
#[test]
fn what_was_not_read_is_known() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join(MANIFEST_NAME), "[package]\n").unwrap();
    fs::write(root.join("a.rs"), "").unwrap();
    // The folder itself counts.
    assert!(BuildFiles::of_first(root, 3).is_whole);
    assert!(!BuildFiles::of_first(root, 2).is_whole);
    fs::create_dir(root.join("b")).unwrap();
    fs::write(root.join("b").join(MANIFEST_NAME), [0xff]).unwrap();
    assert!(!BuildFiles::of_project(root).is_whole);
    fs::write(root.join(".gitignore"), "b\n").unwrap();
    assert!(BuildFiles::of_project(root).is_whole);
}
