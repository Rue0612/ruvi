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
    running_files(session).into_iter().map(|f| f.path).collect()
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
        running_files(&session),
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
    assert_eq!(waiting_files(&session), BTreeSet::from([0, 1]));
    assert_eq!(paths(&session), ["build.rs"], "the question is the same");

    session.files[0].decide(0, HunkDecision::Rejected, None);
    assert_eq!(waiting_files(&session), BTreeSet::new());
}
