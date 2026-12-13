//! Tests for agent worktrees: pure helpers, then real git repositories in
//! temporary directories (create, list, the no-lost-work guards of remove).

use std::path::{Path, PathBuf};
use std::process::Command;

use super::*;

fn run_git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// Every `ruvi/agent/*` branch, one per line.
fn agent_refs(repo: &Path) -> String {
    run_git(
        repo,
        &[
            "for-each-ref",
            "--format=%(refname:short)",
            "refs/heads/ruvi/agent/",
        ],
    )
}

/// A repository with one commit, plus a separate data directory.
struct Fixture {
    _tmp: tempfile::TempDir,
    repo: PathBuf,
    data: PathBuf,
}

fn fixture() -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("project");
    let data = tmp.path().join("data");
    std::fs::create_dir_all(&repo).unwrap();
    run_git(&repo, &["init", "--quiet", "--initial-branch=main"]);
    std::fs::write(repo.join("a.txt"), "one\n").unwrap();
    run_git(&repo, &["add", "a.txt"]);
    run_git(&repo, &["commit", "--quiet", "-m", "init"]);
    // Canonical path, so it compares equal to what git reports (macOS /tmp
    // is a symlink).
    let repo = repo.canonicalize().unwrap();
    Fixture {
        _tmp: tmp,
        repo,
        data,
    }
}

