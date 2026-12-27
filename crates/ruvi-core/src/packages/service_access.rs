//! What a plugin's service may do in one project (decision 0069): from the
//! plugin's table in `config.toml`, what its manifest asks for and the folder
//! that is open, to the policy of its sandbox.
//!
//! [`ServiceAccess::resolve`] only reads, takes no lock and keeps no state, so
//! it can run on a thread that is given up when a project's disk hangs.
//! [`ServiceAccess::prepare`] makes what the sandbox needs to exist.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use thiserror::Error;

use super::PackageError;
use super::plugins::{PluginSpec, ResolvedPluginSpec};
use super::programs::programs_root;
use super::services::service_dir;
use super::sidecars::sidecars_root;
use crate::plugin_api::{Capability, Grants};
use crate::project::holds_home;
use crate::sandbox::{
    GitDirs, OwnFiles, ProjectRoot, Refused, SandboxPolicy, ServiceFolders, ServiceSandbox,
    service_project,
};
use crate::site::{Site, granted_sites};

/// Variable with the folder of this project's service.
const DATA_VAR: &str = "RUVI_SERVICE_DATA";
/// Variable with the folder all the plugin's services share.
const SHARED_VAR: &str = "RUVI_SERVICE_SHARED";
/// Variable with the file that has the plugin's table of `config.toml`.
const CONFIG_VAR: &str = "RUVI_SERVICE_CONFIG";
/// Variable with the project's folder.
const PROJECT_VAR: &str = "RUVI_SERVICE_PROJECT";
/// Variable with the folder for temporary files.
const TMP_VAR: &str = "TMPDIR";
/// Key of `config.toml` with the tables of the plugins.
const PLUGIN_KEY: &str = "plugin";
/// Field of [`PluginSpec`] with what the service gets.
const SERVICE_KEY: &str = "service";
/// Field of [`PluginSpec`] that is the name of its table.
const NAME_KEY: &str = "name";

/// Folders where programs put their sockets. The sandbox can't keep a service
/// from connecting to a socket in its project.
const SOCKET_DIRS: [&str; 4] = ["/tmp", "/var/tmp", "/dev/shm", "/run"];

/// Why a service doesn't start in a project.
#[derive(Debug, Error)]
pub enum ServiceRefused {
    /// The user turned the service on nowhere, or not in this project.
    #[error("your config.toml doesn't let its service run here. To let it, write {0}")]
    Off(String),
    /// It needs what it isn't given.
    #[error(
        "its service needs {words}, which your config.toml doesn't give it. To give it, write {line}"
    )]
    Missing {
        /// The capabilities.
        words: String,
        /// The line to write, and where.
        line: String,
    },
    /// A folder it would reach is given less than its project.
    #[error(
        "its service for {} also reaches {}, where config.toml doesn't give it `{word}`. \
         Allow it there too",
        .project.display(), .folder.display()
    )]
    FolderGivesLess {
        /// The project.
        project: PathBuf,
        /// The open folder, one inside the project or its Git data.
        folder: PathBuf,
        /// The section, capability, site or variable.
        word: String,
    },
    /// The folder is or holds the home folder.
    #[error("{} is or holds your home folder, which is never a project", .0.display())]
    Home(PathBuf),
    /// Without a home folder nobody can tell whether a project holds it.
    #[error("$HOME isn't set, and without it Ruvi can't keep a service out of your home folder")]
    NoHome,
    /// The folder holds files that Ruvi keeps from services, or is in a folder
    /// of them.
    #[error("{} holds or is in Ruvi's own folders or files", .0.display())]
    OwnFolder(PathBuf),
    /// The folder holds what programs outside the sandbox left for others.
    #[error("{} has the temporary files and sockets of other programs, so no service runs on it", .0.display())]
    Shared(PathBuf),
    /// A plugin's link chose the project.
    #[error("a link in a plugin's folder leads to {}", .0.display())]
    PluginLink(PathBuf),
    /// Ruvi doesn't know the way to the project.
    #[error("too many links lead to {}. Open it from its real folder", .0.display())]
    LongWay(PathBuf),
    /// A folder it would use is not what it seems.
    #[error(transparent)]
    Folder(#[from] Refused),
    /// The plugin's table is not valid.
    #[error(transparent)]
    Table(#[from] PackageError),
    /// The plugin's table could not be written for the service.
    #[error("cannot write {}: {reason}", .path.display())]
    Config {
        /// The file.
        path: PathBuf,
        /// What went wrong.
        reason: String,
    },
}

/// Everything a service's access is resolved from. Nothing in it comes from a
/// message: `spec` is read from the user's `config.toml`, and `requested` and
/// `sites` from the manifest that is installed.
#[derive(Clone, Copy, Debug)]
pub struct ServiceRequest<'a> {
    /// The plugin's `[plugin.<name>]` table.
    pub spec: &'a PluginSpec,
    /// The folder open in Ruvi.
    pub opened: &'a ProjectRoot,
    /// The service's program ([`installed`](super::services::installed)).
    pub program: &'a Path,
    /// What the service needs
    /// ([`ServiceDecl::request`](super::services::ServiceDecl::request)).
    pub requested: &'a [Capability],
    /// The sites the manifest lists.
    pub sites: &'a [Site],
    /// The key of the plugin's config with its sidecars, whose own `sites`
    /// count for the service
    /// ([`SidecarsDecl::config`](super::plugin_manifest::SidecarsDecl::config)).
    pub sidecars: Option<&'a str>,
    /// Where plugins are installed.
    pub plugins_dir: &'a Path,
    /// The plugin's data directory, which exists.
    pub data_dir: &'a Path,
    /// Ruvi's own files and folders that it may not even read, besides those
    /// next to `plugins_dir`: `config.toml`, the logs and the folder with
    /// Ruvi's sockets.
    pub private: &'a [&'a Path],
    /// Ruvi's own files, which it may not change.
    pub own_files: &'a OwnFiles,
    /// `$PATH`, for `exec` and for `#!/usr/bin/env` scripts.
    pub path_var: Option<&'a OsStr>,
    /// `$HOME`.
    pub home: Option<&'a Path>,
}

