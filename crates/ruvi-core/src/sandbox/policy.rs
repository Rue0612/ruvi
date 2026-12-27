//! Sandbox allow-list policy and program resolution.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};

use super::child::ChildRules;
use super::places::{Place, Places, ProjectRoot, Refused};
use super::untrusted::{LastLink, open_plain};
use super::{
    DEVICE_READ_PATHS, DEVICE_WRITE_PATHS, HOME_TOOLCHAIN_DIRS, LOADER_DIRS, OwnFiles, PROC_SELF,
    SYSTEM_EXEC_DIRS, SYSTEM_READ_DIRS,
    git::{self, GitDirs},
};
use crate::plugin_api::Capability;

/// Longest `#!` line read to find a script's interpreter.
const MAX_SHEBANG_LEN: usize = 256;
/// Name of the program that `#!/usr/bin/env <program>` scripts go through.
const ENV_PROGRAM: &str = "env";

/// The allow list of one sandboxed process.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SandboxPolicy {
    /// Paths the program may read (files, and directories recursively).
    pub read: Vec<PathBuf>,
    /// Paths the program may read and change (without creating Unix sockets).
    pub write: Vec<PathBuf>,
    /// Paths whose programs may be run.
    pub execute: Vec<PathBuf>,
    /// Paths where the program may create local Unix sockets (`listen-local`,
    /// Landlock `AccessFs::MakeSock`).
    pub listen_local: Vec<PathBuf>,
    /// Socket of the site filter, when the plugin reaches any site. Only
    /// safe inside bubblewrap, whose network namespace has no other way out.
    pub site_filter: Option<PathBuf>,
    /// Refuse to run the program when the kernel has no Landlock: nothing
    /// else would confine it.
    pub require_landlock: bool,
    /// The program is a plugin's service: it never runs without Landlock, and
    /// no key of `config.toml` changes that (decision 0069).
    pub service: bool,
    /// Optional plugin name, used to name its `[plugin.<name>]` table in
    /// refusal messages.
    pub plugin: Option<String>,
    /// Existing paths kept read-only even inside a `write` path, while the
    /// `write` paths inside them stay writable. Landlock cannot express this,
    /// so only bubblewrap enforces it; it is not part of the trampoline
    /// arguments.
    pub protected: Vec<PathBuf>,
    /// Which file each path was, protected ones included. The trampoline runs
    /// nothing when one is another file, or when a path to read or change
    /// isn't here nor [the system's](Self::is_system).
    pub places: BTreeMap<PathBuf, Place>,
    /// Set for a sandbox that a plugin's service asked for.
    pub child: Option<ChildRules>,
}

impl SandboxPolicy {
    /// Whether something was at `path` that the program can't do without: all
    /// but what it only reads, which bubblewrap can leave out.
    #[must_use]
    pub fn must_exist(&self, path: &Path) -> bool {
        let existed = self.places.get(path).is_some_and(Place::existed);
        existed && !self.read.iter().chain(&self.execute).any(|p| p == path)
    }

    /// Whether `path` is one of the fixed system paths, which no plugin can
    /// replace. Any other path to read or change needs a [`Place`].
    #[must_use]
    pub fn is_system(path: &Path) -> bool {
        [SYSTEM_READ_DIRS, DEVICE_READ_PATHS, DEVICE_WRITE_PATHS]
            .concat()
            .iter()
            .any(|system| path == Path::new(system))
            || path == Path::new(PROC_SELF)
    }

    /// The protected paths that Landlock alone leaves writable, because
    /// they lie inside a `write` path. Only bubblewrap keeps them read-only.
    #[must_use]
    pub fn protected_only_with_bubblewrap(&self) -> Vec<&Path> {
        self.protected
            .iter()
            .filter(|p| self.write.iter().any(|w| p.starts_with(w)))
            .map(PathBuf::as_path)
            .collect()
    }
}

/// Everything the plugin policy is built from.
#[derive(Clone, Copy, Debug)]
pub struct PluginSandbox<'a> {
    /// The plugin's source directory (read and run).
    pub source: &'a Path,
    /// The plugin's data directory (read and write; holds the private temp
    /// directory).
    pub data_dir: &'a Path,
    /// Project root, readable with `project-read`, writable with
    /// `project-write`.
    pub root: Option<&'a ProjectRoot>,
    /// Granted capabilities.
    pub granted: &'a [Capability],
    /// Ruvi's own files, which no plugin may change.
    pub own_files: &'a OwnFiles,
    /// The program, already resolved (see [`find_program`]).
    pub program: &'a Path,
    /// `$PATH`, for `exec` and for `#!/usr/bin/env` scripts.
    pub path_var: Option<&'a OsStr>,
    /// `$HOME`, for the toolchain directories of `exec`.
    pub home: Option<&'a Path>,
}

