//! One git worktree per AI agent (`:Agent`, `:help agents`).
//!
//! Every agent run gets its own worktree and branch, so several agents can
//! change the same project at once without touching each other or the user's
//! checkout (decision 0005). Worktrees live outside the project, under
//! `<data_dir>/worktrees/<project key>/<id>`, so the file tree, picker and
//! grep never see them. Branches are `ruvi/agent/<id>`, where `<id>` is
//! `<agent>-<n>`.
//!
//! Git itself is the source of truth: [`WorktreeStore::list`] reads
//! `git worktree list --porcelain` and keeps the entries on a Ruvi agent
//! branch. Nothing else is stored on disk.
//!
//! Every call runs `git` and blocks, so callers run them off the editor thread.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest, Sha256};

/// Prefix of every agent branch: `ruvi/agent/<id>`.
pub const BRANCH_PREFIX: &str = "ruvi/agent/";
/// Directory under Ruvi's data directory that holds every project's agent
/// worktrees.
pub const WORKTREES_DIR: &str = "worktrees";
/// Longest agent name, in bytes.
pub const MAX_AGENT_NAME_LEN: usize = 32;
/// Bytes of the project path's SHA-256 kept in the project key (as hex).
const PROJECT_KEY_HASH_BYTES: usize = 4;
/// `core.hooksPath` while Ruvi runs git: repository hooks never run when Ruvi
/// creates or removes an agent worktree.
const NO_HOOKS: &str = "core.hooksPath=/dev/null";
/// `core.fsmonitor` while Ruvi runs git: a file system monitor program set in
/// the repository's config (which a plugin with `project-write` may have
/// planted) never runs when Ruvi asks git for the status of a worktree.
const NO_FSMONITOR: &str = "core.fsmonitor=false";
/// Permissions of the directories Ruvi creates for worktrees (owner only).
#[cfg(unix)]
const DIR_MODE: u32 = 0o700;

/// Why a worktree operation failed.
#[derive(Debug, thiserror::Error)]
pub enum WorktreeError {
    /// The project is not inside a git repository.
    #[error("not a git repository: {0}")]
    NotARepo(PathBuf),
    /// The agent name is empty, too long or has characters other than
    /// `a-z`, `0-9` and `-`.
    #[error(
        "invalid agent name `{0}`: use 1 to {MAX_AGENT_NAME_LEN} of a-z, 0-9 and -, starting with a letter or digit"
    )]
    InvalidName(String),
    /// No agent worktree has this id.
    #[error("no agent worktree `{0}`")]
    NotFound(String),
    /// The worktree has uncommitted or untracked changes.
    #[error("agent `{0}` has uncommitted changes (use `:Agent discard {0}` to throw them away)")]
    Dirty(String),
    /// The agent branch has commits that the current branch does not have.
    #[error(
        "agent `{0}` has commits that are not merged (use `:Agent discard {0}` to throw them away)"
    )]
    Unmerged(String),
    /// `git` failed.
    #[error("git {command}: {message}")]
    Git {
        /// The git subcommand that failed.
        command: String,
        /// What git printed on stderr.
        message: String,
    },
    /// A filesystem operation failed.
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// One agent worktree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentWorktree {
    /// `<agent>-<n>`; also the branch suffix and the directory name.
    pub id: String,
    /// Absolute path of the worktree.
    pub path: PathBuf,
    /// Full branch name (`ruvi/agent/<id>`).
    pub branch: String,
    /// `true` when the worktree directory is gone and only the branch (with
    /// any committed work) is left.
    pub missing: bool,
}

/// The agent worktrees of one repository.
#[derive(Clone, Debug)]
pub struct WorktreeStore {
    /// The main worktree, where agent branches are merged.
    repo_root: PathBuf,
    /// `<data_dir>/worktrees/<project key>`.
    base: PathBuf,
}

/// Checks an agent name: 1 to [`MAX_AGENT_NAME_LEN`] bytes of `a-z`, `0-9`
/// and `-`, starting with a letter or digit. Such names are safe in a branch
/// name and a directory name on every OS.
pub fn validate_agent_name(name: &str) -> Result<(), WorktreeError> {
    let valid = !name.is_empty()
        && name.len() <= MAX_AGENT_NAME_LEN
        && !name.starts_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if valid {
        Ok(())
    } else {
        Err(WorktreeError::InvalidName(name.to_owned()))
    }
}