#[test]
fn agent_names_are_safe_for_branches_and_paths() {
    for ok in ["claude", "codex-2", "a", &"x".repeat(MAX_AGENT_NAME_LEN)] {
        assert!(validate_agent_name(ok).is_ok(), "{ok}");
    }
    let too_long = "x".repeat(MAX_AGENT_NAME_LEN + 1);
    for bad in ["", "-x", "Claude", "a/b", "a..b", "a b", "../x", &too_long] {
        assert!(validate_agent_name(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn next_id_takes_the_smallest_free_number() {
    assert_eq!(next_id("claude", &[]), "claude-1");
    let taken = ["claude-1".to_owned(), "claude-3".to_owned()];
    assert_eq!(next_id("claude", &taken), "claude-2");
}

#[test]
fn project_key_keeps_name_and_separates_same_named_projects() {
    let a = project_key(Path::new("/home/rue/a/ruvi"));
    let b = project_key(Path::new("/home/rue/b/ruvi"));
    assert!(a.starts_with("ruvi-"), "{a}");
    assert_ne!(a, b, "same name, different paths");
    assert_eq!(a, project_key(Path::new("/home/rue/a/ruvi")), "stable");
}

#[test]
fn porcelain_keeps_only_agent_branches() {
    let text = "worktree /p\nHEAD 1\nbranch refs/heads/main\n\n\
                worktree /w/claude-1\nHEAD 2\nbranch refs/heads/ruvi/agent/claude-1\n\n\
                worktree /w/gone-1\nHEAD 3\nbranch refs/heads/ruvi/agent/gone-1\nprunable gitdir file points to non-existent location\n\n\
                worktree /d\nHEAD 4\ndetached\n";
    let list = agent_worktrees(parse_porcelain(text));
    assert_eq!(
        list,
        [
            AgentWorktree {
                id: "claude-1".into(),
                path: "/w/claude-1".into(),
                branch: "ruvi/agent/claude-1".into(),
                missing: false,
            },
            AgentWorktree {
                id: "gone-1".into(),
                path: "/w/gone-1".into(),
                branch: "ruvi/agent/gone-1".into(),
                missing: true,
            },
        ]
    );
}

#[test]
fn create_makes_a_branch_and_a_worktree_outside_the_project() {
    let f = fixture();
    let store = WorktreeStore::open(&f.repo, &f.data).unwrap();
    assert_eq!(store.repo_root(), f.repo);

    let first = store.create("claude").unwrap();
    let second = store.create("claude").unwrap();
    assert_eq!(
        (first.id.as_str(), second.id.as_str()),
        ("claude-1", "claude-2")
    );
    assert_eq!(first.branch, "ruvi/agent/claude-1");
    assert!(first.path.starts_with(f.data.join(WORKTREES_DIR)));
    assert!(!first.path.starts_with(&f.repo), "outside the project");
    assert_eq!(
        std::fs::read_to_string(first.path.join("a.txt")).unwrap(),
        "one\n"
    );

    let ids: Vec<_> = store.list().unwrap().into_iter().map(|w| w.id).collect();
    assert_eq!(ids, ["claude-1", "claude-2"]);
    // The user's checkout is untouched.
    assert_eq!(run_git(&f.repo, &["branch", "--show-current"]), "main");
}

#[test]
fn opening_from_an_agent_worktree_finds_the_same_store() {
    let f = fixture();
    let store = WorktreeStore::open(&f.repo, &f.data).unwrap();
    let wt = store.create("claude").unwrap();
    let inner = WorktreeStore::open(&wt.path, &f.data).unwrap();
    assert_eq!(inner.repo_root(), store.repo_root());
    assert_eq!(inner.base(), store.base());
}

#[test]
fn create_rejects_bad_names_and_non_repos() {
    let f = fixture();
    let store = WorktreeStore::open(&f.repo, &f.data).unwrap();
    assert!(matches!(
        store.create("../evil"),
        Err(WorktreeError::InvalidName(_))
    ));
    let not_repo = tempfile::tempdir().unwrap();
    assert!(matches!(
        WorktreeStore::open(not_repo.path(), &f.data),
        Err(WorktreeError::NotARepo(_))
    ));
}

#[test]
fn remove_refuses_to_lose_uncommitted_or_unmerged_work() {
    let f = fixture();
    let store = WorktreeStore::open(&f.repo, &f.data).unwrap();
    let wt = store.create("claude").unwrap();

    std::fs::write(wt.path.join("a.txt"), "changed\n").unwrap();
    assert!(matches!(
        store.remove("claude-1", false),
        Err(WorktreeError::Dirty(_))
    ));

    run_git(&wt.path, &["commit", "--quiet", "-am", "agent work"]);
    assert!(matches!(
        store.remove("claude-1", false),
        Err(WorktreeError::Unmerged(_))
    ));
    assert!(wt.path.exists(), "nothing removed after a refusal");

    store.remove("claude-1", true).unwrap();
    assert!(!wt.path.exists());
    assert_eq!(store.list().unwrap(), [] as [_; 0]);
    assert_eq!(agent_refs(&f.repo), "");
}

#[test]
fn remove_of_a_merged_clean_worktree_needs_no_discard() {
    let f = fixture();
    let store = WorktreeStore::open(&f.repo, &f.data).unwrap();
    let wt = store.create("claude").unwrap();
    store.remove(&wt.id, false).unwrap();
    assert!(!wt.path.exists());
    assert!(matches!(
        store.remove(&wt.id, false),
        Err(WorktreeError::NotFound(_))
    ));
}

#[test]
fn a_worktree_deleted_by_hand_is_listed_as_missing_then_cleaned() {
    let f = fixture();
    let store = WorktreeStore::open(&f.repo, &f.data).unwrap();
    let wt = store.create("claude").unwrap();
    std::fs::remove_dir_all(&wt.path).unwrap();
    // The branch (and any work on it) stays, listed as missing.
    let list = store.list().unwrap();
    assert_eq!(list.len(), 1);
    assert!(list[0].missing && list[0].id == "claude-1");
    // The branch name stays taken, so a new worktree never reuses it.
    assert_eq!(store.create("claude").unwrap().id, "claude-2");
    // Removing it deletes just the branch.
    store.remove("claude-1", false).unwrap();
    assert_eq!(agent_refs(&f.repo), "ruvi/agent/claude-2");
}

/// A `core.fsmonitor` program in the repository's config (a plugin with
/// `project-write` can plant one) must not run when Ruvi runs git.
#[cfg(unix)]
#[test]
fn git_never_runs_a_planted_fsmonitor_program() {
    use std::os::unix::fs::PermissionsExt;

    let f = fixture();
    let marker = f.repo.parent().unwrap().join("fsmonitor-ran");
    let script = f.repo.parent().unwrap().join("fsmonitor.sh");
    std::fs::write(
        &script,
        format!("#!/bin/sh\ntouch '{}'\nexit 1\n", marker.display()),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    run_git(
        &f.repo,
        &["config", "core.fsmonitor", script.to_str().unwrap()],
    );
    let store = WorktreeStore::open(&f.repo, &f.data).unwrap();
    let wt = store.create("claude").unwrap();
    // `remove` runs `git status` in the worktree, which shares the config.
    store.remove(&wt.id, false).unwrap();
    assert!(!marker.exists(), "git ran the planted fsmonitor program");
}
