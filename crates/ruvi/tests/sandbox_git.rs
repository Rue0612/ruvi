//! End-to-end Linux tests of a project's Git data in the plugin sandbox
//! (`ruvi --sandbox-exec`, alone and inside `bwrap`): no capability lets a
//! plugin change it (decision 0072).
#![cfg(target_os = "linux")]

#[expect(
    clippy::allow_attributes,
    reason = "some sandbox test binaries use every helper so #[expect(dead_code)] is unfulfilled there"
)]
#[allow(
    dead_code,
    reason = "each sandbox test binary uses part of the helpers"
)]
mod sandbox_support;

#[path = "../../test-support/needs.rs"]
mod needs;

use needs::Need;
use std::path::Path;
use std::process::Command;

use ruvi_core::plugin_api::Capability;
use ruvi_core::sandbox::{GIT_DIR, SandboxLauncher};
use sandbox_support::{ALLOWED, World, blocked, landlock_abi, launchers, path};

/// Files a plugin could try to write in a Git directory: the data, the
/// records of worktrees, and what Git runs code from.
const GIT_FILES: &[&str] = &[
    "HEAD",
    "commondir",
    "config",
    "config.worktree",
    "hooks/pre-commit",
    "index",
    "info/attributes",
    "info/new",
    "logs/HEAD",
    "objects/new",
    "objects/info/new",
    "packed-refs",
    "refs/heads/new",
    "worktrees/feature/commondir",
    "worktrees/feature/gitdir",
];

/// Runs inside the sandbox when the probe variable is set; no-op otherwise.
#[test]
fn probe() {
    sandbox_support::run_probe();
}

fn can_run() -> bool {
    needs::available(&[Need::NestedSandbox]) && landlock_abi().is_some()
}

/// Runs host `git` in `dir`, ignoring the host's git config.
fn host_git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(["-c", "user.name=ruvi", "-c", "user.email=ruvi@localhost"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .status()
        .expect("git is installed");
    assert!(status.success(), "git {args:?}");
}

/// A world whose project is a git repository with one commit, and the linked
/// worktree `feature` of it outside the project.
fn repo_world() -> World {
    let w = World::new();
    host_git(&w.project, &["init", "-q"]);
    host_git(&w.project, &["commit", "-q", "--allow-empty", "-m", "init"]);
    let feature = path(&w.outside.join("feature"));
    host_git(&w.project, &["worktree", "add", "-qb", "feature", &feature]);
    w
}

/// All that a plugin can be allowed and that `launcher` keeps out of `.git`.
/// Landlock alone can't take a folder out of a project that may be written.
fn all_grants(launcher: &SandboxLauncher) -> Vec<Capability> {
    let kept = |cap: &Capability| launcher.bubblewrap.is_some() || *cap != Capability::ProjectWrite;
    Capability::ALL.into_iter().filter(kept).collect()
}

#[test]
fn no_capability_changes_the_git_data() {
    if !can_run() {
        return;
    }
    let w = repo_world();
    let git = w.project.join(GIT_DIR);
    for l in launchers() {
        let all = all_grants(&l);
        assert_eq!(w.probe_path(&l, &all, "read", &git.join("HEAD")), ALLOWED);
        for file in GIT_FILES {
            let verdict = w.probe_path(&l, &all, "write", &git.join(file));
            assert!(blocked(verdict), "{l:?}: {file}: {verdict}");
        }
        for folder in ["modules", "refs/new", "worktrees/new"] {
            let verdict = w.probe_path(&l, &all, "mkdir", &git.join(folder));
            assert!(blocked(verdict), "{l:?}: {folder}: {verdict}");
        }
    }
}

/// The repository of a linked worktree is outside the project, and the file
/// that says where it is stays as it was.
#[test]
fn no_capability_changes_the_repository_of_a_linked_worktree() {
    if !can_run() {
        return;
    }
    let mut w = repo_world();
    let git = w.project.join(GIT_DIR);
    w.project = w.outside.join("feature");
    for l in launchers() {
        let all = all_grants(&l);
        for file in GIT_FILES {
            let verdict = w.probe_path(&l, &all, "write", &git.join(file));
            assert!(blocked(verdict), "{l:?}: {file}: {verdict}");
        }
        let link = w.project.join(GIT_DIR);
        assert!(blocked(w.probe_path(&l, &all, "write", &link)), "{l:?}");
    }
}

/// What `:help plugin-sandbox` tells a plugin that makes commits to do.
#[test]
fn a_plugin_commits_in_a_repository_of_its_own() {
    if !can_run() {
        return;
    }
    for l in launchers() {
        let w = repo_world();
        let repo = path(&w.data.join("repo"));
        let script = format!(
            "export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 && \
             git clone -q --no-hardlinks '{}' '{repo}' && cd '{repo}' && \
             git -c user.name=ruvi -c user.email=ruvi@localhost -c commit.gpgsign=false \
             commit -q --allow-empty -m agent",
            path(&w.project)
        );
        let granted = [Capability::ProjectRead, Capability::Exec];
        assert_eq!(
            w.verdict(&l, &granted, &format!("sh:{script}")),
            ALLOWED,
            "{l:?}"
        );
    }
}

/// A `.git` file that leads nowhere doesn't stop a plugin from starting, and
/// is kept too. A project without Git has nothing made in it.
#[test]
fn a_project_without_a_repository_starts() {
    if !can_run() {
        return;
    }
    let bogus = World::new();
    let git_file = bogus.project.join(GIT_DIR);
    std::fs::write(&git_file, b"gitdir: /main/.git/worktrees/wt\n").expect("write .git file");
    let plain = World::new();
    for l in launchers() {
        let all = all_grants(&l);
        assert_eq!(bogus.verdict(&l, &all, "noop:"), ALLOWED);
        assert_eq!(plain.verdict(&l, &all, "noop:"), ALLOWED);
        assert!(blocked(bogus.probe_path(&l, &all, "write", &git_file)));
    }
    assert!(!plain.project.join(GIT_DIR).exists());
}
