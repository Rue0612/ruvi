use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use tempfile::tempdir;

use super::is_ignored;

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(20)
}

fn git(dir: &Path, args: &[&str]) {
    let done = Command::new("git").current_dir(dir).args(args).output();
    assert!(done.unwrap().status.success(), "git {args:?}");
}

#[test]
fn only_an_untracked_file_the_rules_name_is_ignored() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "--quiet"]);
    fs::create_dir_all(root.join("out/deep")).unwrap();
    for name in [
        "kept.log",
        "mine.log",
        "a.rs",
        "out/deep/b.rs",
        "[a].rs",
        ":(x).log",
    ] {
        fs::write(root.join(name), "x").unwrap();
    }
    git(root, &["add", "kept.log"]);
    fs::write(root.join(".gitignore"), "*.log\nout/\n").unwrap();
    let ignored = |name: &str| is_ignored(&root.join(name), soon());
    assert_eq!(ignored("mine.log"), Some(true));
    assert_eq!(ignored(":(x).log"), Some(true), "not magic");
    assert_eq!(ignored("out/deep/b.rs"), Some(true));
    assert_eq!(ignored("kept.log"), Some(false), "tracked");
    assert_eq!(ignored("a.rs"), Some(false));
    assert_eq!(ignored("[a].rs"), Some(false));
}

#[test]
fn a_repository_git_cannot_read_is_not_known() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("a.rs"), "x").unwrap();
    assert_eq!(is_ignored(&dir.path().join("a.rs"), soon()), Some(false));
    fs::write(dir.path().join(".git"), "gitdir: nowhere").unwrap();
    assert_eq!(is_ignored(&dir.path().join("a.rs"), soon()), None);
}