/// What one service may do in one project.
#[derive(Clone, Debug, PartialEq)]
pub struct ServiceAccess {
    /// The project it works on ([`service_project`]).
    pub project: ProjectRoot,
    /// The project's Git repository, checked like the project.
    pub git: Option<GitDirs>,
    /// The folders it may change.
    pub folders: ServiceFolders,
    /// All that it asks for, which the user allowed.
    pub granted: Vec<Capability>,
    /// The sites it may reach: the plugin's, and those listed for its
    /// sidecars. The policy opens none: a site filter does.
    pub sites: BTreeSet<Site>,
    /// Whether it may have a port for the browser's answer of a sign-in. It
    /// takes a site to sign in at, and a plugin that may send the user there.
    pub sign_in: bool,
    /// Names of the variables it gets besides the ones every plugin gets.
    pub env: Vec<String>,
    /// The file with its table, where no plugin and no service can write.
    pub config_file: PathBuf,
    /// The text of that file: a `config.toml` with the plugin's table alone,
    /// as it counts in this project.
    pub config: String,
}

impl ServiceAccess {
    /// What `request` gives.
    ///
    /// # Errors
    /// [`ServiceRefused`] when no service may run there.
    pub fn resolve(request: &ServiceRequest) -> Result<Self, ServiceRefused> {
        let ServiceRequest { spec, opened, .. } = *request;
        spec.validate()?;
        let home = request
            .home
            .filter(|home| home.is_absolute() && home.is_dir());
        let home = home.ok_or(ServiceRefused::NoHome)?;
        // From here on `opened` is only its real path, so that a link put in
        // its place since then chooses nothing.
        opened.check()?;
        let (project, git) = service_project(opened, home);
        check_project(request, &project, git.as_ref(), home)?;

        let resolved = spec.resolved_for_project(&project);
        let granted = grant(request, &project, &resolved)?;
        let sites = service_sites(request, &project, &resolved)?;
        let access = Self {
            folders: ServiceFolders::new(request.data_dir, &project),
            granted,
            sign_in: !sites.is_empty() && resolved.allow.contains(&Capability::OpenLinks),
            sites,
            env: resolved.env.clone(),
            config_file: PathBuf::new(),
            config: table_text(spec, resolved)?,
            project,
            git,
        };
        access.check_folders(request, opened)?;
        let given = access.folders_given(spec, opened);
        let links = |given: &ResolvedPluginSpec| given.allow.contains(&Capability::OpenLinks);
        let file = format!("{}.toml", access.folders.key());
        Ok(Self {
            sign_in: access.sign_in && given.iter().all(|(_, given)| links(given)),
            config_file: service_dir(request.plugins_dir, &spec.name).join(file),
            ..access
        })
    }

    /// Checks that every folder it reaches is given all that it has. Otherwise
    /// it would open what the user closed.
    fn check_folders(
        &self,
        request: &ServiceRequest,
        opened: &ProjectRoot,
    ) -> Result<(), ServiceRefused> {
        for (folder, given) in self.folders_given(request.spec, opened) {
            let sites = service_sites(request, &folder, &given)?;
            if let Some(word) = self.not_in(&given, &sites) {
                return Err(ServiceRefused::FolderGivesLess {
                    project: self.project.path().to_path_buf(),
                    folder: folder.path().to_path_buf(),
                    word,
                });
            }
        }
        Ok(())
    }

