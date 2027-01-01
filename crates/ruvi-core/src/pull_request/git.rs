//! The `git` programs that make the commit and push it.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::Change;
use super::folder;
use super::join::{Outcome, join};
use super::project::no_filter;
use super::settings::{Settings, env};
use crate::git_internals::REPOSITORY_ENV;
use crate::sandbox::system_command;
use crate::timed::run_with_files;

pub(super) mod code;

/// Most that a `git` may print, and the largest file that can be joined.
pub(super) const MAX_BYTES: u64 = 10 * 1024 * 1024;
/// The largest file that a `git` may write: the folder can be in memory.
const LARGEST_FILE: u64 = 512 * 1024 * 1024;
/// What a fetch leaves out until it is needed: the texts of the files.
const NO_TEXTS: &str = "--filter=blob:none";
/// The remote of the temporary repository. A user has no settings for it.
const REMOTE: &str = "ruvi-pull-request";
/// How long looking whether a push arrived may take, after it failed.
const LOOK_LIMIT: Duration = Duration::from_secs(15);
const ATTRIBUTES: &str = ".gitattributes";
/// Mode of a new file.
pub(super) const NEW_FILE: &str = "100644";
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

/// What a commit has at a path.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Entry {
    pub(super) mode: String,
    kind: String,
    pub(super) object: String,
}

/// A repository for one commit, deleted at the end. All that is in it comes
/// from the remote, where Git checks each hash, or from the review.
#[derive(Debug)]
pub(super) struct Scratch {
    dir: folder::Folder,
    env: Vec<(String, String)>,
    /// When everything has to be done.
    deadline: Instant,
    history: bool,
}

impl Scratch {
    /// An empty repository with `settings` that gets its commits from
    /// `address`. With `history` it gets old ones too, to compare them.
    pub(super) fn new(
        address: &str,
        settings: &Settings,
        history: bool,
        deadline: Instant,
    ) -> Result<Self, String> {
        let mut pairs = settings.pairs.clone();
        // Git gets a text that is missing from there, when it needs it.
        for (name, value) in [
            ("url", address),
            ("promisor", "true"),
            ("partialclonefilter", "blob:none"),
        ] {
            pairs.push((format!("remote.{REMOTE}.{name}"), value.to_owned()));
        }
        let scratch = Self {
            dir: folder::Folder::new().map_err(|err| format!("no folder for the commit: {err}"))?,
            env: env(&pairs),
            deadline,
            history,
        };
        let mut init = scratch.command();
        // No template: the user's could bring hooks.
        init.args(["init", "--quiet", "--bare", "--template="])
            .arg(scratch.repository());
        scratch.run(init)?;
        Ok(scratch)
    }

    fn repository(&self) -> PathBuf {
        self.dir.path().join("repository")
    }

