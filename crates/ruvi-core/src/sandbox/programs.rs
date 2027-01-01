//! Finding the programs that something runs.

use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::untrusted::{LastLink, open_plain};

/// Longest `#!` line read to find a script's interpreter.
const MAX_SHEBANG_LEN: usize = 256;
/// Name of the program that `#!/usr/bin/env <program>` scripts go through.
const ENV_PROGRAM: &str = "env";
/// What a system adds to the name of a program.
const NAME_ENDS: &[&str] = if cfg!(windows) {
    &["", ".exe", ".cmd", ".bat"]
} else {
    &[""]
};
/// `$PATH` when the user's has no full path in it.
const DEFAULT_PATH: &str = "/usr/bin:/bin";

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
    programs_in(std::env::split_paths(path_var?), program).next()
}

/// The program `name` of the user's `$PATH`. A `name` with a `/` has to be a
/// full path.
#[must_use]
pub fn find_user_program(name: &str) -> Option<PathBuf> {
    let found = find_program(name, Path::new("/"), std::env::var_os("PATH").as_deref());
    found.filter(|program| is_executable(program))
}

/// Every program called `name` in `dirs`, in their order. All that Ruvi looks
/// for by name is found here, and only in full paths: a relative one could be
/// a folder of the project.
pub(crate) fn programs_in(
    dirs: impl Iterator<Item = PathBuf>,
    name: &str,
) -> impl Iterator<Item = PathBuf> {
    dirs.filter(|dir| dir.is_absolute())
        .flat_map(move |dir| {
            NAME_ENDS
                .iter()
                .map(move |end| dir.join(format!("{name}{end}")))
        })
        .filter(|program| is_executable(program))
}

/// A command for the program `name` of the system, such as `git`. Neither it
/// nor what it starts by name is looked up in a folder relative to the
/// current one, which can be a project nobody trusts.
#[must_use]
pub fn system_command(name: &str) -> Command {
    command_in(name, std::env::var_os("PATH").as_deref())
}

fn command_in(name: &str, path_var: Option<&OsStr>) -> Command {
    let path = full_paths(path_var);
    let found = find_program(name, Path::new("/"), Some(&path));
    let mut command = Command::new(found.unwrap_or_else(|| PathBuf::from(name)));
    // One that was not found is looked up there again, and fails.
    command.env("PATH", path);
    command
}

/// The folders of `path_var` that are full paths. Never empty: that would
/// mean the current folder.
fn full_paths(path_var: Option<&OsStr>) -> OsString {
    let dirs = path_var.into_iter().flat_map(std::env::split_paths);
    let full = std::env::join_paths(dirs.filter(|dir| dir.is_absolute()));
    let full = full.ok().filter(|path| !path.is_empty());
    full.unwrap_or_else(|| OsString::from(DEFAULT_PATH))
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
    open_plain(program, LastLink::Follow)
        .ok()?
        .take(MAX_SHEBANG_LEN as u64)
        .read_to_end(&mut head)
        .ok()?;
    let rest = head.strip_prefix(b"#!")?;
    let end = rest.iter().position(|&b| b == b'\n').unwrap_or(rest.len());
    Some(String::from_utf8_lossy(&rest[..end]).trim().to_owned())
}

#[cfg(all(test, unix))]
#[path = "programs_tests.rs"]
mod tests;