/// Directory name for a project's worktrees: the project's directory name
/// (only safe characters kept) and a short hash of its full path, so two
/// projects with the same name never share a directory.
#[must_use]
pub fn project_key(repo_root: &Path) -> String {
    let name: String = repo_root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .collect();
    let digest = Sha256::digest(repo_root.as_os_str().as_encoded_bytes());
    let hash: String = digest[..PROJECT_KEY_HASH_BYTES]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if name.is_empty() {
        hash
    } else {
        format!("{name}-{hash}")
    }
}

/// Picks the id of a new worktree for `agent`: `<agent>-<n>` with the smallest
/// `n >= 1` not in `taken`.
#[must_use]
#[expect(
    clippy::maybe_infinite_iter,
    reason = "`taken` is finite, so a free id is found"
)]
pub fn next_id(agent: &str, taken: &[String]) -> String {
    (1..)
        .map(|n| format!("{agent}-{n}"))
        .find(|id| !taken.iter().any(|t| t == id))
        .unwrap_or_default()
}

/// One entry of `git worktree list --porcelain`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct PorcelainEntry {
    path: PathBuf,
    /// Full ref, e.g. `refs/heads/main`; `None` when detached.
    branch: Option<String>,
    prunable: bool,
}

/// Parses `git worktree list --porcelain`: blocks separated by blank lines,
/// each starting with `worktree <path>`.
fn parse_porcelain(text: &str) -> Vec<PorcelainEntry> {
    let mut entries = Vec::new();
    let mut current: Option<PorcelainEntry> = None;
    for line in text.lines() {
        if let Some(path) = line.strip_prefix("worktree ") {
            entries.extend(current.take());
            current = Some(PorcelainEntry {
                path: PathBuf::from(path),
                ..PorcelainEntry::default()
            });
        } else if let Some(entry) = current.as_mut() {
            if let Some(branch) = line.strip_prefix("branch ") {
                entry.branch = Some(branch.to_owned());
            } else if line == "prunable" || line.starts_with("prunable ") {
                entry.prunable = true;
            }
        }
    }
    entries.extend(current);
    entries
}

/// The agent worktrees among `entries`: those on a `ruvi/agent/` branch.
fn agent_worktrees(entries: Vec<PorcelainEntry>) -> Vec<AgentWorktree> {
    let prefix = format!("refs/heads/{BRANCH_PREFIX}");
    entries
        .into_iter()
        .filter_map(|e| {
            let id = e.branch.as_deref()?.strip_prefix(&prefix)?.to_owned();
            Some(AgentWorktree {
                branch: format!("{BRANCH_PREFIX}{id}"),
                id,
                path: e.path,
                missing: e.prunable,
            })
        })
        .collect()
}

/// Runs `git -C dir <args>` without hooks or prompts; returns trimmed stdout.
fn git(dir: &Path, args: &[&str]) -> Result<String, WorktreeError> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", NO_HOOKS, "-c", NO_FSMONITOR])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|e| WorktreeError::Git {
            command: args.first().copied().unwrap_or_default().to_owned(),
            message: format!("could not run git: {e}"),
        })?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    } else {
        Err(WorktreeError::Git {
            command: args.join(" "),
            message: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        })
    }
}

/// Creates `dir` and its parents, owner-only on Unix.
fn create_private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(DIR_MODE);
    }
    builder.create(dir)
}

impl WorktreeStore {
    /// The store of the repository that contains `project`. Agent worktrees of
    /// the same repository share one store, even when `project` is itself an
    /// agent worktree.
    pub fn open(project: &Path, data_dir: &Path) -> Result<Self, WorktreeError> {
        let common = git(
            project,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )
        .map_err(|_| WorktreeError::NotARepo(project.to_path_buf()))?;
        let common = PathBuf::from(common);
        // The main worktree is the parent of the common `.git` directory; a
        // bare repository has none.
        let repo_root = match common.file_name() {
            Some(name) if name == ".git" => common.parent().map(Path::to_path_buf),
            _ => None,
        }
        .ok_or_else(|| WorktreeError::NotARepo(project.to_path_buf()))?;
        let base = data_dir.join(WORKTREES_DIR).join(project_key(&repo_root));
        Ok(Self { repo_root, base })
    }

