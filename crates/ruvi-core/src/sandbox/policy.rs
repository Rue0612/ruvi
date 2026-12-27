//! Sandbox allow-list policy, trampoline argument encoding/parsing and program resolution.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::path::{Path, PathBuf};

use thiserror::Error;

use super::places::{Place, Places, ProjectRoot, Refused};
use super::{
    DEVICE_READ_PATHS, DEVICE_WRITE_PATHS, EXECUTE_FLAG, GIT_DIR, HOME_TOOLCHAIN_DIRS,
    LISTEN_LOCAL_FLAG, LOADER_DIRS, OwnFiles, PLACE_FLAG, PLUGIN_FLAG, PROC_SELF,
    PROGRAM_SEPARATOR, READ_FLAG, REQUIRE_LANDLOCK_FLAG, SITE_FILTER_FLAG, SYSTEM_EXEC_DIRS,
    SYSTEM_READ_DIRS, WRITE_FLAG, git,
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
    /// Optional plugin name, used to name its `[plugin.<name>]` table in
    /// refusal messages.
    pub plugin: Option<String>,
    /// Existing paths kept read-only even inside a `write` path, while the
    /// `write` paths inside them stay writable. Landlock cannot express this,
    /// so only bubblewrap enforces it; it is not part of the trampoline
    /// arguments.
    pub protected: Vec<PathBuf>,
    /// Which file each path of the plugin's and the project's was, writable
    /// and protected ones included. The trampoline runs nothing when one is
    /// another file, or when a writable path isn't here.
    pub places: BTreeMap<PathBuf, Place>,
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
    /// An option the trampoline does not know.
    #[error("unknown option `{0}`")]
    Unknown(String),
    /// Nothing after `--`.
    #[error("no program to run after `--`")]
    NoProgram,
}

impl SandboxPolicy {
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
        if let Some(plugin) = &self.plugin {
            args.push(OsString::from(PLUGIN_FLAG));
            args.push(OsString::from(plugin));
        }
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
                _ => return Err(ArgsError::Unknown(arg.to_string_lossy().into_owned())),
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
        let has = |cap| self.granted.contains(&cap);
        let mut policy = SandboxPolicy::default();
        policy.read.extend(paths(SYSTEM_READ_DIRS));
        policy.read.extend(paths(DEVICE_READ_PATHS));
        policy.read.push(PathBuf::from(PROC_SELF));
        policy.read.push(self.source.to_path_buf());
        policy.write.extend(paths(DEVICE_WRITE_PATHS));
        policy.write.push(self.data_dir.to_path_buf());
        if has(Capability::ListenLocal) {
            policy.listen_local.push(self.data_dir.to_path_buf());
        }
        if let Some(root) = self.root {
            apply_project_rules(&mut policy, root, self.data_dir, self.granted);
        }
        find_places(&mut policy, self.root, self.data_dir, self.own_files)?;
        policy.execute.extend(paths(LOADER_DIRS));
        policy.execute.push(self.source.to_path_buf());
        policy.execute.push(self.program.to_path_buf());
        policy
            .execute
            .extend(script_interpreters(self.program, self.path_var));
        if has(Capability::Exec) {
            policy.execute.extend(paths(SYSTEM_EXEC_DIRS));
            let search = self.path_var.map(std::env::split_paths);
            let dirs = search.into_iter().flatten().filter(|d| d.is_absolute());
            let toolchains = self
                .home
                .into_iter()
                .flat_map(|home| HOME_TOOLCHAIN_DIRS.iter().map(move |d| home.join(d)));
            for dir in dirs.chain(toolchains) {
                policy.read.push(dir.clone());
                policy.execute.push(dir);
            }
        }
        dedup(&mut policy.read);
        dedup(&mut policy.write);
        dedup(&mut policy.execute);
        dedup(&mut policy.listen_local);
        dedup(&mut policy.protected);
        Ok(policy)
    }
}

/// Applies `project-read`, `project-write` and `git-write` rules for `root`.
fn apply_project_rules(
    policy: &mut SandboxPolicy,
    root: &ProjectRoot,
    data_dir: &Path,
    granted: &[Capability],
) {
    let root = root.path();
    let project_write = granted.contains(&Capability::ProjectWrite);
    if project_write {
        policy.write.push(root.to_path_buf());
    } else if granted.contains(&Capability::ProjectRead) {
        policy.read.push(root.to_path_buf());
    }
    if granted.contains(&Capability::GitWrite) {
        git::apply_git_write_rules(policy, root, data_dir, project_write);
    } else if project_write {
        policy.protected.push(root.join(GIT_DIR));
    }
}

/// Finds the file behind every path of `policy` that a plugin may change, the
/// ones carved out of those, and the project's and repository's folders.
fn find_places(
    policy: &mut SandboxPolicy,
    root: Option<&ProjectRoot>,
    data_dir: &Path,
    own_files: &OwnFiles,
) -> Result<(), Refused> {
    let places = Places::new(root, data_dir);
    let mut found = BTreeMap::new();
    let is_device = |path: &Path| DEVICE_WRITE_PATHS.iter().any(|d| path == Path::new(d));
    for path in policy.write.iter().chain(&policy.listen_local) {
        if is_device(path) {
            continue;
        }
        found.insert(path.clone(), places.open(path, true)?);
        // Ruvi chose the data directory, and it holds nothing of Ruvi's.
        if path != data_dir {
            own_files.check(path)?;
        }
    }
    for path in &policy.protected {
        found.insert(path.clone(), places.open(path, false)?);
    }
    if let Some(root) = root.map(ProjectRoot::path)
        && policy.read.iter().any(|path| path == root)
    {
        found.insert(root.to_path_buf(), places.open(root, true)?);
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
    find_places(&mut policy, Some(root), data_dir, own_files)
}

fn paths(list: &[&str]) -> impl Iterator<Item = PathBuf> {
    list.iter().map(PathBuf::from)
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
    std::fs::File::open(program)
        .ok()?
        .take(MAX_SHEBANG_LEN as u64)
        .read_to_end(&mut head)
        .ok()?;
    let rest = head.strip_prefix(b"#!")?;
    let end = rest.iter().position(|&b| b == b'\n').unwrap_or(rest.len());
    Some(String::from_utf8_lossy(&rest[..end]).trim().to_owned())
}
