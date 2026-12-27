//! A plugin's service: a program of its own that goes on after Ruvi closes, in
//! a sandbox of its own (`:help plugin-service`).
//!
//! `ruvi-plugin.toml` declares at most one, with its files ([`ServiceDecl`]).
//! They are downloaded with the plugin, from the same release and with the
//! same SHA-256 check and lock, to
//! `<data>/plugin-services/<plugin>/<version>/`. No sandboxed plugin can write
//! there. A version may still be running when another is installed, so its
//! files are never replaced: each version has its own directory, and
//! [`Manager::prune_services`](super::manager::Manager::prune_services)
//! deletes the old ones.
//!
//! Nothing here runs a service. [`installed`] says what to run.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::plugin_manifest::{PluginManifestFile, Release, check_assets, valid_file_name};
use super::plugins::release::has_symlink_parent;
use super::plugins::{InstalledBinary, PluginManifest, SOURCE_DIR, read_manifest, valid_name};
use super::{PackageError, store};
use crate::plugin_api::Capability;

#[path = "services_install.rs"]
mod install;
#[cfg(test)]
use install::restore_from;
pub(super) use install::{install, restore};

/// Directory, next to the plugins directory, that holds every service.
pub const SERVICES_DIR: &str = "plugin-services";
/// What a service can ask for and be allowed. The other capabilities are calls
/// to Ruvi, which only the plugin makes.
pub const SERVICE_CAPABILITIES: [Capability; 5] = [
    Capability::ProjectRead,
    Capability::ProjectWrite,
    Capability::GitWrite,
    Capability::Exec,
    Capability::ListenLocal,
];
/// Most files one service may have.
pub const MAX_SERVICE_FILES: usize = 16;

/// `[service]` of `ruvi-plugin.toml`.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ServiceDecl {
    /// Program and arguments that start it. The program is one of `files`.
    pub command: Vec<String>,
    /// Program and arguments that end it. The program is one of `files`.
    pub stop: Vec<String>,
    /// File name of its Unix socket.
    pub socket: String,
    /// What it needs, among [`SERVICE_CAPABILITIES`]. Without all of them in
    /// the user's `[plugin.<name>.service]` section it doesn't start.
    #[serde(default)]
    pub request: Vec<Capability>,
    /// Its executables by file name, each with its release asset per
    /// platform, like [`Release::assets`].
    pub files: BTreeMap<String, BTreeMap<String, String>>,
}

impl ServiceDecl {
    /// Checks every field.
    pub(super) fn check(&self) -> Result<(), String> {
        check_capabilities(&self.request).map_err(|e| format!("service.request: {e}"))?;
        if self.files.len() > MAX_SERVICE_FILES {
            return Err(format!(
                "service.files can have at most {MAX_SERVICE_FILES} files"
            ));
        }
        for (file, assets) in &self.files {
            if !valid_file_name(file) {
                return Err(format!("service.files: `{file}` is not a file name"));
            }
            let field = format!("service.files.{file}");
            check_assets(&as_release(assets), &field)?;
        }
        for (field, argv) in [("command", &self.command), ("stop", &self.stop)] {
            let program = argv.first().map_or("", String::as_str);
            if !self.files.contains_key(program) {
                return Err(format!(
                    "service.{field} must start with one of service.files, not `{program}`"
                ));
            }
            if argv.iter().any(|arg| arg.contains('\0')) {
                return Err(format!("service.{field} must not contain NUL bytes"));
            }
        }
        if !valid_file_name(&self.socket) {
            return Err(format!(
                "service.socket `{}` is not a file name",
                self.socket
            ));
        }
        Ok(())
    }
}

/// Checks that a service can have every one of `list`.
pub(super) fn check_capabilities(list: &[Capability]) -> Result<(), String> {
    let Some(wrong) = list.iter().find(|cap| !SERVICE_CAPABILITIES.contains(cap)) else {
        return Ok(());
    };
    let known: Vec<_> = SERVICE_CAPABILITIES
        .iter()
        .map(|c| format!("`{c}`"))
        .collect();
    Err(format!(
        "a service can't have `{wrong}`, only {}",
        known.join(", ")
    ))
}

