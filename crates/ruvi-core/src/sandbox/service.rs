//! The sandbox of a plugin's service (decision 0069): one for each plugin and
//! project.
//!
//! A service gets less of the plugin's data than the plugin, and more of the
//! user's files only through its grants:
//!
//! - It changes its project's folder in the plugin's data directory and the
//!   one all the plugin's services share ([`ServiceFolders`]), never the
//!   folder of another project.
//! - It reads and runs what Ruvi installed for it, and reads the plugin's
//!   table of `config.toml` from a file that holds nothing else.
//! - The project, its Git data and other programs follow the same rules as
//!   for a plugin ([`PluginSandbox`](super::PluginSandbox)).

use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use sha2::{Digest as _, Sha256};
use thiserror::Error;

use super::folders::make_folders;
use super::git::GitDirs;
use super::own_files::OwnFiles;
use super::places::{ProjectRoot, Refused};
use super::policy::Rules;
use super::{GIT_DIR, PRIVATE_TMP_DIR, SandboxPolicy};
use crate::plugin_api::Capability;
use crate::project::{holds_home, repository_root};

/// Folder of the plugin's data directory with one folder for each project.
const PROJECTS_DIR: &str = "projects";
/// Folder of the plugin's data directory that all its services change.
const SHARED_DIR: &str = "shared";
/// Bytes of a project's hash that name its folder, in hex. Short, because the
/// path of its socket has it too.
const KEY_BYTES: usize = 10;
/// Longest path of a Unix socket: Linux has 108 bytes for it, with the zero at
/// the end.
const MAX_SOCKET_PATH: usize = 107;

/// Names of the sockets, and the end of the name of the service's folder.
const CLIENT_SOCKET: &str = "client.sock";
const INSIDE_SOCKET: &str = "ruvi.sock";
const INSIDE_SUFFIX: &str = "inside";

/// The path of a service's socket is longer than the system allows.
#[derive(Debug, Error, PartialEq, Eq)]
#[error(
    "{} is too long for a socket, which can have {MAX_SOCKET_PATH} bytes. Set XDG_RUNTIME_DIR to a shorter folder",
    .0.display()
)]
pub struct SocketTooLong(PathBuf);

/// Where Ruvi listens for one service. Each socket has a folder of its own,
/// because a sandbox gets the folder: a socket that is made again later is
/// there too, and the other side's is not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceSockets {
    /// For the plugin, in the windows of the project.
    pub client: PathBuf,
    /// For the service itself.
    pub inside: PathBuf,
}

/// The two folders a service may change, both in the plugin's data directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceFolders {
    data_dir: PathBuf,
    key: String,
    own: PathBuf,
    shared: PathBuf,
}

impl ServiceFolders {
    /// The folders of the service for `project`, which [`service_project`]
    /// gave. Two paths to one folder give the same ones.
    #[must_use]
    pub fn new(data_dir: &Path, project: &ProjectRoot) -> Self {
        let hash = Sha256::digest(project.real().as_os_str().as_encoded_bytes());
        let mut key = String::new();
        for byte in hash.iter().take(KEY_BYTES) {
            // Writing to a string can't fail.
            let _ = write!(key, "{byte:02x}");
        }
        Self {
            own: data_dir.join(PROJECTS_DIR).join(&key),
            shared: data_dir.join(SHARED_DIR),
            data_dir: data_dir.to_path_buf(),
            key,
        }
    }

    /// The folders of the service for the folder `opened` in Ruvi. It makes
    /// nothing, so a window can ask where the service's socket will be.
    #[must_use]
    pub fn of(data_dir: &Path, opened: &ProjectRoot, home: &Path) -> Self {
        Self::new(data_dir, &service_project(opened, home).0)
    }

    /// Names the project among those of the plugin.
    #[must_use]
    pub fn key(&self) -> &str {
        &self.key
    }

    /// The folder of this project's service.
    #[must_use]
    pub fn own(&self) -> &Path {
        &self.own
    }

    /// The folder all the plugin's services share.
    #[must_use]
    pub fn shared(&self) -> &Path {
        &self.shared
    }

    /// The service's `TMPDIR`.
    #[must_use]
    pub fn tmp(&self) -> PathBuf {
        self.own.join(PRIVATE_TMP_DIR)
    }

    /// Where Ruvi listens for the service of `plugin`, in `runtime_dir`, which
    /// no sandbox can change. In a folder of the service, the service could
    /// put its own socket there and skip Ruvi's check of who connects.
    ///
    /// # Errors
    /// [`SocketTooLong`] when the system can't have a socket there.
    pub fn sockets(
        &self,
        runtime_dir: &Path,
        plugin: &str,
    ) -> Result<ServiceSockets, SocketTooLong> {
        let dir = runtime_dir.join(&self.key);
        let sockets = ServiceSockets {
            client: dir.join(plugin).join(CLIENT_SOCKET),
            // No plugin has a dot in its name.
            inside: dir
                .join(format!("{plugin}.{INSIDE_SUFFIX}"))
                .join(INSIDE_SOCKET),
        };
        for path in [&sockets.client, &sockets.inside] {
            if path.as_os_str().len() > MAX_SOCKET_PATH {
                return Err(SocketTooLong(path.clone()));
            }
        }
        Ok(sockets)
    }

