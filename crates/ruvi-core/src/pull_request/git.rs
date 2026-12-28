//! The `git` programs that make the commit and push it.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

use tempfile::TempDir;

use super::join::{Outcome, join};
use super::settings::Settings;
use super::{Change, SEND_LIMIT};
use crate::git_internals::REPOSITORY_ENV;
use crate::git_signs::safe_git;
use crate::timed::{run_until, run_with_errors};

/// Most that a `git` may print, and the largest file that can be joined.
const MAX_BYTES: u64 = 10 * 1024 * 1024;
/// Mode of a new file.
const NEW_FILE: &str = "100644";
const FILE_MODES: [&str; 2] = [NEW_FILE, "100755"];
/// Ways to the network. Another, such as `ext::`, could run a program.
const PROTOCOLS: &str = "https:ssh";
/// A program that answers no password: Ruvi's screen is not the place to ask.
const ASKS_NOBODY: &str = "false";
/// What Git says when the user's key is locked or none fits.
const KEY_TROUBLE: [&str; 4] = ["publickey", "passphrase", "sign", "No pinentry"];
const KEY_HINT: &str = " (if your key is locked, unlock it with `ssh-add`)";
/// The status of `git merge-file` when it failed; below it, it counts the
/// places that don't fit.
const MERGE_FAILED: i32 = 128;

/// What `git <args>` prints in the project at `dir`, without the last line
/// break. It only reads. `None` when it fails.
pub(super) fn project_git(dir: &Path, args: &[&str], deadline: Instant) -> Option<String> {
    let mut command = safe_git(dir);
    command.args(args);
    let (status, said) = run_until(command, MAX_BYTES, deadline).ok()?;
    let said = String::from_utf8(said).ok()?;
    let said = said.strip_suffix('\n').unwrap_or(&said);
    (status.success() && !said.is_empty()).then(|| said.to_owned())
}

/// Whether the project at `root` keeps `path` out of its commits.
pub(super) fn is_ignored(root: &Path, path: &str, deadline: Instant) -> Result<bool, String> {
    let mut command = safe_git(root);
    // `./` keeps a name that begins with `:` from meaning something else.
    let path = format!("./{path}");
    command.args(["check-ignore", "--quiet", "--", &path]);
    let status = run_until(command, MAX_BYTES, deadline).map(|(status, _)| status.code());
    match status {
        Ok(Some(0)) => Ok(true),
        Ok(Some(1)) => Ok(false),
        _ => Err("can't be checked against .gitignore".to_owned()),
    }
}

/// A repository for one commit, deleted at the end.
#[derive(Debug)]
pub(super) struct Scratch {
    dir: TempDir,
    env: Vec<(String, String)>,
    /// Whether it borrows the project's objects.
    borrows: bool,
    history: bool,
}

impl Scratch {
    /// An empty repository that has the objects of the project at `root` and
    /// `settings`. With `history` it gets old commits too, to compare them.
    pub(super) fn new(root: &Path, settings: &Settings, history: bool) -> Result<Self, String> {
        let failed = |err: std::io::Error| format!("no folder for the commit: {err}");
        let deadline = Instant::now() + SEND_LIMIT;
        let shallow = project_git(root, &["rev-parse", "--is-shallow-repository"], deadline);
        let scratch = Self {
            dir: tempfile::Builder::new()
                .prefix("ruvi-pull-request-")
                .tempdir()
                .map_err(failed)?,
            env: settings.env(),
            // Objects that the project lacks would be missing here too.
            borrows: !settings.partial && shallow.as_deref() == Some("false"),
            history,
        };
        let repository = scratch.repository();
        let mut init = scratch.command();
        // No template: the user's could bring hooks.
        init.args(["init", "--quiet", "--bare", "--template="])
            .arg(&repository);
        scratch.run(init)?;
        if scratch.borrows {
            let objects = project_git(root, &["rev-parse", "--git-path", "objects"], deadline)
                .ok_or("the project's repository can't be read")?;
            let info = repository.join("objects/info");
            fs::create_dir_all(&info).map_err(failed)?;
            let mut line = root.join(objects).into_os_string();
            line.push("\n");
            fs::write(info.join("alternates"), line.as_encoded_bytes()).map_err(failed)?;
        }
        Ok(scratch)
    }

    fn repository(&self) -> PathBuf {
        self.dir.path().join("repository")
    }

    /// A `git` that knows nothing of the project.
    fn command(&self) -> Command {
        let mut command = Command::new("git");
        command.current_dir(self.dir.path());
        for name in REPOSITORY_ENV {
            command.env_remove(name);
        }
        command
            .args(["-c", "core.hooksPath=/dev/null", "-c", "gc.auto=0"])
            .args(["-c", "maintenance.auto=false"])
            .env("GIT_ALLOW_PROTOCOL", protocols())
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_NO_REPLACE_OBJECTS", "1")
            // The program that asks, never the terminal that shows Ruvi.
            .env("SSH_ASKPASS_REQUIRE", "force")
            .env_remove("GPG_TTY")
            // Set by a `git` that started Ruvi; what it says was read before.
            .env_remove("GIT_CONFIG_PARAMETERS")
            .env("LC_ALL", "C")
            .envs(self.env.iter().map(|(name, value)| (name, value)));
        if std::env::var_os("SSH_ASKPASS").is_none() {
            command.env("SSH_ASKPASS", ASKS_NOBODY);
        }
        command
    }