fn as_release(assets: &BTreeMap<String, String>) -> Release {
    Release {
        assets: assets.clone(),
    }
}

/// What `installed.toml` records about a plugin's downloaded service.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct InstalledService {
    /// Name of the version's directory: the release and its commit, because
    /// a tag can move and then the same number has other files.
    pub version: String,
    /// Tag of the release its files come from.
    pub tag: String,
    /// Its files, each with the asset it came from.
    pub files: BTreeMap<String, InstalledBinary>,
}

/// An installed service, with everything needed to run it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Service {
    /// Names exactly the files it would run: [`InstalledService::version`],
    /// or the commit of a `rev` pin. To compare, not to show.
    pub version: String,
    /// Repository the plugin was installed from.
    pub url: String,
    /// Starts it.
    pub command: ServiceCommand,
    /// Ends it.
    pub stop: ServiceCommand,
    /// File name of its socket.
    pub socket: String,
    /// What it needs ([`ServiceDecl::request`]).
    pub request: Vec<Capability>,
}

/// A program of a service and its arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceCommand {
    /// The program's path.
    pub program: PathBuf,
    /// Its arguments.
    pub args: Vec<String>,
}

/// The directory with every service, next to `plugins_dir`: [`SERVICES_DIR`]
/// (`~/.local/share/ruvi/plugin-services`). A plugin's name has no dot, so a
/// file with one here is never a plugin's directory.
#[must_use]
pub fn services_root(plugins_dir: &Path) -> PathBuf {
    plugins_dir.with_file_name(SERVICES_DIR)
}

/// The directory of `plugin`'s service: one directory per version. Files in
/// it are left alone, until the plugin is removed.
#[must_use]
pub fn service_dir(plugins_dir: &Path, plugin: &str) -> PathBuf {
    services_root(plugins_dir).join(plugin)
}

/// The installed service of `plugin`, or `None` when it declares none. It
/// checks that the files are there, not their content.
///
/// # Errors
/// A plugin that isn't installed, an invalid manifest, or a file that is
/// missing or is a link.
pub fn installed(plugins_dir: &Path, plugin: &str) -> Result<Option<Service>, PackageError> {
    let record = read_manifest(plugins_dir, plugin)
        .ok_or_else(|| PackageError::NotInstalled(plugin.to_owned()))?;
    let package = plugins_dir.join(plugin);
    let source = package.join(SOURCE_DIR);
    let file = PluginManifestFile::load(&source, plugin)?;
    let Some(decl) = file.service else {
        return Ok(None);
    };
    let bad = |message: String| PackageError::Plugin {
        name: plugin.to_owned(),
        message,
    };
    // A checkout that a link leads to can be a project that plugins change,
    // and they would decide what runs.
    for dir in [&package, &source] {
        check_directory(dir).map_err(bad)?;
    }
    let sync = "run `ruvi --sync` to install it again";
    let (version, dir, fix) = match (record.service, record.version) {
        (Some(service), _) => {
            let dir = service_dir(plugins_dir, plugin).join(&service.version);
            check_directory(&dir).map_err(|e| bad(format!("{e}; {sync}")))?;
            (service.version, dir, sync)
        }
        (None, None) => {
            let program = file.run.command.first().map_or("", String::as_str);
            let dir = built_dir(&source, program).map_err(bad)?;
            (record.rev, dir, "build it there")
        }
        (None, Some(_)) => {
            return Err(bad(
                "its service was not installed with it; remove the plugin and install it again"
                    .to_owned(),
            ));
        }
    };
    for name in decl.files.keys() {
        if !is_regular_file(&dir.join(name)) {
            return Err(bad(format!(
                "its service has no file `{name}` in {}; {fix}",
                dir.display()
            )));
        }
    }
    let command = |argv: &[String]| ServiceCommand {
        program: dir.join(argv.first().map_or("", String::as_str)),
        args: argv.iter().skip(1).cloned().collect(),
    };
    Ok(Some(Service {
        version,
        url: record.url,
        command: command(&decl.command),
        stop: command(&decl.stop),
        socket: decl.socket,
        request: decl.request,
    }))
}