    /// The key of the project whose folder has `real` in it. `None` for that
    /// folder itself and everything around it.
    #[must_use]
    pub fn key_around(data_dir: &Path, real: &Path) -> Option<OsString> {
        let projects = ProjectRoot::new(data_dir).real().join(PROJECTS_DIR);
        let mut below = real.strip_prefix(projects).ok()?.components();
        let key = below.next()?.as_os_str().to_owned();
        below.next().map(|_| key)
    }

    /// Makes the folders that aren't there yet. The plugin can write around
    /// them, so no link is followed.
    ///
    /// # Errors
    /// [`Refused`] when one can't be made or is a link.
    pub fn create(&self) -> Result<(), Refused> {
        let own = [PROJECTS_DIR, &self.key, PRIVATE_TMP_DIR].map(OsStr::new);
        make_folders(&self.data_dir, &own)?;
        make_folders(&self.data_dir, &[OsStr::new(SHARED_DIR)])
    }
}

/// The project that a service works on when `opened` is open in Ruvi, and its
/// Git repository. All later steps use this answer: a plugin can change what
/// the project's `.git` leads to at any time.
///
/// It is the repository around `opened`, so that all the windows in one
/// repository share a service. It is `opened` itself, without Git, when that
/// repository is or holds the home folder, belongs to another user or isn't a
/// real one: a stray `.git` must not open the folder around it. No link is
/// followed.
#[must_use]
pub fn service_project(opened: &ProjectRoot, home: &Path) -> (ProjectRoot, Option<GitDirs>) {
    let folder = opened.real();
    let around = repository_root(folder)
        .filter(|root| !holds_home(root, home) && is_users_own(&root.join(GIT_DIR)))
        .map(|root| opened.around(&root));
    let git = around.as_ref().and_then(GitDirs::find);
    match (around, git.filter(|git| is_users_own(&git.common))) {
        (Some(root), Some(git)) => (root, Some(git)),
        _ => (opened.around(folder), None),
    }
}

/// Whether `path` belongs to the user who runs Ruvi. In a folder that all can
/// write to, such as `/tmp`, another user could put a repository.
#[cfg(unix)]
fn is_users_own(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    let user = rustix::process::geteuid().as_raw();
    path.symlink_metadata().is_ok_and(|meta| meta.uid() == user)
}

/// Systems without the plugin sandbox, where no service runs.
#[cfg(not(unix))]
fn is_users_own(_path: &Path) -> bool {
    true
}

/// Everything the policy of a service is built from.
#[derive(Clone, Copy, Debug)]
pub struct ServiceSandbox<'a> {
    /// The service's program. Its folder is read and run too.
    pub program: &'a Path,
    /// Other folders Ruvi installed for the plugin: read and run.
    pub installed: &'a [PathBuf],
    /// The files Ruvi wrote for it to read, such as the one with the plugin's
    /// table of `config.toml`.
    pub files: &'a [&'a Path],
    /// The folders it may change, already made.
    pub folders: &'a ServiceFolders,
    /// The project ([`service_project`]), readable with `project-read`,
    /// writable with `project-write`.
    pub root: &'a ProjectRoot,
    /// Its repository, which [`service_project`] gave too.
    pub git: Option<&'a GitDirs>,
    /// What it was granted.
    pub granted: &'a [Capability],
    /// Ruvi's own files, which it may not change.
    pub own_files: &'a OwnFiles,
    /// `$PATH`, for `exec` and for `#!/usr/bin/env` scripts.
    pub path_var: Option<&'a OsStr>,
    /// `$HOME`, for the toolchain directories of `exec`.
    pub home: Option<&'a Path>,
}

impl ServiceSandbox<'_> {
    /// The policy. Only
    /// [`service_command_line`](super::SandboxLauncher::service_command_line)
    /// runs a program under it.
    ///
    /// # Errors
    /// [`Refused`] when a path it may change goes through a link, or holds
    /// Ruvi's own files.
    pub fn policy(&self) -> Result<SandboxPolicy, Refused> {
        let installed: Vec<&Path> = self
            .program
            .parent()
            .into_iter()
            .chain(self.installed.iter().map(PathBuf::as_path))
            .collect();
        let mut policy = Rules {
            installed: &installed,
            read: self.files,
            writable: &[self.folders.own(), self.folders.shared()],
            own: self.folders.own(),
            data_dir: &self.folders.data_dir,
            root: Some(self.root),
            git: self.git.cloned(),
            reads_git: true,
            granted: self.granted,
            own_files: self.own_files,
            program: self.program,
            path_var: self.path_var,
            home: self.home,
        }
        .policy()?;
        policy.service = true;
        if self.granted.contains(&Capability::Exec) {
            // Its copies of the project are there, and they are built and
            // tested. Leaving `shared` out stops accidents, not a service
            // that wants to run what is there: it can copy it.
            policy.execute.push(self.folders.own().to_path_buf());
        }
        Ok(policy)
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "../sandbox_service_tests.rs"]
mod tests;