impl PluginSandbox<'_> {
    /// The policy: system files read-only, the plugin's own directory
    /// readable and runnable, its data directory writable, and the project
    /// and other programs only when granted. Never the network.
    ///
    /// # Errors
    /// [`Refused`] when a path the plugin may change goes through a link that
    /// isn't the user's, or holds Ruvi's own files.
    pub fn policy(&self) -> Result<SandboxPolicy, Refused> {
        Rules {
            installed: &[self.source],
            read: None,
            writable: &[self.data_dir],
            own: self.data_dir,
            data_dir: self.data_dir,
            root: self.root,
            git: self.root.and_then(GitDirs::find),
            reads_git: false,
            granted: self.granted,
            own_files: self.own_files,
            program: self.program,
            path_var: self.path_var,
            home: self.home,
        }
        .policy()
    }
}

/// What the policy of a plugin and that of its service are both built from.
pub(super) struct Rules<'a> {
    /// Folders Ruvi installed for it: read and run.
    pub installed: &'a [&'a Path],
    /// A file it reads besides those.
    pub read: Option<&'a Path>,
    /// Folders it may change. They are `data_dir` or in it.
    pub writable: &'a [&'a Path],
    /// The writable folder where it may listen, and whose worktrees are its
    /// own.
    pub own: &'a Path,
    /// The plugin's data directory.
    pub data_dir: &'a Path,
    pub root: Option<&'a ProjectRoot>,
    /// The repository of `root`.
    pub git: Option<GitDirs>,
    /// Whether `project-read` reads `git` too when it is outside `root`, as a
    /// linked worktree's is. Only for one that was checked like the project.
    pub reads_git: bool,
    pub granted: &'a [Capability],
    pub own_files: &'a OwnFiles,
    pub program: &'a Path,
    pub path_var: Option<&'a OsStr>,
    pub home: Option<&'a Path>,
}

impl Rules<'_> {
    pub fn policy(&self) -> Result<SandboxPolicy, Refused> {
        let has = |cap| self.granted.contains(&cap);
        let mut policy = SandboxPolicy::default();
        policy.read.extend(paths(SYSTEM_READ_DIRS));
        policy.read.extend(paths(DEVICE_READ_PATHS));
        policy.read.push(PathBuf::from(PROC_SELF));
        policy.read.extend(owned(self.installed));
        policy.read.extend(self.read.map(Path::to_path_buf));
        policy.write.extend(paths(DEVICE_WRITE_PATHS));
        policy.write.extend(owned(self.writable));
        if has(Capability::ListenLocal) {
            policy.listen_local.push(self.own.to_path_buf());
        }
        if let Some(root) = self.root {
            git::apply_project_rules(&mut policy, root, self.git.clone(), self.own, self.granted);
        }
        if self.reads_git && has(Capability::ProjectRead) {
            let common = self.git.iter().map(|git| git.common.clone());
            policy.read.extend(common);
        }
        if let (Some(git), Some(root)) = (&self.git, self.root)
            && has(Capability::ProjectWrite)
            && git.common.starts_with(root.real())
        {
            policy.protected.push(git.common.clone());
        }
        policy.execute.extend(paths(LOADER_DIRS));
        policy.execute.extend(owned(self.installed));
        policy.execute.push(self.program.to_path_buf());
        policy
            .execute
            .extend(script_interpreters(self.program, self.path_var));
        let known: Vec<&Path> = std::iter::once(self.data_dir)
            .chain(self.installed.iter().copied())
            .chain(self.read.and_then(Path::parent))
            .collect();
        let places = Places::new(self.root, &known);
        find_places(&mut policy, &places, self.data_dir, self.own_files)?;
        if has(Capability::Exec) {
            self.add_programs(&mut policy, &places);
        }
        dedup(&mut policy.read);
        dedup(&mut policy.write);
        dedup(&mut policy.execute);
        dedup(&mut policy.listen_local);
        dedup(&mut policy.protected);
        Ok(policy)
    }

    /// The programs of the system, of `$PATH` and of the toolchains, for
    /// `exec`.
    fn add_programs(&self, policy: &mut SandboxPolicy, places: &Places) {
        policy.execute.extend(paths(SYSTEM_EXEC_DIRS));
        let search = self.path_var.map(std::env::split_paths);
        let dirs = search.into_iter().flatten().filter(|d| d.is_absolute());
        let toolchains = self
            .home
            .into_iter()
            .flat_map(|home| HOME_TOOLCHAIN_DIRS.iter().map(move |d| home.join(d)));
        for dir in dirs.chain(toolchains) {
            if let Some(place) = places.programs(&dir, self.home, self.own_files) {
                policy.places.entry(dir.clone()).or_insert(place);
                policy.read.push(dir.clone());
                policy.execute.push(dir);
            }
        }
    }
}