    /// A `git` that knows nothing of the project.
    pub(super) fn command(&self) -> Command {
        let mut command = system_command("git");
        command.current_dir(self.dir.path());
        for name in REPOSITORY_ENV {
            command.env_remove(name);
        }
        command
            .args(["-c", "core.hooksPath=/dev/null", "-c", "gc.auto=0"])
            // The older ones may refuse to send a text alone.
            .args(["-c", "maintenance.auto=false", "-c", "protocol.version=2"])
            // Nothing above it is its repository.
            .env("GIT_CEILING_DIRECTORIES", self.dir.above())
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
    pub(super) fn git(&self, args: &[&str]) -> Command {
        let mut command = self.command();
        command.arg("--git-dir").arg(self.repository()).args(args);
        command
    }

    /// What `command` prints and its status.
    pub(super) fn output(
        &self,
        command: Command,
    ) -> Result<(Option<i32>, Vec<u8>, String), String> {
        self.output_by(command, Stdio::null(), self.deadline)
    }

    fn output_by(
        &self,
        command: Command,
        input: Stdio,
        deadline: Instant,
    ) -> Result<(Option<i32>, Vec<u8>, String), String> {
        let not_run = |err: std::io::Error| format!("git: {err}");
        let errors = self.dir.path().join("errors");
        let file = Stdio::from(File::create(&errors).map_err(not_run)?);
        let (status, said) = run_with_files(
            command,
            (input, file),
            LARGEST_FILE,
            MAX_BYTES + 1,
            deadline,
        )
        .map_err(not_run)?;
        if said.len() as u64 > MAX_BYTES {
            return Err("is too large".to_owned());
        }
        let errors = crate::sandbox::read_small(&errors, MAX_BYTES).unwrap_or_default();
        let errors = String::from_utf8_lossy(&errors).into_owned();
        Ok((status.code(), said, errors))
    }

    /// What `command` prints, without the last line break.
    pub(super) fn run(&self, command: Command) -> Result<String, String> {
        let said = self.run_raw(command)?;
        Ok(said.strip_suffix('\n').unwrap_or(&said).to_owned())
    }

    /// All that `command` prints.
    pub(super) fn run_raw(&self, command: Command) -> Result<String, String> {
        let (status, said, errors) = self.output(command)?;
        if status != Some(0) {
            return Err(explain(&errors));
        }
        String::from_utf8(said).map_err(|_| "is not text".to_owned())
    }

    /// Gets `what`, a branch or a commit, from the remote: its commit.
    pub(super) fn fetch(&self, what: &str) -> Result<String, String> {
        let wanted = format!("+{what}:refs/got");
        let mut args = vec!["fetch", "--quiet", "--no-tags", "--no-write-fetch-head"];
        args.push(NO_TEXTS);
        if !self.history {
            args.push("--depth=1");
        }
        args.extend(["--", REMOTE, &wanted]);
        self.run(self.git(&args))?;
        self.run(self.git(&["rev-parse", "--verify", "refs/got^{commit}"]))
    }

    /// What `commit` has at each of `paths`, whose texts it gets at once.
    /// Checks that no filter is for them there.
    pub(super) fn entries(
        &self,
        commit: &str,
        paths: &[&str],
    ) -> Result<BTreeMap<String, Entry>, String> {
        let found = self.listed(commit, paths)?;
        self.get_texts(&found)?;
        self.check_filters(commit, paths)?;
        Ok(found)
    }

    /// Gets the texts of `files` at once.
    pub(super) fn get_texts(&self, files: &BTreeMap<String, Entry>) -> Result<(), String> {
        let texts = files.values().filter(|entry| entry.kind == "blob");
        let texts: Vec<_> = texts.map(|entry| entry.object.as_str()).collect();
        if !texts.is_empty() {
            // All of them are asked for: having none makes it one question.
            let mut get = self.git(&["-c", "fetch.negotiationAlgorithm=noop", "fetch"]);
            get.args(["--quiet", "--no-tags", "--no-write-fetch-head", NO_TEXTS])
                .args(["--", REMOTE])
                .args(texts);
            self.run(get)?;
        }
        Ok(())
    }

    /// What `files`, a commit or a tree, has at each of `paths`, and at the
    /// attributes for them.
    pub(super) fn listed(
        &self,
        files: &str,
        paths: &[&str],
    ) -> Result<BTreeMap<String, Entry>, String> {
        let mut asked: Vec<String> = paths.iter().map(|&path| path.to_owned()).collect();
        for path in paths {
            let folders = Path::new(path).ancestors().skip(1);
            asked.extend(folders.filter_map(|f| f.join(ATTRIBUTES).to_str().map(str::to_owned)));
        }
        asked.sort();
        asked.dedup();
        let mut list = self.git(&["--literal-pathspecs", "ls-tree", "-z", "--full-tree"]);
        list.args([files, "--"]).args(&asked);
        let mut found = BTreeMap::new();
        for line in self.run(list)?.split_terminator('\0') {
            // `<mode> <type> <object>\t<name>`
            let (what, name) = line.split_once('\t').ok_or("can't be read there")?;
            let mut fields = what.split(' ').map(str::to_owned);
            let (Some(mode), Some(kind), Some(object)) =
                (fields.next(), fields.next(), fields.next())
            else {
                return Err("the files there can't be read".to_owned());
            };
            found.insert(name.to_owned(), Entry { mode, kind, object });
        }
        Ok(found)
    }

    /// Checks that `files`, a commit or a tree, keeps `paths` as they are.
    pub(super) fn check_filters(&self, files: &str, paths: &[&str]) -> Result<(), String> {
        let source = format!("--source={files}");
        let mut attributes = self.git(&["check-attr", &source, "-z", "filter", "--"]);
        attributes.args(paths);
        let (status, said, errors) = self.output(attributes)?;
        if status != Some(0) {
            return Err(explain(&errors));
        }
        no_filter(&said)
    }

    /// The next commit starts from `files`, those of a commit or a tree.
    pub(super) fn start_from(&self, files: &str) -> Result<(), String> {
        self.run(self.git(&["read-tree", files])).map(|_| ())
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

    /// Joins `change` into the file `path`, which is `there` in the commit it
    /// starts from. Returns whether it was joined with other code.
    pub(super) fn add(
        &self,
        there: Option<&Entry>,
        path: &str,
        change: &Change,
    ) -> Result<bool, String> {
        let text = match there {
            Some(entry) if entry.kind == "blob" && FILE_MODES.contains(&&*entry.mode) => {
                let (status, text, errors) =
                    self.output(self.git(&["cat-file", "blob", &entry.object]))?;
                if status != Some(0) {
                    return Err(explain(&errors));
                }
                Some(String::from_utf8(text).map_err(|_| "is not text there")?)
            }
            Some(_) => return Err("is not a file there".to_owned()),
            None => None,
        };
        let mode = there.map_or(NEW_FILE, |entry| &entry.mode);
        let outcome = join(text.as_deref(), change, |a, b, c| self.merge(a, b, c))?;
        let joined = matches!(outcome, Outcome::Joined(_));
        match outcome {
            Outcome::Same => {}
            Outcome::Delete => self.put(path, None)?,
            Outcome::Text(text) | Outcome::Joined(text) => {
                let file = self.write("text", &text)?;
                let mut hash = self.git(&["hash-object", "-w", "--no-filters", "--"]);
                hash.arg(file);
                let object = self.run(hash)?;
                self.put(path, Some((mode, &object)))?;
            }
        }
        Ok(joined)
    }

    /// The next commit has `file`, a mode and an object, at `path`; `None`
    /// when it has none there.
    pub(super) fn put(&self, path: &str, file: Option<(&str, &str)>) -> Result<(), String> {
        let command = if let Some((mode, object)) = file {
            self.git(&["update-index", "--add", "--cacheinfo", mode, object, path])
        } else {
            // Git wants a folder of files for this, but reads nothing there.
            let mut remove = self.git(&["--work-tree=."]);
            remove.args(["update-index", "--force-remove", "--", path]);
            remove
        };
        self.run(command).map(|_| ())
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
        let mut command = self.git(&["merge-file", "-p", "--quiet"]);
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

    /// The files of the next commit, which is made on `base`.
    pub(super) fn tree(&self, base: &str) -> Result<String, String> {
        // The texts of the other files are only on the remote.
        let tree = self.run(self.git(&["write-tree", "--missing-ok"]))?;
        let was = self.run(self.git(&["rev-parse", &format!("{base}^{{tree}}")]))?;
        if tree == was {
            return Err("the newest code there has all of it already".to_owned());
        }
        Ok(tree)
    }

    /// Commits `tree` on `parents` as `title`, signed when the user `signs`.
    pub(super) fn commit(
        &self,
        parents: &[&str],
        tree: &str,
        title: &str,
        signs: bool,
    ) -> Result<String, String> {
        let message = self.write("message", &format!("{title}\n"))?;
        let mut commit = self.git(&["commit-tree", tree]);
        for parent in parents {
            commit.args(["-p", parent]);
        }
        // It signs only when it is told to.
        if signs {
            commit.arg("-S");
        }
        commit.arg("-F").arg(message);
        self.run(commit)
    }

    /// The branches of the remote that match `pattern`, with their commits.
    pub(super) fn branches(&self, pattern: &str) -> Result<BTreeMap<String, String>, String> {
        self.branches_by(pattern, self.deadline)
    }

    fn branches_by(
        &self,
        pattern: &str,
        deadline: Instant,
    ) -> Result<BTreeMap<String, String>, String> {
        let pattern = format!("refs/heads/{pattern}");
        let list = self.git(&["ls-remote", "--", REMOTE, &pattern]);
        let (status, listed, errors) = self.output_by(list, Stdio::null(), deadline)?;
        if status != Some(0) {
            return Err(explain(&errors));
        }
        let listed = String::from_utf8_lossy(&listed);
        let branch = |line: &str| {
            let (commit, name) = line.split_once("\trefs/heads/")?;
            Some((name.to_owned(), commit.to_owned()))
        };
        Ok(listed.lines().filter_map(branch).collect())
    }

    /// Pushes `commit` as branch `branch`, which is at `was`, a commit before
    /// it, or not there when that is empty.
    pub(super) fn push(&self, commit: &str, branch: &str, was: &str) -> Result<(), String> {
        let to = format!("refs/heads/{branch}");
        // Only while it is so: nobody's work is replaced.
        let only = format!("--force-with-lease={to}:{was}");
        let what = format!("{commit}:{to}");
        let args = ["push", "--quiet", "--no-verify", &only, "--", REMOTE, &what];
        let Err(why) = self.run(self.git(&args)) else {
            return Ok(());
        };
        // The answer can be lost after the code arrived.
        match self.branches_by(branch, Instant::now() + LOOK_LIMIT) {
            Ok(there) if there.get(branch).is_some_and(|at| at == commit) => Ok(()),
            Ok(_) => Err(why),
            Err(_) => Err(format!(
                "{why}. It may have arrived: look for the branch {branch} on GitHub"
            )),
        }
    }
}

/// The ways to the network that `git` may use.
const fn protocols() -> &'static str {
    // The tests push to a folder.
    if cfg!(test) { "file" } else { PROTOCOLS }
}

/// What went wrong, from what Git wrote to its standard error.
pub(super) fn explain(errors: &str) -> String {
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
