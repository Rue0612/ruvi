//! Where language servers may run, and the queue of trust questions.

use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use ruvi_core::overlays::{DialogChoice, DialogSnapshot};
use ruvi_protocols::lsp::WorkspaceTrust;

use crate::config::TrustedRoots;

/// Index of "Trust" in the trust dialog.
pub(super) const TRUST_CHOICE: usize = 0;
/// Index of "Not now" in the trust dialog; cancelling picks it.
pub(super) const NOT_NOW_CHOICE: usize = 1;

/// A question about trusting one workspace root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct TrustPrompt {
    pub(super) server: Option<String>,
    pub(super) root: PathBuf,
}

impl TrustPrompt {
    pub(super) fn dialog(&self) -> DialogSnapshot {
        let heading = match &self.server {
            Some(server) => format!(
                "The language server {server} wants to start in {}.",
                self.root.display()
            ),
            None => format!("Trust {} for language servers?", self.root.display()),
        };
        DialogSnapshot::new(
            "Trust this folder?",
            vec![
                heading,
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
    No(PathBuf),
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
            self.queue.push_back(TrustPrompt {
                server: Some(server),
                root,
            });
        }
    }

    /// Queues an interactive confirmation dialog at the front for `:Trust`
    /// without a path argument so the user always sees the exact folder first.
    pub(super) fn push_front_confirm(&mut self, root: PathBuf) -> DialogSnapshot {
        let mut server = None;
        self.queue.retain(|p| {
            if p.root == root {
                if server.is_none() {
                    server.clone_from(&p.server);
                }
                false
            } else {
                true
            }
        });
        self.asked.insert(root.clone());
        self.queue.push_front(TrustPrompt { server, root });
        self.queue
            .front()
            .expect("just pushed front prompt")
            .dialog()
    }

    pub(super) fn pop_front(&mut self) {
        self.queue.pop_front();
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
            TrustAnswer::No(prompt.root)
        })
    }

    /// Forgets deferred/queued trust prompts for `root` (and roots beneath it)
    /// after the user runs `:Trust`.
    pub(super) fn forget(&mut self, root: &Path) {
        self.asked.retain(|r| !r.starts_with(root));
        self.queue.retain(|p| !p.root.starts_with(root));
    }

    /// Roots previously asked about that have not been forgotten.
    pub(super) fn asked_roots(&self) -> impl Iterator<Item = &PathBuf> {
        self.asked.iter()
    }

    /// Deepest previously asked workspace root that contains `file` (in the
    /// same git repository, if any), so `:Trust` trusts the exact root the
    /// server asked for.
    pub(super) fn matching_root(&self, file: &Path) -> Option<PathBuf> {
        let abs = std::path::absolute(file).unwrap_or_else(|_| file.to_path_buf());
        let file_repo = ruvi_core::project::repository_root(&abs);
        self.asked
            .iter()
            .filter(|root| {
                abs.starts_with(root) && ruvi_core::project::repository_root(root) == file_repo
            })
            .max_by_key(|root| root.components().count())
            .cloned()
    }
}

/// Decides where language servers may run: they execute code of the project
/// (build scripts, macros) outside any sandbox (decision 0035).
#[derive(Debug)]
pub(super) struct ServerGate {
    /// The folders the user trusted, shared with the dialog's answers.
    pub(super) roots: Arc<RwLock<TrustedRoots>>,
    /// Where plugins keep their files, agents' worktrees included.
    pub(super) plugin_data: PathBuf,
}

impl WorkspaceTrust for ServerGate {
    /// Only what the user answered for this repository or worktree counts.
    /// The trust of a worktree's main repository does not: someone else, like
    /// an agent, may be writing in the worktree.
    fn is_trusted(&self, root: &Path) -> bool {
        self.roots.read().is_ok_and(|roots| roots.is_trusted(root))
    }

    /// Plugins write their own folders with nobody reviewing it, so not even
    /// an answer opens them.
    fn is_off_limits(&self, path: &Path) -> bool {
        real_path(path).starts_with(real_path(&self.plugin_data))
    }
}

