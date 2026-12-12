//! What a sandboxed plugin or agent may touch (`:help plugin-sandbox`).
//!
//! This module is pure: it builds a [`SandboxPolicy`] from a plugin's grants
//! and turns it into the arguments of the `ruvi --sandbox-exec` trampoline.
//! The trampoline (in the `ruvi` binary) is the only place that enforces the
//! policy; on Linux it uses Landlock, then `exec`s the plugin. Running the
//! policy in a fresh process keeps the editor free of `unsafe` `pre_exec`
//! hooks (decision 0005).
//!
//! The policy is an allow list. Everything not listed is denied:
//!
//! - `read`: read files and list directories.
//! - `write`: everything `read` allows, plus create, change and delete.
//! - `execute`: run the programs found there (the program itself, its
//!   dynamic loader and, for a script, its interpreter).
//! - `network`: open TCP connections and listen. Off unless granted.
//!
//! Paths that do not exist are skipped by the trampoline: an allow rule
//! that cannot be added only takes access away.

use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::plugin_api::Capability;

/// First argument that turns `ruvi` into the sandbox trampoline.
pub const SANDBOX_EXEC_FLAG: &str = "--sandbox-exec";
/// Trampoline option: a path the program may read.
pub const READ_FLAG: &str = "--read";
/// Trampoline option: a path the program may read and change.
pub const WRITE_FLAG: &str = "--write";
/// Trampoline option: a path whose programs may be run.
pub const EXECUTE_FLAG: &str = "--execute";
/// Trampoline option: allow TCP connections and listening.
pub const NETWORK_FLAG: &str = "--network";
/// Separates the trampoline options from the program and its arguments.
pub const PROGRAM_SEPARATOR: &str = "--";

/// Prefix of the one line the trampoline writes on stderr before it runs
/// the program: either a [`SandboxReport`] or an error.
pub const REPORT_PREFIX: &str = "ruvi-sandbox: ";
/// Key of the Landlock ABI in the report line (`landlock-abi=<n>`).
const LANDLOCK_ABI_KEY: &str = "landlock-abi=";
/// Marks an error line (`ruvi-sandbox: error: <reason>`).
pub const ERROR_MARK: &str = "error: ";

/// First Landlock ABI that can restrict TCP (Linux 6.7).
pub const NETWORK_MIN_LANDLOCK_ABI: u32 = 4;

/// Name of the private temporary directory inside the plugin's data
/// directory (`TMPDIR` points there; `/tmp` itself is not writable).
pub const PRIVATE_TMP_DIR: &str = ".ruvi-tmp";

/// System directories every sandboxed program may read: shared libraries,
/// configuration such as `/etc/ssl` and `/etc/resolv.conf`, and runtimes.
pub const SYSTEM_READ_DIRS: &[&str] = &[
    "/usr",
    "/lib",
    "/lib32",
    "/lib64",
    "/bin",
    "/sbin",
    "/etc",
    "/opt",
    "/nix/store",
];
/// Directories that hold the dynamic loader and shared libraries. The
/// kernel checks the execute right when it maps the loader of a program.
pub const LOADER_DIRS: &[&str] = &[
    "/lib",
    "/lib32",
    "/lib64",
    "/usr/lib",
    "/usr/lib32",
    "/usr/lib64",
    "/nix/store",
];
/// Directories of system programs, runnable with the `exec` grant.
pub const SYSTEM_EXEC_DIRS: &[&str] = &["/usr", "/bin", "/sbin", "/opt", "/nix/store"];
/// Devices every program may read.
pub const DEVICE_READ_PATHS: &[&str] = &["/dev/urandom", "/dev/random", "/dev/zero"];
/// Devices every program may write.
pub const DEVICE_WRITE_PATHS: &[&str] = &["/dev/null"];
/// The program's own `/proc` entry (resolved to its pid by the trampoline,
/// which keeps that pid when it runs the program). Other processes' `/proc`
/// entries, with their environment, stay hidden.
pub const PROC_SELF: &str = "/proc/self";
/// Toolchain directories under `$HOME` readable and runnable with the `exec`
/// grant, so agents can build (`cargo` is a `rustup` proxy that reads both).
pub const HOME_TOOLCHAIN_DIRS: &[&str] = &[".cargo", ".rustup"];