    /// `git <args>` in the repository.
    fn git(&self, args: &[&str]) -> Command {
        let mut command = self.command();
        command.arg("--git-dir").arg(self.repository()).args(args);
        command
    }

    /// What `command` prints and its status.
    fn output(&self, command: Command) -> Result<(Option<i32>, Vec<u8>, String), String> {
        let not_run = |err: std::io::Error| format!("git: {err}");
        let errors = self.dir.path().join("errors");
        let file = File::create(&errors).map_err(not_run)?;
        let deadline = Instant::now() + SEND_LIMIT;
        let (status, said) = run_with_errors(command, Stdio::from(file), MAX_BYTES + 1, deadline)
            .map_err(not_run)?;
        if said.len() as u64 > MAX_BYTES {
            return Err("is too large".to_owned());
        }
        let errors = crate::sandbox::read_small(&errors, MAX_BYTES).unwrap_or_default();
        let errors = String::from_utf8_lossy(&errors).into_owned();
        Ok((status.code(), said, errors))
    }

    /// What `command` prints, without the last line break.
    fn run(&self, command: Command) -> Result<String, String> {
        let (status, said, errors) = self.output(command)?;
        if status != Some(0) {
            return Err(explain(&errors));
        }
        let said = String::from_utf8(said).map_err(|_| "is not text".to_owned())?;
        Ok(said.strip_suffix('\n').unwrap_or(&said).to_owned())
    }

    /// Gets `what`, a branch or a commit, from `address`: its commit.
    pub(super) fn fetch(&self, address: &str, what: &str) -> Result<String, String> {
        let wanted = format!("+{what}:refs/got");
        let mut args = vec!["fetch", "--quiet", "--no-tags", "--no-write-fetch-head"];
        if !self.borrows && !self.history {
            args.push("--depth=1");
        }
        args.extend(["--", address, &wanted]);
        self.run(self.git(&args))?;
        self.run(self.git(&["rev-parse", "--verify", "refs/got^{commit}"]))
    }

    /// The next commit starts from the files of `commit`.
    pub(super) fn start_from(&self, commit: &str) -> Result<(), String> {
        self.run(self.git(&["read-tree", commit])).map(|_| ())
    }

    /// Whether `commit` is `tip` or one of those before it.
    pub(super) fn is_in(&self, commit: &str, tip: &str) -> Result<bool, String> {
        // One that was never fetched is not before anything here.
        let known = format!("{commit}^{{commit}}");
        if self.output(self.git(&["cat-file", "-e", &known]))?.0 != Some(0) {
            return Ok(false);
        }
        let command = self.git(&["merge-base", "--is-ancestor", commit, tip]);
        match self.output(command)? {
            (Some(0), ..) => Ok(true),
            (Some(1), ..) => Ok(false),
            (.., errors) => Err(explain(&errors)),
        }
    }

    /// Whether merging `branch` into `base` would change nothing, as after a
    /// merge of any kind.
    pub(super) fn has_all_of(&self, base: &str, branch: &str) -> Result<bool, String> {
        if self.is_in(branch, base)? {
            return Ok(true);
        }
        let merge = self.git(&["merge-tree", "--write-tree", base, branch]);
        let (status, tree, errors) = self.output(merge)?;
        match status {
            Some(0) => {
                let was = self.run(self.git(&["rev-parse", &format!("{base}^{{tree}}")]))?;
                Ok(String::from_utf8_lossy(&tree).trim_end() == was)
            }
            // They changed the same lines.
            Some(1) => Ok(false),
            _ => Err(explain(&errors)),
        }
    }

