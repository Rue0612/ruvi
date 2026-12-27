//! Sandbox allow-list policy, trampoline argument encoding/parsing and program resolution.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::path::{Path, PathBuf};

use thiserror::Error;

use super::child::{CHILD_FLAG, ChildRules};
use super::places::{Place, Places, ProjectRoot, Refused};
use super::untrusted::{LastLink, open_plain};
use super::{
    DEVICE_READ_PATHS, DEVICE_WRITE_PATHS, EXECUTE_FLAG, GIT_DIR, HOME_TOOLCHAIN_DIRS,
    LISTEN_LOCAL_FLAG, LOADER_DIRS, OwnFiles, PLACE_FLAG, PLUGIN_FLAG, PROC_SELF,
    PROGRAM_SEPARATOR, READ_FLAG, REQUIRE_LANDLOCK_FLAG, SERVICE_FLAG, SITE_FILTER_FLAG,
    SYSTEM_EXEC_DIRS, SYSTEM_READ_DIRS, WRITE_FLAG, git,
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

/// What the trampoline was asked to run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SandboxedCommand {
    /// The rules to apply.
    pub policy: SandboxPolicy,
    /// Program to run once the rules apply.
    pub program: OsString,
    /// Its arguments.
    pub args: Vec<OsString>,
}

/// Why the trampoline arguments could not be read.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ArgsError {
    /// An option that takes a path was last.
    #[error("`{0}` needs a path")]
    MissingPath(String),
    /// A `--place` without a valid file after its path.
    #[error("`{PLACE_FLAG}` needs a path and which file it is")]
    BadPlace,
    /// An option whose value makes no sense.
    #[error("`{0}` needs a valid value")]
    BadValue(String),
    /// An option the trampoline does not know.
    #[error("unknown option `{0}`")]
    Unknown(String),
    /// Nothing after `--`.
    #[error("no program to run after `--`")]
    NoProgram,
}

impl SandboxPolicy {
    /// Lets the program see `folder`, one of Ruvi's own that already exists,
    /// and connect to the sockets in it. It can change nothing there.
    ///
    /// # Errors
    /// [`Refused`] when it is a link or can't be opened.
    pub fn show(&mut self, folder: &Path) -> Result<(), Refused> {
        let place = Places::new(None, &[folder]).read_only(folder)?;
        self.places.insert(folder.to_path_buf(), place);
        self.read.push(folder.to_path_buf());
        Ok(())
    }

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

    /// The trampoline options for this policy, ending with `--` (the caller
    /// appends the program and its arguments).
    #[must_use]
    pub fn to_args(&self) -> Vec<OsString> {
        let mut args = Vec::new();
        for (flag, paths) in [
            (READ_FLAG, &self.read),
            (WRITE_FLAG, &self.write),
            (EXECUTE_FLAG, &self.execute),
            (LISTEN_LOCAL_FLAG, &self.listen_local),
        ] {
            for path in paths {
                args.push(OsString::from(flag));
                args.push(path.as_os_str().to_owned());
            }
        }
        for (path, place) in &self.places {
            args.push(OsString::from(PLACE_FLAG));
            args.push(path.as_os_str().to_owned());
            args.push(OsString::from(place.to_arg()));
        }
        if let Some(socket) = &self.site_filter {
            args.push(OsString::from(SITE_FILTER_FLAG));
            args.push(socket.as_os_str().to_owned());
        }
        if self.require_landlock {
            args.push(OsString::from(REQUIRE_LANDLOCK_FLAG));
        }
        if self.service {
            args.push(OsString::from(SERVICE_FLAG));
        }
        if let Some(plugin) = &self.plugin {
            args.push(OsString::from(PLUGIN_FLAG));
            args.push(OsString::from(plugin));
        }
        args.extend(self.child.iter().flat_map(ChildRules::to_args));
        args.push(OsString::from(PROGRAM_SEPARATOR));
        args
    }

    /// Reads the trampoline arguments (everything after
    /// [`super::SANDBOX_EXEC_FLAG`]).
    ///
    /// # Errors
    ///
    /// See [`ArgsError`].
    pub fn parse_args(
        args: impl IntoIterator<Item = OsString>,
    ) -> Result<SandboxedCommand, ArgsError> {
        let mut policy = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            let list = match arg.to_str() {
                Some(PROGRAM_SEPARATOR) => {
                    let program = args.next().ok_or(ArgsError::NoProgram)?;
                    return Ok(SandboxedCommand {
                        policy,
                        program,
                        args: args.collect(),
                    });
                }
                Some(SITE_FILTER_FLAG) => {
                    let socket = args.next().ok_or_else(|| {
                        ArgsError::MissingPath(arg.to_string_lossy().into_owned())
                    })?;
                    policy.site_filter = Some(PathBuf::from(socket));
                    continue;
                }
                Some(PLACE_FLAG) => {
                    let path = args.next().ok_or(ArgsError::BadPlace)?;
                    let place = args.next().ok_or(ArgsError::BadPlace)?;
                    let place = place.to_str().and_then(Place::parse);
                    let place = place.ok_or(ArgsError::BadPlace)?;
                    policy.places.insert(PathBuf::from(path), place);
                    continue;
                }
                Some(REQUIRE_LANDLOCK_FLAG) => {
                    policy.require_landlock = true;
                    continue;
                }
                Some(SERVICE_FLAG) => {
                    policy.service = true;
                    continue;
                }
                Some(PLUGIN_FLAG) => {
                    let name = args.next().ok_or_else(|| {
                        ArgsError::MissingPath(arg.to_string_lossy().into_owned())
                    })?;
                    policy.plugin = Some(name.to_string_lossy().into_owned());
                    continue;
                }
                Some(READ_FLAG) => &mut policy.read,
                Some(WRITE_FLAG) => &mut policy.write,
                Some(EXECUTE_FLAG) => &mut policy.execute,
                Some(LISTEN_LOCAL_FLAG) => &mut policy.listen_local,
                Some(CHILD_FLAG) => {
                    policy.child = Some(ChildRules::default());
                    continue;
                }
                other => {
                    if let (Some(child), Some(flag)) = (&mut policy.child, other)
                        && child.read_arg(flag, || args.next())?
                    {
                        continue;
                    }
                    return Err(ArgsError::Unknown(arg.to_string_lossy().into_owned()));
                }
            };
            let path = args
                .next()
                .ok_or_else(|| ArgsError::MissingPath(arg.to_string_lossy().into_owned()))?;
            list.push(PathBuf::from(path));
        }
        Err(ArgsError::NoProgram)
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
            apply_project_rules(&mut policy, root, self.own, self.granted);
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

/// Applies `project-read`, `project-write` and `git-write` rules for `root`.
fn apply_project_rules(
    policy: &mut SandboxPolicy,
    project: &ProjectRoot,
    data_dir: &Path,
    granted: &[Capability],
) {
    let root = project.path();
    let project_write = granted.contains(&Capability::ProjectWrite);
    if project_write {
        policy.write.push(root.to_path_buf());
    } else if granted.contains(&Capability::ProjectRead) {
        policy.read.push(root.to_path_buf());
    }
    if granted.contains(&Capability::GitWrite) {
        git::apply_git_write_rules(policy, project, data_dir, project_write);
    } else if project_write {
        policy.protected.push(root.join(GIT_DIR));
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
    apply_project_rules(&mut policy, root, data_dir, &[capability]);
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
pub(super) fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    const ANY_EXECUTE_BITS: u32 = 0o111;
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & ANY_EXECUTE_BITS != 0)
}

#[cfg(not(unix))]
pub(super) fn is_executable(path: &Path) -> bool {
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