/// Longest `#!` line read to find a script's interpreter.
const MAX_SHEBANG_LEN: usize = 256;
/// Name of the program that `#!/usr/bin/env <program>` scripts go through.
const ENV_PROGRAM: &str = "env";

/// The allow list of one sandboxed process.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SandboxPolicy {
    /// Paths the program may read (files, and directories recursively).
    pub read: Vec<PathBuf>,
    /// Paths the program may read and change.
    pub write: Vec<PathBuf>,
    /// Paths whose programs may be run.
    pub execute: Vec<PathBuf>,
    /// TCP connections and listening are allowed.
    pub network: bool,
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
    /// The trampoline options for this policy, ending with `--` (the caller
    /// appends the program and its arguments).
    #[must_use]
    pub fn to_args(&self) -> Vec<OsString> {
        let mut args = Vec::new();
        for (flag, paths) in [
            (READ_FLAG, &self.read),
            (WRITE_FLAG, &self.write),
            (EXECUTE_FLAG, &self.execute),
        ] {
            for path in paths {
                args.push(OsString::from(flag));
                args.push(path.as_os_str().to_owned());
            }
        }
        if self.network {
            args.push(OsString::from(NETWORK_FLAG));
        }
        args.push(OsString::from(PROGRAM_SEPARATOR));
        args
    }

    /// Reads the trampoline arguments (everything after
    /// [`SANDBOX_EXEC_FLAG`]).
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
                Some(READ_FLAG) => &mut policy.read,
                Some(WRITE_FLAG) => &mut policy.write,
                Some(EXECUTE_FLAG) => &mut policy.execute,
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

/// What the trampoline could enforce, reported on its stderr.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SandboxReport {
    /// Landlock ABI version in effect; `0` means no Landlock at all.
    pub landlock_abi: u32,
}

/// The first stderr line of the trampoline, read back by Ruvi.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReportLine {
    /// The rules apply (as far as the kernel allows) and the program runs.
    Report(SandboxReport),
    /// The trampoline failed; the program does not run.
    Error(String),
}

impl SandboxReport {
    /// The report line, without the newline.
    #[must_use]
    pub fn to_line(self) -> String {
        format!("{REPORT_PREFIX}{LANDLOCK_ABI_KEY}{}", self.landlock_abi)
    }

    /// Reads a trampoline line. `None` when it is not one.
    #[must_use]
    pub fn parse_line(line: &str) -> Option<ReportLine> {
        let rest = line.trim_end().strip_prefix(REPORT_PREFIX)?;
        if let Some(reason) = rest.strip_prefix(ERROR_MARK) {
            return Some(ReportLine::Error(reason.to_owned()));
        }
        let abi = rest.strip_prefix(LANDLOCK_ABI_KEY)?.parse().ok()?;
        Some(ReportLine::Report(Self { landlock_abi: abi }))
    }

    /// What the user should know about this report, if anything: no
    /// sandbox at all, or a network that should be blocked but is not.
    #[must_use]
    pub fn warning(self, policy: &SandboxPolicy) -> Option<String> {
        if self.landlock_abi == 0 {
            return Some(
                "runs WITHOUT a sandbox: this Linux kernel has no Landlock \
                 (enable it with the `lsm=landlock,...` boot option)"
                    .to_owned(),
            );
        }
        if !policy.network && self.landlock_abi < NETWORK_MIN_LANDLOCK_ABI {
            return Some(format!(
                "can use the network: blocking it needs Linux 6.7 or newer \
                 (Landlock ABI {NETWORK_MIN_LANDLOCK_ABI}, this kernel has {})",
                self.landlock_abi
            ));
        }
        None
    }
}

/// The trampoline error line, without the newline.
#[must_use]
pub fn error_line(reason: &str) -> String {
    format!("{REPORT_PREFIX}{ERROR_MARK}{reason}")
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
        if let Some(root) = self.root {
            if has(Capability::ProjectWrite) {
                policy.write.push(root.to_path_buf());
            } else if has(Capability::ProjectRead) {
                policy.read.push(root.to_path_buf());
            }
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
        policy
    }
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

#[cfg(test)]
#[path = "sandbox_tests.rs"]
mod tests;