/// Where the developer of a plugin pinned by `rev` builds its service: beside
/// the plugin's own `program`. The repository can't point it elsewhere.
fn built_dir(source: &Path, program: &str) -> Result<PathBuf, String> {
    if !program.contains('/') {
        return Err(format!(
            "with `rev`, the files of its service are beside run.command's program, \
             so `{program}` must be a path inside the plugin"
        ));
    }
    if has_symlink_parent(source, program) {
        return Err(format!(
            "a directory on the way to `{program}` is a symbolic link"
        ));
    }
    let path = source.join(program);
    Ok(path.parent().unwrap_or(source).to_path_buf())
}

/// Whether files of the service that the plugin in `package` recorded are
/// gone. `package` is the installed plugin or its previous version.
#[must_use]
pub(super) fn is_incomplete(plugins_dir: &Path, package: &Path, plugin: &str) -> bool {
    let Some(service) = recorded(package, plugin).and_then(|record| record.service) else {
        return false;
    };
    let dir = service_dir(plugins_dir, plugin).join(&service.version);
    service.files.keys().any(|file| is_missing(&dir.join(file)))
}

/// What the plugin in `package` recorded about itself.
fn recorded(package: &Path, plugin: &str) -> Option<PluginManifest> {
    read_manifest(package.parent()?, plugin)
}

/// Deletes the versions of `plugin`'s service but the installed one, the one
/// a rollback goes to and those in `keep`, and what a dead install left. Only
/// for the holder of the package lock.
pub(super) fn prune(plugins_dir: &Path, plugin: &str, keep: &[String]) -> std::io::Result<()> {
    let previous = plugins_dir.join(store::PREV_DIR);
    // Without a readable record nobody knows what is in use.
    let Some(installed) = read_manifest(plugins_dir, plugin) else {
        return Ok(());
    };
    let kept_back = read_manifest(&previous, plugin);
    if kept_back.is_none() && store::has_previous(plugins_dir, plugin) {
        return Ok(());
    }
    let used: Vec<String> = [Some(installed), kept_back]
        .into_iter()
        .flatten()
        .filter_map(|record| Some(record.service?.version))
        .collect();
    delete_directories(&service_dir(plugins_dir, plugin), |name| {
        !used.iter().chain(keep).any(|kept| name == kept.as_str())
    })
}

/// Deletes the directories in `dir` whose name `chosen` picks. Files and
/// links stay.
fn delete_directories(dir: &Path, chosen: impl Fn(&OsStr) -> bool) -> std::io::Result<()> {
    let entries = match std::fs::read_dir(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        entries => entries?,
    };
    for entry in entries {
        let entry = entry?;
        if entry.file_type()?.is_dir() && chosen(&entry.file_name()) {
            std::fs::remove_dir_all(entry.path())?;
        }
    }
    Ok(())
}

/// Deletes everything of `plugin`'s service.
pub(super) fn remove(plugins_dir: &Path, plugin: &str) -> std::io::Result<()> {
    if !valid_name(plugin) {
        return Ok(());
    }
    match std::fs::remove_dir_all(service_dir(plugins_dir, plugin)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        done => done,
    }
}

fn is_missing(path: &Path) -> bool {
    path.symlink_metadata()
        .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}

/// Whether `path` is a file itself, not a link to one.
fn is_regular_file(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|m| m.is_file())
}

/// Fails unless `path` is a directory itself, not a link to one.
fn check_directory(path: &Path) -> Result<(), String> {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_dir() => Ok(()),
        Ok(_) => Err(format!(
            "{} is a link or a file, not a directory",
            path.display()
        )),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

#[cfg(test)]
#[path = "services_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "services_manifest_tests.rs"]
mod manifest_tests;
