//! The user's own Git ignore rules, for a service that reads a project
//! (decision 0074).
//!
//! What the user's global ignore file names is often private, and a service
//! that copies the project must leave it out. Its sandbox shows neither that
//! file nor `~/.gitconfig`, which can hold secrets, so it gets a copy of the
//! rules alone.

use std::ffi::OsStr;
use std::io::{ErrorKind, Read as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use thiserror::Error;

use super::service_access::ServiceRequest;
use crate::no_links;
use crate::sandbox::{ProjectRoot, find_program, find_system_program};

const GIT: &str = "git";
/// The setting with the path of the file.
const SETTING: &str = "core.excludesFile";
/// Where the setting may come from. A project's own config is somebody else's
/// text: it could name any private file of the user.
const USERS_SCOPES: [&str; 2] = ["system", "global"];
/// Where Git looks without the setting, in the folder for the user's config.
const DEFAULT_FILE: &str = "git/ignore";
const CONFIG_DIR: &str = ".config";
/// Longer than any such file, and short enough to read at once.
const MAX_BYTES: u64 = 1024 * 1024;

/// Why the rules can't be read. The service doesn't start then: it would copy
/// private files and say nothing.
#[derive(Debug, Error)]
pub enum IgnoreRefused {
    /// Git doesn't say where they are.
    #[error("cannot ask Git for {SETTING}: {0}")]
    Git(String),
    /// Git would look for it in the project.
    #[error("{SETTING} is {}, and only a full path or one with ~/ counts here", .0.display())]
    Relative(PathBuf),
    /// Who can change the folder chooses what is read.
    #[error("a link that a plugin can change leads to {}, your global Git ignore file", .0.display())]
    Link(PathBuf),
    /// It isn't a file, or can't be opened.
    #[error("cannot read {}, your global Git ignore file: {reason}", .path.display())]
    Read {
        /// The file.
        path: PathBuf,
        /// What went wrong.
        reason: String,
    },
}

/// The rules for `project`, as Git finds them in the user's and the system's
/// config. Empty when there are none.
///
/// # Errors
/// [`IgnoreRefused`] when there may be some and they can't be read.
pub(super) fn users_rules(
    request: &ServiceRequest,
    project: &ProjectRoot,
    home: &Path,
) -> Result<Vec<u8>, IgnoreRefused> {
    let config_dir = request.config_home.filter(|dir| dir.is_absolute());
    let config_dir = config_dir.map_or_else(|| home.join(CONFIG_DIR), Path::to_path_buf);
    let path = match setting(request.path_var, project.real(), home, &config_dir)? {
        // An empty one turns the default off too.
        Some(path) if path.as_os_str().is_empty() => return Ok(Vec::new()),
        Some(path) if !path.is_absolute() => return Err(IgnoreRefused::Relative(path)),
        Some(path) => path,
        None => config_dir.join(DEFAULT_FILE),
    };
    let way = ProjectRoot::new(&path);
    let plugin_data = request.data_dir.parent().unwrap_or(request.data_dir);
    if !way.way_is_known()
        || [project.real(), plugin_data]
            .iter()
            .any(|dir| way.linked_in(dir))
    {
        return Err(IgnoreRefused::Link(path));
    }
    read(way.real()).map_err(|reason| IgnoreRefused::Read { path, reason })
}

/// The last value of the setting that is the user's. It is asked in the
/// project, because the user's config can have parts for some folders only
/// (`includeIf`).
fn setting(
    path_var: Option<&OsStr>,
    project: &Path,
    home: &Path,
    config_dir: &Path,
) -> Result<Option<PathBuf>, IgnoreRefused> {
    let Some(git) = find_system_program(GIT, path_var) else {
        // Without Git nobody set anything. One that others can replace could
        // say what they like.
        return match find_program(GIT, Path::new("/"), path_var) {
            None => Ok(None),
            Some(found) => Err(IgnoreRefused::Git(format!(
                "others than root can change {}",
                found.display()
            ))),
        };
    };
    let mut command = Command::new(git);
    command
        .env_clear()
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", config_dir)
        .current_dir(project)
        .args(["config", "--null", "--show-scope", "--includes"])
        .args(["--type=path", "--get-all", SETTING])
        .stdin(Stdio::null());
    let (found, said) = run(command)
        .map_err(|err| IgnoreRefused::Git(format!("{err}, in {}", project.display())))?;
    if !found {
        return Ok(None);
    }
    // A scope and a value for each, the one that counts last.
    let mut parts = said.split(|byte| *byte == 0);
    let mut last = None;
    while let (Some(scope), Some(value)) = (parts.next(), parts.next()) {
        if USERS_SCOPES.iter().any(|users| users.as_bytes() == scope) {
            last = Some(path_of(value));
        }
    }
    Ok(last)
}

/// What `command` wrote. `false` when Git says that there is no such setting.
fn run(mut command: Command) -> std::io::Result<(bool, Vec<u8>)> {
    const NOT_SET: i32 = 1;
    let (mut told, stdout) = std::io::pipe()?;
    command.stdout(stdout).stderr(Stdio::null());
    let mut child = {
        // Whoever starts another program in this moment has files open for it.
        #[cfg(target_os = "linux")]
        let _turn = crate::sandbox::one_start_at_a_time();
        command.spawn()?
    };
    // It has the other end of the pipe.
    drop(command);
    let mut said = Vec::new();
    let read = told.by_ref().take(MAX_BYTES).read_to_end(&mut said);
    // One that still writes ends now.
    drop(told);
    let status = child.wait()?;
    read?;
    match status.code() {
        Some(0) => Ok((true, said)),
        Some(NOT_SET) => Ok((false, said)),
        _ => Err(std::io::Error::other(format!("git ended with {status}"))),
    }
}

/// The file at `real`, a path without links. Empty when there is none, as for
/// Git.
fn read(real: &Path) -> Result<Vec<u8>, String> {
    let found = match no_links::find(real) {
        Ok(found) => found,
        Err(err) if matches!(err.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            return Ok(Vec::new());
        }
        Err(err) => return Err(err.to_string()),
    };
    let (file, meta) = found.ok_or("it was replaced by a link")?;
    if !meta.is_file() {
        return Err("it is not a file".to_owned());
    }
    let file = no_links::reopen(file, real).map_err(|err| err.to_string())?;
    let mut rules = Vec::new();
    let read = file.take(MAX_BYTES + 1).read_to_end(&mut rules);
    read.map_err(|err| err.to_string())?;
    if rules.len() as u64 > MAX_BYTES {
        return Err(format!("it is larger than {} MiB", MAX_BYTES >> 20));
    }
    Ok(rules)
}

#[cfg(unix)]
fn path_of(bytes: &[u8]) -> PathBuf {
    use std::os::unix::ffi::OsStrExt as _;
    OsStr::from_bytes(bytes).into()
}

/// Systems without the plugin sandbox, where no service runs.
#[cfg(not(unix))]
fn path_of(bytes: &[u8]) -> PathBuf {
    String::from_utf8_lossy(bytes).into_owned().into()
}
