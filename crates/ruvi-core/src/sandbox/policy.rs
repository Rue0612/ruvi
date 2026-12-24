//! Sandbox allow-list policy, trampoline argument encoding/parsing and program resolution.

use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::path::{Path, PathBuf};

use thiserror::Error;

use super::{
    DEVICE_READ_PATHS, DEVICE_WRITE_PATHS, EXECUTE_FLAG, GIT_DIR, HOME_TOOLCHAIN_DIRS,
    LISTEN_LOCAL_FLAG, LOADER_DIRS, NETWORK_FLAG, PLUGIN_FLAG, PROC_SELF, PROGRAM_SEPARATOR,
    READ_FLAG, REQUIRE_LANDLOCK_FLAG, RESOLV_CONF, SYSTEM_EXEC_DIRS, SYSTEM_READ_DIRS, WRITE_FLAG,
    git,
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
    /// TCP connections and listening are allowed.
    pub network: bool,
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
        if self.network {
            args.push(OsString::from(NETWORK_FLAG));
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
                Some(NETWORK_FLAG) => {
                    policy.network = true;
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
    pub root: Option<&'a Path>,
    /// Granted capabilities.
    pub granted: &'a [Capability],
    /// The program, already resolved (see [`find_program`]).
    pub program: &'a Path,
    /// `$PATH`, for `exec` and for `#!/usr/bin/env` scripts.
    pub path_var: Option<&'a OsStr>,
    /// `$HOME`, for the toolchain directories of `exec`.
    pub home: Option<&'a Path>,
}

impl PluginSandbox<'_> {
    /// The policy: system files read-only, the plugin's own directory
    /// readable and runnable, its data directory writable, and the project,
    /// network and other programs only when granted.
    #[must_use]
    pub fn policy(&self) -> SandboxPolicy {
        let has = |cap| self.granted.contains(&cap);
        let mut policy = SandboxPolicy {
            network: has(Capability::Network),
            ..SandboxPolicy::default()
        };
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
            apply_project_rules(
                &mut policy,
                root,
                self.data_dir,
                has(Capability::ProjectRead),
                has(Capability::ProjectWrite),
                has(Capability::GitWrite),
            );
        }
        if policy.network {
            policy.read.extend(resolver_target());
        }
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
        policy
    }
}

/// Applies `project-read`, `project-write` and `git-write` rules for `root`.
fn apply_project_rules(
    policy: &mut SandboxPolicy,
    root: &Path,
    data_dir: &Path,
    project_read: bool,
    project_write: bool,
    git_write: bool,
) {
    if project_write {
        policy.write.push(root.to_path_buf());
    } else if project_read {
        policy.read.push(root.to_path_buf());
    }
    if git_write {
        git::apply_git_write_rules(policy, root, data_dir, project_write);
    } else if project_write {
        policy.protected.push(root.join(GIT_DIR));
    }
}

fn paths(list: &[&str]) -> impl Iterator<Item = PathBuf> {
    list.iter().map(PathBuf::from)
}

/// Where [`RESOLV_CONF`] really is, when it is a link elsewhere (often
/// into `/run`, which is otherwise closed).
fn resolver_target() -> Option<PathBuf> {
    let target = std::fs::canonicalize(RESOLV_CONF).ok()?;
    (target != Path::new(RESOLV_CONF)).then_some(target)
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