/// Finds the file behind every path of `policy` that isn't the system's.
fn find_places(
    policy: &mut SandboxPolicy,
    places: &Places,
    data_dir: &Path,
    own_files: &OwnFiles,
) -> Result<(), Refused> {
    let mut found = BTreeMap::new();
    let ours = |path: &&PathBuf| !SandboxPolicy::is_system(path);
    let writable = policy.write.iter().chain(&policy.listen_local);
    for path in writable.filter(ours) {
        found.insert(path.clone(), places.writable(path)?);
        // Ruvi chose the data directory, and it holds nothing of Ruvi's.
        if path != data_dir {
            own_files.check(path, &places.real(path))?;
        }
    }
    for path in policy.protected.iter().chain(&policy.read).filter(ours) {
        if !found.contains_key(path) {
            found.insert(path.clone(), places.read_only(path)?);
        }
    }
    policy.places = found;
    Ok(())
}

/// Checks that a plugin may have `capability` in the project at `root`.
///
/// # Errors
/// [`Refused`], with the path that is in the way.
pub fn check_grant(
    capability: Capability,
    root: &ProjectRoot,
    data_dir: &Path,
    own_files: &OwnFiles,
) -> Result<(), Refused> {
    let mut policy = SandboxPolicy::default();
    git::apply_project_rules(
        &mut policy,
        root,
        GitDirs::find(root),
        data_dir,
        &[capability],
    );
    let places = Places::new(Some(root), &[data_dir]);
    find_places(&mut policy, &places, data_dir, own_files)
}

fn paths(list: &[&str]) -> impl Iterator<Item = PathBuf> {
    list.iter().map(PathBuf::from)
}

fn owned<'a>(list: &'a [&'a Path]) -> impl Iterator<Item = PathBuf> + 'a {
    list.iter().map(|path| path.to_path_buf())
}

/// Removes repeated paths, keeping the first of each.
fn dedup(list: &mut Vec<PathBuf>) {
    let mut seen = std::collections::BTreeSet::new();
    list.retain(|p| seen.insert(p.clone()));
}

/// Finds `program` like the OS does: a name without `/` is looked up in
/// `path_var`; a relative path with a `/` is relative to `cwd`.
#[must_use]
pub fn find_program(program: &str, cwd: &Path, path_var: Option<&OsStr>) -> Option<PathBuf> {
    let path = Path::new(program);
    if path.is_absolute() {
        return Some(path.to_path_buf());
    }
    if program.contains('/') {
        return Some(cwd.join(path));
    }
    std::env::split_paths(path_var?)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(program))
        .find(|candidate| is_executable(candidate))
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    const ANY_EXECUTE_BITS: u32 = 0o111;
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & ANY_EXECUTE_BITS != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

/// The programs the kernel runs for a `#!` script: its interpreter and, for
/// `#!/usr/bin/env name`, the program `name` found in `path_var`. Empty for
/// anything that is not a script.
#[must_use]
pub fn script_interpreters(program: &Path, path_var: Option<&OsStr>) -> Vec<PathBuf> {
    let Some(line) = shebang(program) else {
        return Vec::new();
    };
    let mut words = line.split_whitespace();
    let Some(interpreter) = words.next() else {
        return Vec::new();
    };
    let interpreter = PathBuf::from(interpreter);
    let mut found = vec![interpreter.clone()];
    if interpreter.file_name() == Some(OsStr::new(ENV_PROGRAM)) {
        let target = words.find(|w| !w.starts_with('-'));
        let resolved = target.and_then(|name| find_program(name, Path::new("/"), path_var));
        found.extend(resolved);
    }
    // The plugin writes this line: only a program may come out of it, never
    // a directory whose programs would all become runnable.
    found.retain(|path| is_executable(path));
    found
}

/// The text after `#!` on the first line of `program`, if it has one.
fn shebang(program: &Path) -> Option<String> {
    let mut head = Vec::with_capacity(MAX_SHEBANG_LEN);
    open_plain(program, LastLink::Follow)?
        .take(MAX_SHEBANG_LEN as u64)
        .read_to_end(&mut head)
        .ok()?;
    let rest = head.strip_prefix(b"#!")?;
    let end = rest.iter().position(|&b| b == b'\n').unwrap_or(rest.len());
    Some(String::from_utf8_lossy(&rest[..end]).trim().to_owned())
}
