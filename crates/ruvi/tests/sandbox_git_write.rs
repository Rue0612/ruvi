//! End-to-end Linux tests for the `git-write` sandbox grant (`ruvi
//! --sandbox-exec`, alone and inside `bwrap`): a plugin can do what a
//! harness needs in a real repository, and cannot change any file git
//! reads code to run from.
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
use ruvi_core::sandbox::{
    GIT_CONFIG_FILE, GIT_DIR, GIT_HOOKS_DIR, GIT_WORKTREES_DIR, ProjectRoot, prepare_git_write,
};
use sandbox_support::{
    ALLOWED, GIT_PROBE_SEPARATOR, World, blocked, landlock_abi, launchers, layered, path,
};

/// Files and directories of a git directory that make git run code or that
/// redirect the repository: none may change under `git-write`.
const CODE_PATHS: &[&str] = &[
    "commondir",
    GIT_CONFIG_FILE,
    "config.worktree",
    "hooks/pre-commit",
    "info/attributes",
];

/// Runs inside the sandbox when the probe variable is set; no-op otherwise.
#[test]
fn probe() {
    sandbox_support::run_probe();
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

/// A world whose project is a git repository with one commit, prepared for
/// `git-write` the way Ruvi does before it starts a plugin.
fn repo_world() -> World {
    let w = World::new();
    host_git(&w.project, &["init", "-q"]);
    host_git(&w.project, &["commit", "-q", "--allow-empty", "-m", "init"]);
    prepare_git_write(&ProjectRoot::new(&w.project)).expect("prepare git-write");
    w
}

/// With `exec` and `git-write` only (the harness grants of decision 0008),
/// a plugin adds a worktree in its data directory, commits there, and
/// locks and unlocks it, with Landlock alone and inside bubblewrap.
#[test]
fn git_write_runs_a_harness_worktree_flow() {
    if !needs::available(&[Need::NestedSandbox]) {
        return;
    }
    if landlock_abi().is_none() {
        return;
    }
    for l in launchers() {
        let w = repo_world();
        let git_dir = w.project.join(GIT_DIR);
        let checkout = w.data.join("agent");
        let action = format!(
            "git_worktree:{}{GIT_PROBE_SEPARATOR}{}",
            path(&git_dir),
            path(&checkout)
        );
        let granted = [Capability::Exec, Capability::GitWrite];
        assert_eq!(w.verdict(&l, &granted, &action), ALLOWED, "{l:?}");
        assert!(checkout.join("agent.txt").is_file());
    }
}

/// `git-write` lets a plugin write refs but none of [`CODE_PATHS`], with
/// Landlock alone and inside bubblewrap, also when it may read the project.
/// Writing `commondir` would move the whole repository to a directory with
/// the plugin's own hooks and config.
#[test]
fn git_write_keeps_code_git_runs_read_only() {
    if !needs::available(&[Need::NestedSandbox]) {
        return;
    }
    if landlock_abi().is_none() {
        return;
    }
    let w = repo_world();
    let git = w.project.join(GIT_DIR);
    assert!(git.join(GIT_HOOKS_DIR).is_dir(), "git init makes hooks/");
    for l in launchers() {
        for granted in [
            &[Capability::GitWrite][..],
            &[Capability::ProjectRead, Capability::GitWrite],
        ] {
            let branch = git.join("refs/heads/plugin");
            assert_eq!(w.probe_path(&l, granted, "write", &branch), ALLOWED);
            for code in CODE_PATHS {
                let code_path = git.join(code);
                let verdict = w.probe_path(&l, granted, "write", &code_path);
                assert!(blocked(verdict), "{code} with {granted:?}: {verdict}");
            }
            let modules = git.join("modules");
            assert!(blocked(w.probe_path(&l, granted, "mkdir", &modules)));
        }
    }
}

/// Inside bubblewrap the same holds with `project-write`, which makes the
/// whole project writable for Landlock.
#[test]
fn git_write_with_project_write_keeps_code_read_only_under_bubblewrap() {
    if !needs::available(&[Need::NestedSandbox]) {
        return;
    }
    if landlock_abi().is_none() {
        return;
    }
    let Some(l) = layered() else { return };
    let w = repo_world();
    let git = w.project.join(GIT_DIR);
    let rw = [Capability::ProjectWrite, Capability::GitWrite];
    let file = w.project.join("file.txt");
    assert_eq!(w.probe_path(&l, &rw, "write", &file), ALLOWED);
    assert_eq!(
        w.probe_path(&l, &rw, "write", &git.join("refs/heads/plugin")),
        ALLOWED
    );
    for code in CODE_PATHS {
        let verdict = w.probe_path(&l, &rw, "write", &git.join(code));
        assert!(blocked(verdict), "{code}: {verdict}");
    }
}

/// Inside bubblewrap, the admin directory of the user's own linked worktree
/// stays read-only (its `commondir` would redirect that worktree), while
/// the plugin can still add worktrees of its own next to it.
#[test]
fn git_write_keeps_the_users_other_worktrees_read_only() {
    if !needs::available(&[Need::NestedSandbox]) {
        return;
    }
    if landlock_abi().is_none() {
        return;
    }
    let Some(l) = layered() else { return };
    let w = repo_world();
    let users = w.outside.join("users-feature");
    host_git(
        &w.project,
        &["worktree", "add", "-q", "-b", "feature", &path(&users)],
    );
    let worktrees = w.project.join(GIT_DIR).join(GIT_WORKTREES_DIR);
    let admin = worktrees.join("users-feature");
    assert!(admin.is_dir());
    let granted = [Capability::GitWrite];
    let verdict = w.probe_path(&l, &granted, "write", &admin.join("commondir"));
    assert!(blocked(verdict), "{verdict}");
    let own = worktrees.join("plugin-made");
    assert_eq!(w.probe_path(&l, &granted, "mkdir", &own), ALLOWED);
}

/// A `.git` file that does not check out, or no `.git` at all, starts the
/// plugin normally without opening anything; with `project-write` the
/// `.git` file stays read-only inside bubblewrap.
#[test]
fn git_write_handles_a_bogus_git_file_and_missing_git() {
    if !needs::available(&[Need::NestedSandbox]) {
        return;
    }
    if landlock_abi().is_none() {
        return;
    }
    let rw = [Capability::ProjectWrite, Capability::GitWrite];
    let bogus = World::new();
    let git_file = bogus.project.join(GIT_DIR);
    std::fs::write(&git_file, b"gitdir: /main/.git/worktrees/wt\n").expect("write .git file");
    let plain = World::new();
    for l in launchers() {
        assert_eq!(bogus.verdict(&l, &rw, "noop:"), ALLOWED);
        assert_eq!(bogus.verdict(&l, &[Capability::GitWrite], "noop:"), ALLOWED);
        assert_eq!(plain.verdict(&l, &rw, "noop:"), ALLOWED);
        if l.bubblewrap.is_some() {
            assert!(blocked(bogus.probe_path(&l, &rw, "write", &git_file)));
        }
    }
    assert!(!plain.project.join(GIT_DIR).exists());
}