    /// The folders it reaches and what `spec` gives there: the one in the
    /// window, those inside the project with an entry of their own, and the
    /// repository of a linked worktree.
    fn folders_given(
        &self,
        spec: &PluginSpec,
        opened: &ProjectRoot,
    ) -> Vec<(ProjectRoot, ResolvedPluginSpec)> {
        let git = self.git.as_ref();
        let common = git.map(|git| ProjectRoot::new(&git.common));
        let folders = std::iter::once(opened.clone()).chain(common);
        let given = folders.map(|folder| {
            let given = spec.resolved_for_project(&folder);
            (folder, given)
        });
        let mut roots = vec![self.project.real()];
        // Its Git data has what is in every folder of the repository.
        roots.extend(git.map(GitDirs::repository));
        let inside = roots.iter().flat_map(|root| spec.resolved_inside(root));
        given.chain(inside).collect()
    }

    /// Which of its sites `request`, with a newer `spec`, still gives in every
    /// folder it reaches. None when the user turned the service off or a list
    /// is wrong.
    #[must_use]
    pub fn sites_left(&self, request: &ServiceRequest) -> BTreeSet<Site> {
        let project = &self.project;
        let own = (project.clone(), request.spec.resolved_for_project(project));
        let mut left = self.sites.clone();
        for (folder, given) in self
            .folders_given(request.spec, request.opened)
            .into_iter()
            .chain([own])
        {
            let sites = service_sites(request, &folder, &given).unwrap_or_default();
            left.retain(|site| given.service.is_some() && sites.contains(site));
        }
        left
    }

    /// The first of what it has that `given`, with its `sites`, doesn't give.
    fn not_in(&self, given: &ResolvedPluginSpec, sites: &BTreeSet<Site>) -> Option<String> {
        let Some(service) = &given.service else {
            return Some(SERVICE_KEY.to_owned());
        };
        let capability = self.granted.iter().find(|c| !service.allow.contains(c));
        let site = || self.sites.difference(sites).next();
        let var = || self.env.iter().find(|name| !given.env.contains(name));
        capability
            .map(ToString::to_string)
            .or_else(|| site().map(ToString::to_string))
            .or_else(|| var().cloned())
    }

    /// Makes the service's folders and its file with the plugin's table, and
    /// gives the policy of its sandbox. `request` is the one it was resolved
    /// from.
    ///
    /// # Errors
    /// [`ServiceRefused`] when one can't be made or is not what it seems.
    pub fn prepare(&self, request: &ServiceRequest) -> Result<SandboxPolicy, ServiceRefused> {
        self.folders.create()?;
        write_config(&self.config_file, &self.config).map_err(|err| ServiceRefused::Config {
            path: self.config_file.clone(),
            reason: err.to_string(),
        })?;
        self.project.check()?;
        let installed = [
            sidecars_root(request.plugins_dir),
            programs_root(request.plugins_dir),
        ]
        .map(|root| root.join(&request.spec.name));
        let mut policy = ServiceSandbox {
            program: request.program,
            installed: &installed,
            config_file: &self.config_file,
            folders: &self.folders,
            root: &self.project,
            git: self.git.as_ref(),
            granted: &self.granted,
            own_files: request.own_files,
            path_var: request.path_var,
            home: request.home,
        }
        .policy()?;
        policy.plugin = Some(request.spec.name.clone());
        Ok(policy)
    }

