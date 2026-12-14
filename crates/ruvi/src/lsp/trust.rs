//! Workspace trust prompt queue for language servers.

use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};

use ruvi_core::overlays::{DialogChoice, DialogSnapshot};
use ruvi_core::tab_context::resolve_worktree_main_root;

use crate::config::TrustedRoots;

/// Index of "Trust" in the trust dialog.
pub(super) const TRUST_CHOICE: usize = 0;
/// Index of "Not now" in the trust dialog; cancelling picks it.
pub(super) const NOT_NOW_CHOICE: usize = 1;

/// A question about trusting one workspace root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct TrustPrompt {
    pub(super) server: String,
    pub(super) root: PathBuf,
}

impl TrustPrompt {
    pub(super) fn dialog(&self) -> DialogSnapshot {
        DialogSnapshot::new(
            "Trust this folder?",
            vec![
                format!(
                    "The language server {} wants to start in {}.",
                    self.server,
                    self.root.display()
                ),
                "It can run code from this folder (build scripts, macros). \
                 Only trust projects you know."
                    .to_owned(),
            ],
            vec![
                DialogChoice::new("Trust", Some('y')),
                DialogChoice::new("Not now", Some('n')),
            ],
            NOT_NOW_CHOICE,
        )
    }
}

/// The user's answer to a [`TrustPrompt`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum TrustAnswer {
    Yes(PathBuf),
    No,
}

/// Roots waiting for an answer. Each root is asked about once per session.
#[derive(Debug, Default)]
pub(super) struct TrustPrompts {
    asked: BTreeSet<PathBuf>,
    pub(super) queue: VecDeque<TrustPrompt>,
}

impl TrustPrompts {
    pub(super) fn push(&mut self, server: String, root: PathBuf) {
        if self.asked.insert(root.clone()) {
            self.queue.push_back(TrustPrompt { server, root });
        }
    }

    pub(super) fn current(&self) -> Option<&TrustPrompt> {
        self.queue.front()
    }

    /// Takes the answer to the current prompt (an index into its
    /// dialog's choices). `None` when there is no prompt.
    pub(super) fn answer(&mut self, choice: usize) -> Option<TrustAnswer> {
        let prompt = self.queue.pop_front()?;
        Some(if choice == TRUST_CHOICE {
            TrustAnswer::Yes(prompt.root)
        } else {
            TrustAnswer::No
        })
    }
}