    /// Joins `change` into the file `path` of the commit `base`.
    pub(super) fn add(&self, base: &str, path: &str, change: &Change) -> Result<(), String> {
        let entry = self.run(self.git(&[
            "--literal-pathspecs",
            "ls-tree",
            "-z",
            "--full-tree",
            base,
            "--",
            path,
        ]))?;
        // `<mode> <type> <object>\t<name>`, or nothing.
        let mut fields = entry.split_ascii_whitespace();
        let there = match (fields.next(), fields.next(), fields.next()) {
            (Some(mode), Some("blob"), Some(object)) if FILE_MODES.contains(&mode) => {
                let (status, text, errors) =
                    self.output(self.git(&["cat-file", "blob", object]))?;
                if status != Some(0) {
                    return Err(explain(&errors));
                }
                let text = String::from_utf8(text).map_err(|_| "is not text there")?;
                Some((mode, text))
            }
            (Some(_), _, _) => return Err("is not a file there".to_owned()),
            _ => None,
        };
        let theirs = there.as_ref().map(|(_, text)| text.as_str());
        let mode = there.as_ref().map_or(NEW_FILE, |(mode, _)| mode);
        match join(theirs, change, |a, b, c| self.merge(a, b, c))? {
            Outcome::Same => {}
            Outcome::Delete => {
                // Git wants a folder of files for this, but reads nothing there.
                let mut remove = self.git(&["--work-tree=."]);
                remove.args(["update-index", "--force-remove", "--", path]);
                self.run(remove)?;
            }
            Outcome::Text(text) => {
                let file = self.write("text", &text)?;
                let mut hash = self.git(&["hash-object", "-w", "--no-filters", "--"]);
                hash.arg(file);
                let object = self.run(hash)?;
                let args = ["update-index", "--add", "--cacheinfo", mode, &object, path];
                self.run(self.git(&args))?;
            }
        }
        Ok(())
    }

    fn write(&self, name: &str, text: &str) -> Result<PathBuf, String> {
        let file = self.dir.path().join(name);
        fs::write(&file, text).map_err(|err| format!("can't be written: {err}"))?;
        Ok(file)
    }

    /// Joins what `theirs` and `ours` changed in `before`; `None` when both
    /// changed the same lines.
    fn merge(&self, theirs: &str, before: &str, ours: &str) -> Result<Option<String>, String> {
        let files = [("theirs", theirs), ("before", before), ("ours", ours)];
        let mut command = self.command();
        command.args(["merge-file", "-p", "--quiet"]);
        for (name, text) in files {
            command.arg(self.write(name, text)?);
        }
        let (status, joined, errors) = self.output(command)?;
        match status {
            Some(0) => {
                let joined = String::from_utf8(joined).map_err(|_| "is not text")?;
                Ok(Some(joined))
            }
            Some(places) if places < MERGE_FAILED => Ok(None),
            _ => Err(explain(&errors)),
        }
    }

    /// Commits the files on `base` as `title`, signed when the user `signs`.
    pub(super) fn commit(&self, base: &str, title: &str, signs: bool) -> Result<String, String> {
        let tree = self.run(self.git(&["write-tree"]))?;
        let was = self.run(self.git(&["rev-parse", &format!("{base}^{{tree}}")]))?;
        if tree == was {
            return Err("the newest code there has all of it already".to_owned());
        }
        let message = self.write("message", &format!("{title}\n"))?;
        let mut commit = self.git(&["commit-tree", &tree, "-p", base]);
        // It signs only when it is told to.
        if signs {
            commit.arg("-S");
        }
        commit.arg("-F").arg(message);
        self.run(commit)
    }

    /// The branches at `address` that match `pattern`.
    pub(super) fn branches(&self, address: &str, pattern: &str) -> Result<Vec<String>, String> {
        let pattern = format!("refs/heads/{pattern}");
        let listed = self.run(self.git(&["ls-remote", "--", address, &pattern]))?;
        let name = |line: &str| {
            line.split_once("\trefs/heads/")
                .map(|(_, name)| name.to_owned())
        };
        Ok(listed.lines().filter_map(name).collect())
    }

    /// Pushes `commit` to `address` as branch `branch`, which is at `was`, a
    /// commit before it, or not there when that is empty.
    pub(super) fn push(
        &self,
        address: &str,
        commit: &str,
        branch: &str,
        was: &str,
    ) -> Result<(), String> {
        let to = format!("refs/heads/{branch}");
        // Only while it is so: nobody's work is replaced.
        let only = format!("--force-with-lease={to}:{was}");
        let what = format!("{commit}:{to}");
        let args = [
            "push",
            "--quiet",
            "--no-verify",
            &only,
            "--",
            address,
            &what,
        ];
        self.run(self.git(&args)).map(|_| ())
    }
}

/// The ways to the network that `git` may use.
const fn protocols() -> &'static str {
    // The tests push to a folder.
    if cfg!(test) { "file" } else { PROTOCOLS }
}

/// What went wrong, from what Git wrote to its standard error.
fn explain(errors: &str) -> String {
    let told = |line: &&str| {
        ["fatal: ", "error: ", "remote: error: ", " ! "]
            .iter()
            .any(|start| line.starts_with(start))
    };
    let lines = || errors.lines().filter(|line| !line.trim().is_empty());
    // SSH and the signing program speak before Git does.
    let first = lines().next();
    let line = lines().find(told).or(first).unwrap_or("git failed");
    let line = match first {
        Some(first) if first != line && !told(&first) => format!("{first}: {line}"),
        _ => line.to_owned(),
    };
    let key = KEY_TROUBLE.iter().any(|word| errors.contains(word));
    let shown: String = line.chars().filter(|c| !c.is_control()).collect();
    format!("{shown}{}", if key { KEY_HINT } else { "" })
}
