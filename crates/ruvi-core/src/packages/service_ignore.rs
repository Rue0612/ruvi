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
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use thiserror::Error;

use super::service_access::ServiceRequest;
use crate::no_links;
use crate::sandbox::{GIT_DIR, GitDirs, ProjectRoot, find_program, find_system_program};

const GIT: &str = "git";
/// The setting with the path of the file.
const SETTING: &str = "core.excludesFile";
/// Where the setting may come from. A project's own config is somebody else's
/// text: it could name any private file of the user.
const USERS_SCOPES: [&str; 2] = ["system", "global"];
/// Where Git looks without the setting, in the folder for the user's config.
const DEFAULT_FILE: &str = "git/ignore";
/// The user's config, in that folder and in the home folder.
const CONFIG_FILE: &str = "git/config";
const HOME_CONFIG_FILE: &str = ".gitconfig";
const CONFIG_DIR: &str = ".config";
/// Longer than any such file, and short enough to read at once.
const MAX_BYTES: u64 = 1024 * 1024;
/// How long Git may take for both answers. It reads the project's config too,
/// which can name a file that never ends.
pub(super) const ANSWER_LIMIT: Duration = Duration::from_secs(4);
/// Between two looks at whether Git has ended.
const PAUSE: Duration = Duration::from_millis(2);
/// The config for all users.
pub(super) const SYSTEM_CONFIG: &str = "/etc/gitconfig";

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

/// The rules for `project`, whose repository is `git`, as Git finds them in
/// the user's and the system's config. Empty when there are none.
///
/// # Errors
/// [`IgnoreRefused`] when there may be some and they can't be read.
pub(super) fn users_rules(
    request: &ServiceRequest,
    project: &ProjectRoot,
    git: Option<&GitDirs>,
    home: &Path,
) -> Result<Vec<u8>, IgnoreRefused> {
    let config_dir = request.config_home.filter(|dir| dir.is_absolute());
    let config_dir = config_dir.map_or_else(|| home.join(CONFIG_DIR), Path::to_path_buf);
    let set = match git_program(request.path_var, home, &config_dir)? {
        Some(program) => {
            let asked = Asked {
                program,
                project: project.real(),
                named: named(request.opened, project.real()),
                home,
                config_dir: &config_dir,
                deadline: Instant::now() + ANSWER_LIMIT,
            };
            asked.check_repository(git)?;
            asked.setting()?
        }
        None => None,
    };
    let path = match set {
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

/// The path of `project` on the way that the user took to `opened`, which is
/// the project or in it.
fn named<'a>(opened: &'a ProjectRoot, project: &Path) -> &'a Path {
    let inside = opened.real().strip_prefix(project);
    let depth = inside.map_or(0, |inside| inside.components().count());
    let path = opened.path();
    path.ancestors().nth(depth).unwrap_or(path)
}

/// The Git to ask. `None` when there is none and nobody set anything for it.
fn git_program(
    path_var: Option<&OsStr>,
    home: &Path,
    config_dir: &Path,
) -> Result<Option<PathBuf>, IgnoreRefused> {
    if let Some(git) = find_system_program(GIT, path_var) {
        return Ok(Some(git));
    }
    // One that others can replace could say what they like.
    if let Some(found) = find_program(GIT, Path::new("/"), path_var) {
        let found = found.display();
        return Err(IgnoreRefused::Git(format!(
            "others than root can change {found}"
        )));
    }
    without_git(home, config_dir).map(|()| None)
}

/// Checks that no config has rules that only Git can tell.
pub(super) fn without_git(home: &Path, config_dir: &Path) -> Result<(), IgnoreRefused> {
    let configs = [
        home.join(HOME_CONFIG_FILE),
        config_dir.join(CONFIG_FILE),
        SYSTEM_CONFIG.into(),
    ];
    // Also one that can't be looked at.
    let missing = |file: &PathBuf| matches!(file.try_exists(), Ok(false));
    match configs.iter().find(|file| !missing(file)) {
        None => Ok(()),
        Some(config) => Err(IgnoreRefused::Git(format!(
            "no Git that belongs to root is found, and there is {}",
            config.display()
        ))),
    }
}

/// Git, with what it is asked for one project.
struct Asked<'a> {
    program: PathBuf,
    project: &'a Path,
    /// The project's path as the user opened it.
    named: &'a Path,
    home: &'a Path,
    config_dir: &'a Path,
    /// When all its answers must be there.
    deadline: Instant,
}

