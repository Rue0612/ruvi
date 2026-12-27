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
    OwnFiles, ProjectRoot, Refused, SandboxPolicy, ServiceFolders, ServiceSandbox,
    prepare_git_write, service_project,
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
    /// The open folder is given less than its repository.
    #[error(
        "its service works on all of {} with `{word}`, which config.toml doesn't give it in {}. \
         Allow it there too, or open the repository's own folder",
        .project.display(), .opened.display()
    )]
    OpenedGivesLess {
        /// The repository.
        project: PathBuf,
        /// The folder that is open.
        opened: PathBuf,
        /// The section, capability, site or variable.
        word: String,
    },
    /// The folder is or holds the home folder.
    #[error("{} is or holds your home folder, which is never a project", .0.display())]
    Home(PathBuf),
    /// The folder holds, or is, a folder that keeps plugins apart.
    #[error("{} holds or is one of Ruvi's own folders", .0.display())]
    OwnFolder(PathBuf),
    /// A plugin's link chose the project.
    #[error("a link in a plugin's folder leads to {}", .0.display())]
    PluginLink(PathBuf),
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
    /// Where plugins are installed.
    pub plugins_dir: &'a Path,
    /// The plugin's data directory, which exists.
    pub data_dir: &'a Path,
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
    /// The folders it may change.
    pub folders: ServiceFolders,
    /// All that it asks for, which the user allowed.
    pub granted: Vec<Capability>,
    /// The sites it may reach. The policy opens none: a site filter does.
    pub sites: BTreeSet<Site>,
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
        let project = ProjectRoot::new(&service_project(opened.real(), request.home));
        check_project(request, &project)?;

        let resolved = spec.resolved_for_project(&project);
        let granted = grant(request, &project, &resolved)?;
        let access = Self {
            folders: ServiceFolders::new(request.data_dir, project.path()),
            granted,
            sites: granted_sites(request.sites, &resolved.sites),
            env: resolved.env.clone(),
            config_file: PathBuf::new(),
            config: table_text(spec, resolved)?,
            project,
        };
        access.check_opened(&spec.resolved_for_project(opened), opened)?;
        let file = format!("{}.toml", access.folders.key());
        Ok(Self {
            config_file: service_dir(request.plugins_dir, &spec.name).join(file),
            ..access
        })
    }

    /// Checks that the folder in the window is given all that the service has.
    /// Otherwise that window would reach, through the service, what the user
    /// kept from it.
    fn check_opened(
        &self,
        given: &ResolvedPluginSpec,
        opened: &ProjectRoot,
    ) -> Result<(), ServiceRefused> {
        let word = match &given.service {
            None => Some(SERVICE_KEY.to_owned()),
            Some(service) => {
                let mut granted = self.granted.iter();
                let missing = granted.find(|cap| !service.allow.contains(cap));
                missing.map(ToString::to_string)
            }
        };
        let site = || self.sites.iter().find(|site| !given.sites.contains(site));
        let var = || self.env.iter().find(|name| !given.env.contains(name));
        let word = word
            .or_else(|| site().map(ToString::to_string))
            .or_else(|| var().cloned());
        word.map_or(Ok(()), |word| {
            Err(ServiceRefused::OpenedGivesLess {
                project: self.project.path().to_path_buf(),
                opened: opened.path().to_path_buf(),
                word,
            })
        })
    }

    /// Makes the service's folders, its file with the plugin's table and, for
    /// `git-write`, the repository's `worktrees`, and gives the policy of its
    /// sandbox. `request` is the one it was resolved from.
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
        if self.granted.contains(&Capability::GitWrite)
            && let Err(err) = prepare_git_write(&self.project)
        {
            // It still starts; only `git worktree add` will fail.
            tracing::warn!(target: "ruvi::plugin", "{}: git-write: {err}", request.spec.name);
        }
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

/// What the user gives the service in `project`, when that is all it needs.
/// Nobody looks at a service, so one that lacks something would only fail
/// later, and say less.
fn grant(
    request: &ServiceRequest,
    project: &ProjectRoot,
    resolved: &ResolvedPluginSpec,
) -> Result<Vec<Capability>, ServiceRefused> {
    let table = request.spec.service_table(project);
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
/// project: the home folder, and those that keep plugins and services apart.
fn check_project(request: &ServiceRequest, project: &ProjectRoot) -> Result<(), ServiceRefused> {
    let path = || project.path().to_path_buf();
    if request
        .home
        .is_some_and(|home| holds_home(project.real(), home))
    {
        return Err(ServiceRefused::Home(path()));
    }
    let data_dir = ProjectRoot::new(request.data_dir);
    let holds_data = data_dir.real().starts_with(project.real());
    let plugins = ProjectRoot::new(request.plugins_dir);
    if holds_data || plugins.real().starts_with(project.real()) {
        return Err(ServiceRefused::OwnFolder(path()));
    }
    let plugin_data = request.data_dir.parent().unwrap_or(request.data_dir);
    if request.opened.leaves(plugin_data) {
        return Err(ServiceRefused::PluginLink(path()));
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
