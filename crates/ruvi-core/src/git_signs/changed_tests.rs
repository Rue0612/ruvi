use std::path::Path;

use super::{FileState, Untold, changed_files};
use crate::git_signs::tests::{git, repository};

fn told(root: &Path) -> Vec<(String, FileState)> {
    let states = changed_files(root, || false).unwrap();
    let name = |path: &Path| path.to_str().unwrap().to_owned();
    states.iter().map(|(path, s)| (name(path), *s)).collect()
}

fn write(root: &Path, name: &str, text: &str) {
    let path = root.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn every_change_of_the_project_is_told() {
    let dir = repository("same", "a\n");
    let root = dir.path();
    for name in ["sub/edited", "staged", "gone", "removed", "untouched"] {
        write(root, name, "old\n");
    }
    write(root, ".gitignore", "skipped\n");
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "two"]);
    write(root, "sub/edited", "new\n");
    write(root, "staged", "new\n");
    write(root, "added", "a\n");
    git(root, &["add", "--", "staged", "added"]);
    std::fs::remove_file(root.join("gone")).unwrap();
    git(root, &["rm", "-q", "--", "removed"]);
    write(root, "sub/deep/loose", "a\n");
    write(root, "skipped", "a\n");

    let expected = [
        ("added", FileState::Added),
        ("gone", FileState::Deleted),
        ("removed", FileState::Deleted),
        ("staged", FileState::Modified),
        ("sub/deep/loose", FileState::Untracked),
        ("sub/edited", FileState::Modified),
    ];
    assert_eq!(told(root), expected.map(|(name, s)| (name.to_owned(), s)));
    let inside = told(&root.join("sub"));
    let names: Vec<_> = inside.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["deep/loose", "edited"]);
}

#[test]
fn before_the_first_commit_all_is_added() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q"]);
    write(dir.path(), "first", "a\n");
    git(dir.path(), &["add", "-A"]);
    assert_eq!(told(dir.path()), [("first".to_owned(), FileState::Added)]);
}

/// Why: `git status` would run it, and a project can come from anybody.
#[test]
fn a_clean_filter_of_the_repository_never_runs() {
    let dir = repository("file", "a\n");
    let root = dir.path();
    let filter = format!("touch '{}'; cat", root.join("ran").display());
    git(root, &["config", "filter.bad.clean", &filter]);
    write(root, ".git/info/attributes", "* filter=bad\n");
    write(root, "file", "b\n");
    assert_eq!(told(root), [("file".to_owned(), FileState::Modified)]);
    assert!(!root.join("ran").exists());
}

/// Why: a sparse checkout keeps most files out of the folder on purpose.
#[test]
fn files_a_sparse_checkout_leaves_out_are_not_deleted() {
    let dir = repository("here", "a\n");
    let root = dir.path();
    write(root, "far/away", "a\n");
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "two"]);
    git(root, &["update-index", "--skip-worktree", "--", "far/away"]);
    std::fs::remove_dir_all(root.join("far")).unwrap();
    assert_eq!(told(root), []);
}

#[cfg(unix)]
#[test]
fn links_and_repositories_inside_are_no_changes() {
    let dir = repository("file", "a\n");
    let root = dir.path();
    std::os::unix::fs::symlink("file", root.join("link")).unwrap();
    git(root, &["init", "-q", "inner"]);
    git(
        &root.join("inner"),
        &["commit", "--allow-empty", "-qm", "one"],
    );
    git(root, &["add", "--", "link", "inner"]);
    git(root, &["commit", "-qm", "two"]);
    git(
        &root.join("inner"),
        &["commit", "--allow-empty", "-qm", "two"],
    );
    assert_eq!(told(root), []);
}

#[test]
fn it_says_why_nothing_is_told() {
    let dir = tempfile::tempdir().unwrap();
    let outside = changed_files(dir.path(), || false);
    assert_eq!(outside, Err(Untold::NoRepository));
    let dir = repository("file", "a\n");
    assert_eq!(changed_files(dir.path(), || true), Err(Untold::Cancelled));
}