impl Asked<'_> {
    /// Checks that Git takes the project's repository, and for the one Ruvi
    /// found, if it did. When Git refuses it, it goes on without the parts of
    /// the user's config for that folder (`includeIf`), and only warns.
    fn check_repository(&self, git: Option<&GitDirs>) -> Result<(), IgnoreRefused> {
        // Ruvi doesn't follow every kind that Git does.
        let has_one = |dir: &Path| dir.join(GIT_DIR).symlink_metadata().is_ok();
        if git.is_none() && !self.project.ancestors().any(has_one) {
            return Ok(());
        }
        let said = self.ask(&["rev-parse", "--git-common-dir"])?;
        let Some(git) = git else {
            return Ok(());
        };
        let common = said.and_then(|said| {
            let path = said.strip_suffix(b"\n").unwrap_or(&said);
            // What Ruvi found is a real path.
            self.project.join(path_of(path)).canonicalize().ok()
        });
        if common.as_ref() == Some(&git.common) {
            return Ok(());
        }
        Err(IgnoreRefused::Git(format!(
            "it uses another repository than {}",
            git.common.display()
        )))
    }

    /// The last value of the setting that is the user's. It is asked in the
    /// project, because the user's config can have parts for some folders only
    /// (`includeIf`).
    fn setting(&self) -> Result<Option<PathBuf>, IgnoreRefused> {
        let args = ["config", "--null", "--show-scope", "--includes"];
        let args = [&args[..], &["--type=path", "--get-all", SETTING]].concat();
        let Some(said) = self.ask(&args)? else {
            return Ok(None);
        };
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

    /// What Git writes for `args`. `None` when it says that there is nothing.
    fn ask(&self, args: &[&str]) -> Result<Option<Vec<u8>>, IgnoreRefused> {
        const NOTHING: i32 = 1;
        let mut command = Command::new(&self.program);
        command
            .env_clear()
            .env("HOME", self.home)
            .env("XDG_CONFIG_HOME", self.config_dir)
            // As the user wrote it, for a part of their config that names it so.
            // Git takes it only when it is the same folder.
            .env("PWD", self.named)
            .current_dir(self.project)
            .args(args);
        let project = self.project.display();
        match run(command, self.deadline) {
            Ok((status, said)) if status.success() => Ok(Some(said)),
            Ok((status, _)) if status.code() == Some(NOTHING) => Ok(None),
            // Its own words can be the project's, so they aren't shown.
            Ok((status, _)) => Err(IgnoreRefused::Git(format!(
                "it ended with {status}. To see why, run `git {}` in {project}",
                args.join(" ")
            ))),
            Err(err) => Err(IgnoreRefused::Git(format!("{err}, in {project}"))),
        }
    }
}

/// How `command` ended and what it wrote. It is killed at `deadline`.
fn run(mut command: Command, deadline: Instant) -> std::io::Result<(ExitStatus, Vec<u8>)> {
    let (told, stdout) = std::io::pipe()?;
    command
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(Stdio::null());
    let mut child = {
        // Whoever starts another program in this moment has files open for it.
        #[cfg(target_os = "linux")]
        let _turn = crate::sandbox::one_start_at_a_time();
        command.spawn()?
    };
    // It has the other end of the pipe.
    drop(command);
    // One that writes more than this ends, because nobody reads it.
    let said = std::thread::spawn(move || {
        let mut said = Vec::new();
        told.take(MAX_BYTES).read_to_end(&mut said).map(|_| said)
    });
    let ended = wait_until(&mut child, deadline);
    if !matches!(ended, Ok(Some(_))) {
        child.kill()?;
        child.wait()?;
    }
    let status = ended?.ok_or_else(|| std::io::Error::other("it didn't answer"))?;
    let said = said.join();
    let said = said.map_err(|_| std::io::Error::other("its answer can't be read"))??;
    Ok((status, said))
}

/// How `child` ended, or `None` when it still runs at `deadline`.
fn wait_until(child: &mut Child, deadline: Instant) -> std::io::Result<Option<ExitStatus>> {
    loop {
        let ended = child.try_wait()?;
        if ended.is_some() || Instant::now() >= deadline {
            return Ok(ended);
        }
        std::thread::sleep(PAUSE);
    }
}

/// The file at `real`, a path without links. Empty when there is none.
fn read(real: &Path) -> Result<Vec<u8>, String> {
    let found = match no_links::find(real) {
        Ok(found) => found,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err.to_string()),
    };
    let (file, meta) = found.ok_or("a link or a file is where a folder should be")?;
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
