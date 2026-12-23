//! `git` as the package layer runs it: on its own directory, never on the
//! repository Ruvi was opened in.

use std::path::Path;
use std::process::Command;

use super::PackageError;

/// Variables that point `git` at a repository. `git commit` sets some of them
/// for its editor, which may be Ruvi.
const REPOSITORY_ENV: [&str; 8] = [
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_DIR",
    "GIT_INDEX_FILE",
    "GIT_NAMESPACE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_SHALLOW_FILE",
    "GIT_WORK_TREE",
];

/// Settings that win over every config file: no hooks and no `ext::`
/// transport, which runs commands.
const SAFE_CONFIG: [&str; 6] = [
    "-c",
    "core.hooksPath=/dev/null",
    "-c",
    "protocol.ext.allow=never",
    "-c",
    "advice.detachedHead=false",
];

/// Runs `git <args>` in `dir` and returns its trimmed output. Only the user's
/// own configuration and that of a repository in `dir` itself apply. Never
/// prompts for credentials. `url` is only for the error message.
pub(super) fn git(dir: &Path, url: &str, args: &[&str]) -> Result<String, PackageError> {
    let git_err = |message: String| PackageError::Git {
        url: url.to_owned(),
        message,
    };
    let mut command = Command::new("git");
    command
        .current_dir(dir)
        .args(SAFE_CONFIG)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0");
    for name in REPOSITORY_ENV {
        command.env_remove(name);
    }
    if let Some(parent) = dir.parent() {
        // Do not look for a repository above `dir`.
        command.env("GIT_CEILING_DIRECTORIES", parent);
    }
    let output = command
        .output()
        .map_err(|e| git_err(format!("could not run git: {e}")))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    } else {
        Err(git_err(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ))
    }
}
