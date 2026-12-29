use std::path::PathBuf;

use super::{FileState, file_states};
use crate::git_signs::tests::{git, repository};

fn paths(names: &[&str]) -> Vec<PathBuf> {
    names.iter().map(PathBuf::from).collect()
}

#[test]
fn each_change_has_its_state() {
    let dir = repository("same", "a\n");
    let root = dir.path();
    for name in ["edited", "staged"] {
        std::fs::write(root.join(name), "old\n").unwrap();
    }
    git(root, &["add", "--", "edited", "staged"]);
    git(root, &["commit", "-qm", "two"]);
    std::fs::write(root.join("edited"), "new\n").unwrap();
    std::fs::write(root.join("staged"), "new\n").unwrap();
    git(root, &["add", "--", "staged"]);
    std::fs::write(root.join("added"), "a\n").unwrap();
    git(root, &["add", "--", "added"]);
    std::fs::write(root.join("loose"), "a\n").unwrap();
    std::fs::write(root.join(".gitignore"), "skipped\n").unwrap();
    std::fs::write(root.join("skipped"), "a\n").unwrap();

    let asked = paths(&["same", "edited", "staged", "added", "loose", "skipped"]);
    let states: Vec<_> = file_states(root, &asked).into_iter().collect();

    assert_eq!(
        states,
        [
            (PathBuf::from("added"), FileState::Added),
            (PathBuf::from("edited"), FileState::Modified),
            (PathBuf::from("loose"), FileState::Untracked),
            (PathBuf::from("staged"), FileState::Modified),
        ]
    );
}

#[test]
fn a_file_in_a_folder_is_named_from_the_root() {
    let dir = repository("top", "a\n");
    let root = dir.path();
    std::fs::create_dir(root.join("sub")).unwrap();
    std::fs::write(root.join("sub/new"), "a\n").unwrap();

    let states = file_states(root, &paths(&["sub/new"]));

    assert_eq!(
        states.get(&PathBuf::from("sub/new")),
        Some(&FileState::Untracked)
    );
}

#[test]
fn a_clean_filter_of_the_repository_never_runs() {
    let dir = repository("file", "a\n");
    let root = dir.path();
    let ran = root.join("ran");
    let filter = format!("touch '{}'; cat", ran.display());
    git(root, &["config", "filter.bad.clean", &filter]);
    std::fs::write(root.join(".gitattributes"), "* filter=bad\n").unwrap();
    std::fs::write(root.join("file"), "b\n").unwrap();

    let states = file_states(root, &paths(&["file"]));

    assert_eq!(
        states.get(&PathBuf::from("file")),
        Some(&FileState::Modified)
    );
    assert!(!ran.exists());
}

#[test]
fn outside_a_repository_nothing_has_a_state() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("file"), "a\n").unwrap();

    assert!(file_states(dir.path(), &paths(&["file", "missing"])).is_empty());
}