/// `path` without symlinks or `..`, also when its last parts do not exist yet.
fn real_path(path: &Path) -> PathBuf {
    for existing in path.ancestors() {
        if let Ok(real) = std::fs::canonicalize(existing)
            && let Ok(rest) = path.strip_prefix(existing)
        {
            return real.join(rest);
        }
    }
    path.to_path_buf()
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

    /// The gate of a Ruvi whose data directory is `<dir>/ruvi`.
    fn gate(dir: &Path) -> ServerGate {
        ServerGate {
            roots: Arc::default(),
            plugin_data: dir.join("ruvi/plugin-data"),
        }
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

        let gate = gate(tmp.path());
        assert!(!gate.is_trusted(&project));

        gate.roots.write().unwrap().trust(&project);
        assert!(gate.is_trusted(&project));
    }

    #[test]
    fn a_folder_of_a_trusted_repository_is_trusted() {
        let tmp = tempdir().unwrap();
        let parent = tmp.path().join("workspace");
        let nested = parent.join("packages/app");
        fs::create_dir_all(&nested).unwrap();
        fs::create_dir(parent.join(".git")).unwrap();

        let gate = gate(tmp.path());
        gate.roots.write().unwrap().trust(&parent);

        assert!(gate.is_trusted(&nested));
    }

    #[test]
    fn a_worktree_needs_its_own_answer() {
        let tmp = tempdir().unwrap();
        let main_repo = tmp.path().join("projects/my-repo");
        init_repo_with_commit(&main_repo);
        let worktree = tmp.path().join("projects/my-feature");
        run_git(
            &main_repo,
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                "feature",
                "--",
                &worktree.to_string_lossy(),
            ],
        );
        let gate = gate(tmp.path());

        gate.roots.write().unwrap().trust(&main_repo);
        assert!(gate.is_trusted(&main_repo));
        assert!(!gate.is_trusted(&worktree), "must ask");
        assert!(!gate.is_off_limits(&worktree), "the user may trust it");

        gate.roots.write().unwrap().trust(&worktree);
        assert!(gate.is_trusted(&worktree));
        assert!(gate.is_trusted(&worktree.join("src")));
    }

    #[test]
    fn plugin_folders_are_off_limits_by_any_path() {
        let tmp = tempdir().unwrap();
        let gate = gate(tmp.path());
        let worktree = tmp
            .path()
            .join("ruvi/plugin-data/ruvi-harness/worktrees/app/demo-1");
        fs::create_dir_all(worktree.join("src")).unwrap();
        let project = tmp.path().join("project");
        fs::create_dir_all(&project).unwrap();
        gate.roots.write().unwrap().trust(&worktree);

        assert!(gate.is_off_limits(&worktree));
        assert!(gate.is_off_limits(&worktree.join("src/main.rs")));
        assert!(gate.is_off_limits(&worktree.join("new/folder/main.rs")));
        assert!(gate.is_off_limits(&project.join("../ruvi/plugin-data/x/a.rs")));
        #[cfg(unix)]
        {
            let link = project.join("link");
            std::os::unix::fs::symlink(&worktree, &link).unwrap();
            assert!(gate.is_off_limits(&link));
            assert!(gate.is_off_limits(&link.join("src/new.rs")));
        }
        assert!(!gate.is_off_limits(&project.join("src/main.rs")));
        assert!(!gate.is_off_limits(&tmp.path().join("ruvi/plugin-data-of-mine/a.rs")));
    }

    #[test]
    fn trust_prompt_dialog_preselects_not_now_so_enter_refuses() {
        use ruvi_core::overlays::{DialogInput, DialogOutcome};

        let prompt = TrustPrompt {
            server: Some("rust-analyzer".to_owned()),
            root: PathBuf::from("/tmp/untrusted"),
        };
        let mut dialog = prompt.dialog();
        assert_eq!(dialog.selected, NOT_NOW_CHOICE);
        assert_eq!(dialog.cancel, NOT_NOW_CHOICE);
        let window = ruvi_tui::ui::dialog_window(&dialog, 100, 30).unwrap();
        dialog.shown(window);
        assert_eq!(
            dialog.input(DialogInput::Confirm),
            DialogOutcome::Chosen(NOT_NOW_CHOICE)
        );
    }
}