/// Returns `true` when `root` may auto-start language servers without prompting
/// the user.
///
/// A root is trusted only if:
/// 1. `root` (or a filesystem ancestor of `root`) is already persisted in
///    `trusted` (`trusted_roots.toml`), or
/// 2. `root` is a verified git worktree (bidirectional `.git` ↔
///    `<main>/.git/worktrees/<name>/gitdir` check via
///    [`resolve_worktree_main_root`]) whose main repository root is already in
///    `trusted`.
///
/// When this returns `false`, LSP MUST NOT auto-start and Ruvi must prompt the
/// user via [`TrustPrompts`].
#[cfg_attr(not(test), expect(dead_code, reason = "wired into LspSync in Wave 3"))]
#[must_use]
pub(crate) fn is_tab_root_trusted(trusted: &TrustedRoots, root: &Path) -> bool {
    if trusted.is_trusted(root) {
        return true;
    }
    resolve_worktree_main_root(root).is_some_and(|main_root| trusted.is_trusted(&main_root))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::process::Command;

    use tempfile::tempdir;

    use super::*;

    fn run_git(dir: &Path, args: &[&str]) {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "core.hooksPath=/dev/null"])
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_AUTHOR_NAME", "test")
            .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
            .env("GIT_COMMITTER_NAME", "test")
            .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
            .output()
            .expect("git must be installed to run worktree trust tests");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn init_repo_with_commit(dir: &Path) {
        fs::create_dir_all(dir).unwrap();
        run_git(dir, &["init", "--quiet", "--initial-branch=main"]);
        fs::write(dir.join("README.md"), "hello\n").unwrap();
        run_git(dir, &["add", "README.md"]);
        run_git(dir, &["commit", "--quiet", "-m", "initial"]);
    }

    #[test]
    fn direct_trusted_root_is_trusted() {
        let tmp = tempdir().unwrap();
        let project = tmp.path().join("project");
        fs::create_dir_all(&project).unwrap();

        let mut trusted = TrustedRoots::default();
        assert!(!is_tab_root_trusted(&trusted, &project));

        trusted.trust(&project);
        assert!(is_tab_root_trusted(&trusted, &project));
    }

    #[test]
    fn trusted_filesystem_ancestor_is_trusted() {
        let tmp = tempdir().unwrap();
        let parent = tmp.path().join("workspace");
        let nested = parent.join("packages/app");
        fs::create_dir_all(&nested).unwrap();

        let mut trusted = TrustedRoots::default();
        trusted.trust(&parent);

        assert!(is_tab_root_trusted(&trusted, &nested));
    }

    #[test]
    fn real_git_worktree_outside_project_inherits_main_repo_trust() {
        let tmp = tempdir().unwrap();
        let main_repo = tmp.path().join("projects/my-repo");
        init_repo_with_commit(&main_repo);

        // Simulate `~/.local/share/ruvi/worktrees/my-repo/agent-1` outside the project tree.
        let wt_dir = tmp
            .path()
            .join("local-share/ruvi/worktrees/my-repo/agent-1");
        fs::create_dir_all(wt_dir.parent().unwrap()).unwrap();
        let wt_str = wt_dir.to_string_lossy().into_owned();
        run_git(
            &main_repo,
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                "wt-branch",
                "--",
                &wt_str,
            ],
        );

        let mut trusted = TrustedRoots::default();
        // Before trusting main repo, the worktree is NOT trusted (must prompt).
        assert!(!is_tab_root_trusted(&trusted, &wt_dir));

        // Once main repo is trusted in `trusted_roots.toml`, the verified worktree
        // (and subdirectories inside it) are trusted.
        trusted.trust(&main_repo);
        assert!(is_tab_root_trusted(&trusted, &wt_dir));

        let wt_sub = wt_dir.join("src");
        fs::create_dir_all(&wt_sub).unwrap();
        assert!(is_tab_root_trusted(&trusted, &wt_sub));
    }

    #[test]
    fn spoofed_gitfile_pointing_to_trusted_repo_is_not_trusted() {
        let tmp = tempdir().unwrap();
        let main_repo = tmp.path().join("projects/trusted-repo");
        init_repo_with_commit(&main_repo);

        // Create one real worktree so `<main>/.git/worktrees/legit` exists on disk.
        let legit_wt = tmp.path().join("worktrees/legit");
        fs::create_dir_all(legit_wt.parent().unwrap()).unwrap();
        let legit_str = legit_wt.to_string_lossy().into_owned();
        run_git(
            &main_repo,
            &[
                "worktree", "add", "--quiet", "-b", "legit", "--", &legit_str,
            ],
        );

        // Attacker directory copies the real `.git` pointer file without a matching
        // back-pointer in `<main>/.git/worktrees/legit/gitdir`.
        let spoofed = tmp.path().join("untrusted-spoof");
        fs::create_dir_all(&spoofed).unwrap();
        fs::copy(legit_wt.join(".git"), spoofed.join(".git")).unwrap();

        let mut trusted = TrustedRoots::default();
        trusted.trust(&main_repo);

        assert!(is_tab_root_trusted(&trusted, &legit_wt));
        assert!(
            !is_tab_root_trusted(&trusted, &spoofed),
            "spoofed .git file must NOT inherit main repo trust"
        );
    }

    #[test]
    fn untrusted_root_and_untrusted_worktree_require_prompt() {
        let tmp = tempdir().unwrap();
        let trusted_repo = tmp.path().join("trusted-repo");
        let untrusted_repo = tmp.path().join("untrusted-repo");
        let plain_dir = tmp.path().join("random-dir");
        init_repo_with_commit(&trusted_repo);
        init_repo_with_commit(&untrusted_repo);
        fs::create_dir_all(&plain_dir).unwrap();

        let untrusted_wt = tmp.path().join("worktrees/untrusted-wt");
        fs::create_dir_all(untrusted_wt.parent().unwrap()).unwrap();
        let wt_str = untrusted_wt.to_string_lossy().into_owned();
        run_git(
            &untrusted_repo,
            &["worktree", "add", "--quiet", "-b", "feat", "--", &wt_str],
        );

        let mut trusted = TrustedRoots::default();
        trusted.trust(&trusted_repo);

        assert!(!is_tab_root_trusted(&trusted, &plain_dir));
        assert!(!is_tab_root_trusted(&trusted, &untrusted_repo));
        assert!(!is_tab_root_trusted(&trusted, &untrusted_wt));
    }
}