    /// The main worktree of the repository.
    #[must_use]
    pub fn repo_root(&self) -> &Path {
        &self.repo_root
    }

    /// Directory that holds this repository's agent worktrees.
    #[must_use]
    pub fn base(&self) -> &Path {
        &self.base
    }

    /// Every agent of the repository: its worktrees, then agent branches whose
    /// worktree directory is gone (`missing`), so leftover work stays visible
    /// until it is removed. Git's records of deleted worktrees are pruned.
    pub fn list(&self) -> Result<Vec<AgentWorktree>, WorktreeError> {
        git(&self.repo_root, &["worktree", "prune"])?;
        let text = git(&self.repo_root, &["worktree", "list", "--porcelain"])?;
        let mut list = agent_worktrees(parse_porcelain(&text));
        for id in self.agent_branches()? {
            if !list.iter().any(|w| w.id == id) {
                list.push(AgentWorktree {
                    path: self.base.join(&id),
                    branch: format!("{BRANCH_PREFIX}{id}"),
                    id,
                    missing: true,
                });
            }
        }
        Ok(list)
    }

    /// Ids of every `ruvi/agent/*` branch.
    fn agent_branches(&self) -> Result<Vec<String>, WorktreeError> {
        let refs = git(
            &self.repo_root,
            &[
                "for-each-ref",
                "--format=%(refname:short)",
                &format!("refs/heads/{BRANCH_PREFIX}"),
            ],
        )?;
        Ok(refs
            .lines()
            .filter_map(|r| r.strip_prefix(BRANCH_PREFIX))
            .map(str::to_owned)
            .collect())
    }

    /// Creates a worktree for `agent` on a new branch `ruvi/agent/<id>` that
    /// starts at the current `HEAD` of the main worktree.
    pub fn create(&self, agent: &str) -> Result<AgentWorktree, WorktreeError> {
        validate_agent_name(agent)?;
        let mut taken = self.agent_branches()?;
        // A leftover directory (e.g. a worktree removed by hand) also blocks a
        // name: never write into a directory Ruvi did not just create.
        if let Ok(dir) = std::fs::read_dir(&self.base) {
            taken.extend(
                dir.flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned()),
            );
        }
        let id = next_id(agent, &taken);
        let path = self.base.join(&id);
        let branch = format!("{BRANCH_PREFIX}{id}");
        create_private_dir(&self.base)?;
        let path_text = path.to_string_lossy();
        git(
            &self.repo_root,
            &[
                "worktree", "add", "--quiet", "-b", &branch, "--", &path_text, "HEAD",
            ],
        )?;
        Ok(AgentWorktree {
            id,
            path,
            branch,
            missing: false,
        })
    }

    /// Removes the worktree `id` and its branch. Unless `discard` is set, it
    /// refuses when the worktree has uncommitted changes or the branch has
    /// commits the main worktree's `HEAD` does not have, so no work is lost.
    pub fn remove(&self, id: &str, discard: bool) -> Result<AgentWorktree, WorktreeError> {
        let entry = self
            .list()?
            .into_iter()
            .find(|w| w.id == id)
            .ok_or_else(|| WorktreeError::NotFound(id.to_owned()))?;
        if !discard {
            if !entry.missing && !git(&entry.path, &["status", "--porcelain"])?.is_empty() {
                return Err(WorktreeError::Dirty(id.to_owned()));
            }
            let merged = git(
                &self.repo_root,
                &["merge-base", "--is-ancestor", &entry.branch, "HEAD"],
            )
            .is_ok();
            if !merged {
                return Err(WorktreeError::Unmerged(id.to_owned()));
            }
        }
        let path_text = entry.path.to_string_lossy();
        if !entry.missing {
            git(
                &self.repo_root,
                &["worktree", "remove", "--force", "--", &path_text],
            )?;
        }
        git(&self.repo_root, &["branch", "-D", "--", &entry.branch])?;
        Ok(entry)
    }
}

#[cfg(test)]
#[path = "worktrees_tests.rs"]
mod tests;
