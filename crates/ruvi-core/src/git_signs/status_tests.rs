//! The marks of the file tree, each in a repository of its own.

use std::fs;
use std::path::Path;

use super::super::tests::{git, repository};
use super::FileState::{Added, Conflict, Deleted, Modified, Staged, Untracked};
use super::GitStatus;
use super::read::{Hashes, read};

fn states(status: &GitStatus) -> Vec<(&str, super::FileState)> {
    let files = status.files.iter();
    files
        .map(|(path, &state)| (path.to_str().unwrap(), state))
        .collect()
}

#[test]
fn each_way_a_file_differs_has_its_mark() {
    let dir = repository("same.txt", "a\n");
    let root = dir.path();
    for name in ["edited.txt", "gone.txt", "staged.txt", "both.txt"] {
        fs::write(root.join(name), "a\n").unwrap();
    }
    fs::write(root.join(".gitignore"), "ignored.txt\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "more"]);

    fs::write(root.join("edited.txt"), "b\n").unwrap();
    fs::remove_file(root.join("gone.txt")).unwrap();
    fs::write(root.join("staged.txt"), "b\n").unwrap();
    fs::write(root.join("both.txt"), "b\n").unwrap();
    git(root, &["add", "staged.txt", "both.txt"]);
    fs::write(root.join("both.txt"), "c\n").unwrap();
    fs::create_dir(root.join("sub")).unwrap();
    fs::write(root.join("sub/new.txt"), "a\n").unwrap();
    fs::write(root.join("added.txt"), "a\n").unwrap();
    git(root, &["add", "added.txt"]);
    fs::write(root.join("ignored.txt"), "a\n").unwrap();

    let mut hashes = Hashes::default();
    let status = read(root, &mut hashes);
    assert_eq!(
        states(&status),
        [
            ("added.txt", Added),
            ("both.txt", Modified),
            ("edited.txt", Modified),
            ("gone.txt", Deleted),
            ("staged.txt", Staged),
            ("sub/new.txt", Untracked),
        ]
    );
    assert_eq!(status.folder(Path::new("sub")), Some(Untracked));
    assert_eq!(status.folder(Path::new("su")), None);
    // Hashes kept from the first read give the same.
    assert_eq!(read(root, &mut hashes), status);
}

#[test]
fn a_subfolder_is_read_by_the_paths_from_it() {
    let dir = repository("top.txt", "a\n");
    let sub = dir.path().join("sub");
    fs::create_dir(&sub).unwrap();
    fs::write(sub.join("f.txt"), "a\n").unwrap();
    git(dir.path(), &["add", "."]);
    fs::write(dir.path().join("top.txt"), "b\n").unwrap();

    let status = read(&sub, &mut Hashes::default());
    assert_eq!(states(&status), [("f.txt", Added)]);
}

#[test]
fn a_folder_outside_a_repository_has_no_marks() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("f.txt"), "a\n").unwrap();
    assert_eq!(
        read(dir.path(), &mut Hashes::default()),
        GitStatus::default()
    );
}

#[test]
fn an_unmerged_file_is_a_conflict() {
    let dir = repository("f.txt", "a\n");
    let root = dir.path();
    git(root, &["checkout", "-qb", "other"]);
    fs::write(root.join("f.txt"), "b\n").unwrap();
    git(root, &["commit", "-qam", "b"]);
    git(root, &["checkout", "-q", "-"]);
    fs::write(root.join("f.txt"), "c\n").unwrap();
    git(root, &["commit", "-qam", "c"]);
    let merge = std::process::Command::new("git")
        .current_dir(root)
        // With no name to merge as, Git stops before the conflict.
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(["merge", "-q", "other"])
        .output()
        .unwrap();
    assert!(!merge.status.success());

    let status = read(root, &mut Hashes::default());
    assert_eq!(states(&status), [("f.txt", Conflict)]);
}

#[test]
fn reading_the_marks_runs_no_filter_of_the_repository() {
    let dir = repository("f.txt", "a\n");
    let root = dir.path();
    let ran = root.join("ran");
    let filter = format!("touch {}; cat", ran.display());
    for key in ["filter.evil.clean", "filter.evil.smudge"] {
        git(root, &["config", key, &filter]);
    }
    fs::write(root.join(".gitattributes"), "* filter=evil\n").unwrap();
    fs::write(root.join("f.txt"), "b\n").unwrap();

    let status = read(root, &mut Hashes::default());
    assert_eq!(status.file(Path::new("f.txt")), Some(Modified));
    assert!(!ran.exists());
}