    /// The variables that tell the service where its folders are.
    #[must_use]
    pub fn vars(&self) -> [(&'static str, PathBuf); 5] {
        [
            (DATA_VAR, self.folders.own().to_path_buf()),
            (SHARED_VAR, self.folders.shared().to_path_buf()),
            (CONFIG_VAR, self.config_file.clone()),
            (PROJECT_VAR, self.project.path().to_path_buf()),
            (TMP_VAR, self.folders.tmp()),
        ]
    }
}

/// The sites that a service reaches in `folder`, where the user gives the
/// plugin what is `resolved`.
fn service_sites(
    request: &ServiceRequest,
    folder: &ProjectRoot,
    resolved: &ResolvedPluginSpec,
) -> Result<BTreeSet<Site>, PackageError> {
    let mut sites = granted_sites(request.sites, &resolved.sites);
    if let Some(key) = request.sidecars {
        sites.extend(request.spec.sidecar_sites(key, folder)?);
    }
    Ok(sites)
}

/// What the user gives the service in `project`, when that is all it needs.
/// Nobody looks at a service, so one that lacks something would only fail
/// later, and say less.
fn grant(
    request: &ServiceRequest,
    project: &ProjectRoot,
    resolved: &ResolvedPluginSpec,
) -> Result<Vec<Capability>, ServiceRefused> {
    let table = request.spec.service_table(project, request.requested);
    let Some(service) = &resolved.service else {
        return Err(ServiceRefused::Off(table.line(request.requested)));
    };
    let grants = Grants::resolve(request.requested, &service.allow);
    if grants.missing.is_empty() {
        return Ok(grants.granted.into_iter().collect());
    }
    let words: Vec<_> = grants.missing.iter().map(|c| format!("`{c}`")).collect();
    let all: Vec<_> = service
        .allow
        .iter()
        .chain(&grants.missing)
        .copied()
        .collect();
    Err(ServiceRefused::Missing {
        words: words.join(", "),
        line: table.line(&all),
    })
}

/// Refuses the folders where the grants on a project would open more than a
/// project: the home folder, and what Ruvi keeps from plugins and services.
/// `git` is part of the project, and for a linked worktree it is elsewhere.
fn check_project(
    request: &ServiceRequest,
    project: &ProjectRoot,
    git: Option<&GitDirs>,
    home: &Path,
) -> Result<(), ServiceRefused> {
    if !request.opened.way_is_known() {
        return Err(ServiceRefused::LongWay(project.path().to_path_buf()));
    }
    // The plugin can put a link there, whatever it leads to.
    let plugin_data = request.data_dir.parent().unwrap_or(request.data_dir);
    if request.opened.chosen_by_plugin() || request.opened.linked_in(plugin_data) {
        return Err(ServiceRefused::PluginLink(project.path().to_path_buf()));
    }
    // The one thing to open in the plugin's data is what a service made, such
    // as a worktree, and only with a repository of the same service.
    let key = ServiceFolders::key_around(request.data_dir, project.real());
    check_folder(request, project.real(), key.is_some(), home)?;
    let Some(repository) = git.map(GitDirs::repository) else {
        return Ok(());
    };
    let its_key = ServiceFolders::key_around(request.data_dir, repository);
    check_folder(
        request,
        repository,
        its_key.is_some() && its_key == key,
        home,
    )
}

/// Checks the real folder `folder`. `made_by_service` says that it may be in
/// Ruvi's data directory.
fn check_folder(
    request: &ServiceRequest,
    folder: &Path,
    made_by_service: bool,
    home: &Path,
) -> Result<(), ServiceRefused> {
    if holds_home(folder, home) {
        return Err(ServiceRefused::Home(folder.to_path_buf()));
    }
    let sockets = SOCKET_DIRS.map(PathBuf::from);
    let mut sockets = sockets.into_iter().chain([std::env::temp_dir()]);
    if sockets.any(|dir| ProjectRoot::new(&dir).real().starts_with(folder)) {
        return Err(ServiceRefused::Shared(folder.to_path_buf()));
    }
    let in_or_holds = |own: &Path| {
        let own = ProjectRoot::new(own);
        // A link in the folder is as good as the file: a new one replaces it.
        let holds = own.real().starts_with(folder) || own.linked_in(folder);
        holds || folder.starts_with(own.real())
    };
    // Ruvi's data directory, with all plugins and their data.
    let data = request.plugins_dir.parent().unwrap_or(request.plugins_dir);
    let plugin_data = request.data_dir.parent().unwrap_or(request.data_dir);
    let data = [data, plugin_data].into_iter().filter(|_| !made_by_service);
    if data.chain(request.private.iter().copied()).any(in_or_holds) {
        return Err(ServiceRefused::OwnFolder(folder.to_path_buf()));
    }
    Ok(())
}

/// A `config.toml` with only the table of `spec`, with the values of
/// `resolved` and without the paths of other projects.
fn table_text(spec: &PluginSpec, resolved: ResolvedPluginSpec) -> Result<String, ServiceRefused> {
    let bad = |message: String| PackageError::Plugin {
        name: spec.name.clone(),
        message,
    };
    let ResolvedPluginSpec {
        allow,
        sites,
        service,
        env,
        config,
    } = resolved;
    let table = PluginSpec {
        allow,
        sites,
        service,
        env,
        config,
        projects: Vec::new(),
        ..spec.clone()
    };
    let mut table = toml::Table::try_from(table).map_err(|err| bad(err.to_string()))?;
    table.remove(NAME_KEY);
    let mut plugins = toml::Table::new();
    plugins.insert(spec.name.clone(), table.into());
    let mut file = toml::Table::new();
    file.insert(PLUGIN_KEY.to_owned(), plugins.into());
    Ok(toml::to_string(&file).map_err(|err| bad(err.to_string()))?)
}

/// Replaces the file at once, readable by the user alone. A service that runs
/// keeps the file it started with.
fn write_config(path: &Path, text: &str) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or(path);
    let mut make = std::fs::DirBuilder::new();
    make.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
    make.create(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(text.as_bytes())?;
    file.persist(path)?;
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
#[path = "service_access_tests.rs"]
mod tests;
