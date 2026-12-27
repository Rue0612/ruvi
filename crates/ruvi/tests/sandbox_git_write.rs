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
use ruvi_core::sandbox::{GIT_CONFIG_FILE, GIT_DIR, GIT_HOOKS_DIR, GIT_WORKTREES_DIR};
use sandbox_support::{
    ALLOWED, GIT_PROBE_BRANCH, GIT_PROBE_SEPARATOR, World, blocked, landlock_abi, launchers,
    layered, path,
};

/// Files and directories of a git directory that make git run code or that
/// redirect the repository: none may change under `git-write`.
const CODE_PATHS: &[&str] = &[
    "commondir",
    GIT_CONFIG_FILE,
    "config.worktree",
    "hooks/pre-commit",
    "info/attributes",
    "logs/HEAD",
    "logs/refs/heads/new",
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

/// A world whose project is a git repository with one commit.
fn repo_world() -> World {
    let w = World::new();
    host_git(&w.project, &["init", "-q"]);
    host_git(&w.project, &["commit", "-q", "--allow-empty", "-m", "init"]);
    w
}

/// With `exec` and `git-write` only (the harness grants of decision 0008),
/// a plugin adds a worktree in its data directory, with its record there too,
/// commits, and locks and unlocks it, with Landlock alone and inside
/// bubblewrap. The branch is in the project.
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
        assert!(!git_dir.join(GIT_WORKTREES_DIR).exists());
        host_git(
            &w.project,
            &["cat-file", "-e", &format!("{GIT_PROBE_BRANCH}:agent.txt")],
        );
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

/// A plugin can't make a link or a pipe in the Git data, or move a link in,
/// alone or in a folder. Its data directory can have links.
#[test]
fn git_write_makes_no_links_in_the_git_data() {
    if !needs::available(&[Need::NestedSandbox]) {
        return;
    }
    if landlock_abi().is_none() {
        return;
    }
    let granted = [Capability::Exec, Capability::GitWrite];
    for l in launchers() {
        let w = repo_world();
        let git = w.project.join(GIT_DIR);
        let own = w.data.join("link");
        assert_eq!(w.probe_path(&l, &granted, "symlink", &own), ALLOWED);
        for dir in ["objects", "refs/heads"] {
            let link = git.join(dir).join("link");
            let made = w.probe_path(&l, &granted, "symlink", &link);
            assert!(blocked(made), "{l:?}: {dir}: {made}");
            let moved = format!("rename:{}{GIT_PROBE_SEPARATOR}{}", path(&own), path(&link));
            assert_ne!(w.verdict(&l, &granted, &moved), ALLOWED, "{l:?}: {dir}");
            assert!(link.symlink_metadata().is_err());
            let folder = w.data.join(format!("with-link-{}", dir.replace('/', "-")));
            std::fs::create_dir(&folder).expect("mkdir");
            std::os::unix::fs::symlink("target", folder.join("link")).expect("symlink");
            let moved = format!(
                "rename:{}{GIT_PROBE_SEPARATOR}{}",
                path(&folder),
                path(&link)
            );
            assert_ne!(w.verdict(&l, &granted, &moved), ALLOWED, "{l:?}: {dir}");
            let pipe = w.probe_path(&l, &granted, "mkfifo", &git.join(dir).join("pipe"));
            assert!(blocked(pipe), "{l:?}: {dir}: {pipe}");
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

/// No record of a worktree can be changed or made, with Landlock
/// alone and inside bubblewrap: neither one from before the plugin started nor
/// one that says it is the plugin's.
#[test]
fn git_write_only_reads_the_records_of_worktrees() {
    if !needs::available(&[Need::NestedSandbox]) {
        return;
    }
    if landlock_abi().is_none() {
        return;
    }
    let w = repo_world();
    let add = |name: &str, checkout: &Path| {
        let checkout = path(checkout);
        host_git(&w.project, &["worktree", "add", "-qb", name, &checkout]);
    };
    add("feature", &w.outside.join("feature"));
    add("in-data", &w.data.join("in-data"));
    let records = w.project.join(GIT_DIR).join(GIT_WORKTREES_DIR);
    let granted = [Capability::ProjectRead, Capability::GitWrite];
    for l in launchers() {
        for name in ["feature", "in-data"] {
            let record = records.join(name);
            assert_eq!(
                w.probe_path(&l, &granted, "read", &record.join("HEAD")),
                ALLOWED
            );
            for file in ["gitdir", "commondir", "HEAD", "config.worktree"] {
                let verdict = w.probe_path(&l, &granted, "write", &record.join(file));
                assert!(blocked(verdict), "{l:?}: {name}/{file}: {verdict}");
            }
        }
        let new = records.join("new");
        assert!(blocked(w.probe_path(&l, &granted, "mkdir", &new)), "{l:?}");
    }
}

/// The same for the first worktree the user adds while a plugin runs: the
/// folder of the records isn't there yet when it starts.
#[test]
fn git_write_does_not_make_the_folder_of_the_records() {
    if !needs::available(&[Need::NestedSandbox]) {
        return;
    }
    if landlock_abi().is_none() {
        return;
    }
    let w = repo_world();
    let records = w.project.join(GIT_DIR).join(GIT_WORKTREES_DIR);
    for l in launchers() {
        let verdict = w.probe_path(&l, &[Capability::GitWrite], "mkdir", &records);
        assert!(blocked(verdict), "{l:?}: {verdict}");
        assert!(!records.exists());
    }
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
