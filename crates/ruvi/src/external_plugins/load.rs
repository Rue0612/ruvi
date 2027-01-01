//! Finding the installed plugins `config.toml` lists and registering them
//! with the supervisor.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ruvi_core::packages::config_files::{FileRefused, read_files};
use ruvi_core::packages::plugin_manifest::PluginManifestFile;
use ruvi_core::packages::plugins::{self, PluginSpec, ResolvedPluginSpec};
use ruvi_core::plugin_api::{Capability, Grants};
use ruvi_core::sandbox::{
    OwnFiles, ProjectRoot, SandboxLauncher, Unsandboxed, check_grant, refuse_sites,
};
use ruvi_protocols::plugin_host::{Launch, PluginDef, PluginHost};

use super::packages::{OnChanged, PackageBridge};
use super::roots::Root;
use super::service::ServiceBridge;
use super::stream::Streams;
use super::{Declared, Externals, PluginUi};
use crate::config::{RuviConfig, XdgPaths};
use crate::service::Services;
use crate::services_process::is_reached_from;
use ruvi_core::pull_request::Tickets;

impl Declared {
    fn by(manifest: PluginManifestFile) -> Self {
        let activation = manifest.activation;
        Self {
            commands: activation.commands,
            keys: activation.keys,
            filetypes: activation.filetypes.into_iter().collect(),
            startup: activation.startup,
        }
    }
}

impl Externals {
    /// Reads the manifests of the installed plugins that `config` lists.
    /// Returns `None` when there is nothing to run. Problems with one plugin
    /// (no manifest, invalid manifest) are returned as messages, and the
    /// plugin is skipped. Plugins are started through `sandbox` (see
    /// [`sandbox_launcher`](super::sandbox_launcher)); `None` runs them without a sandbox.
    pub fn load(
        config: &RuviConfig,
        paths: &XdgPaths,
        root: Option<ProjectRoot>,
        sandbox: Option<&SandboxLauncher>,
        wake: Arc<dyn Fn() + Send + Sync>,
        on_packages_changed: OnChanged,
    ) -> (Option<Self>, Vec<String>) {
        let has_bubblewrap = sandbox.is_some_and(|sandbox| sandbox.bubblewrap.is_some());
        let mut externals = Self::empty(
            config,
            paths,
            (root, has_bubblewrap),
            wake,
            on_packages_changed,
        );
        let (_, warnings) = externals.add_installed(config, paths, sandbox, None);
        if externals.declared.is_empty() {
            return (None, warnings);
        }
        (Some(externals), warnings)
    }

    /// No plugin yet, but all that shows their things, which Ruvi's own maps
    /// use too. `root` comes with whether the system has bubblewrap.
    pub fn empty(
        config: &RuviConfig,
        paths: &XdgPaths,
        (root, has_bubblewrap): (Option<ProjectRoot>, bool),
        wake: Arc<dyn Fn() + Send + Sync>,
        on_packages_changed: OnChanged,
    ) -> Self {
        let packages = PackageBridge::new(
            paths.clone(),
            crate::packages::wanted(config),
            Arc::clone(&wake),
            on_packages_changed,
        );
        let project = root.map(|root| root.checked_against(&data_folders(paths)));
        let services = ServiceBridge::new(
            Services::new(paths.clone()),
            project.clone(),
            has_bubblewrap,
            Arc::clone(&wake),
        );
        let host = PluginHost::new(config.plugin_host.host_options(), wake);
        let mut externals = Self {
            host,
            declared: BTreeMap::new(),
            by_filetype: BTreeMap::new(),
            watched: None,
            streams: Streams::default(),
            writes: Vec::new(),
            registered: BTreeSet::new(),
            packages,
            services,
            project,
            data_dirs: BTreeMap::new(),
            project_readers: BTreeSet::new(),
            sites: BTreeMap::new(),
            site_tables: None,
            ui: PluginUi::default(),
            screen: None,
        };
        externals.apply_config(config);
        externals.ui.reviews.tickets = Tickets::new(paths.pull_request_key());
        externals
    }

    /// Registers the installed plugins `config` lists that are not
    /// registered yet: all of them, or only those in `only`. Used by
    /// [`Externals::load`] and when the background sync installed plugins
    /// after startup (decision 0019). Returns the names it registered and
    /// messages about the plugins it skipped.
    pub fn add_installed(
        &mut self,
        config: &RuviConfig,
        paths: &XdgPaths,
        sandbox: Option<&SandboxLauncher>,
        only: Option<&[String]>,
    ) -> (Vec<String>, Vec<String>) {
        let mut added = Vec::new();
        let mut warnings = Vec::new();
        let mut has_service = false;
        let plugins_dir = paths.plugins_dir();
        let specs = config.plugin_specs();
        let own_files = own_files(paths, specs.iter().map(|spec| spec.name.clone()));
        let project = self.project.clone();
        let root = project.as_ref();
        for spec in &specs {
            if self.declared.contains_key(&spec.name)
                || only.is_some_and(|names| !names.contains(&spec.name))
            {
                continue;
            }
            if plugins::read_manifest(&plugins_dir, &spec.name).is_none() {
                log::debug!("{}: plugin is not installed; run `ruvi --sync`", spec.name);
                continue;
            }
            let source = plugins::source_dir(&plugins_dir, &spec.name);
            let manifest = match PluginManifestFile::load(&source, &spec.name) {
                Ok(manifest) => manifest,
                Err(err) => {
                    warnings.push(format!("Plugin {}: {err}", spec.name));
                    continue;
                }
            };
            // First, because `allow_unsandboxed` doesn't change it.
            if !manifest.permissions.sites.is_empty()
                && let Some(refused) = refuse_sites(sandbox, Unsandboxed::current())
            {
                warnings.push(format!("Plugin {} {refused}", spec.name));
                continue;
            }
            // No sandbox on this system: not started without the opt-in,
            // with a warning otherwise (decision 0006).
            let unsandboxed = sandbox.is_none().then(Unsandboxed::current).flatten();
            let unsandboxed_warning =
                match unsandboxed.map(|os| os.check(spec.allow_unsandboxed, &spec.name)) {
                    None => None,
                    Some(Ok(warning)) => Some(warning),
                    Some(Err(refused)) => {
                        warnings.push(format!("Plugin {} {refused}", spec.name));
                        continue;
                    }
                };
            let resolved = match resolve(spec, paths, root) {
                Ok(resolved) => resolved,
                Err(err) => {
                    warnings.push(format!("Plugin {}: {err}", spec.name));
                    continue;
                }
            };
            let limited = root.and_then(|r| spec.limit_message(r));
            let mut grants = Grants::resolve(&manifest.permissions.request, &resolved.allow);
            let data_dir = paths.plugin_data_dir(&spec.name);
            let mut lost = keep_in_project(&mut grants, root, &data_dir, &own_files);
            lost.extend(keep_from_services(&mut grants, paths, root).map(str::to_owned));
            let limits = limited.iter().chain(&lost);
            warnings.extend(limits.map(|why| format!("Plugin {} {why}", spec.name)));
            let is_on = manifest.service.is_some() && resolved.service.is_some();
            has_service |= is_on;
            let service_socket = is_on.then(|| self.services.socket(&spec.name)).flatten();
            let sites = self.list_sites(spec, &manifest.permissions.sites, root);
            let config = serde_json::to_value(&resolved.config)
                .unwrap_or_else(|_| serde_json::Value::Object(serde_json::Map::new()));
            self.data_dirs
                .insert(spec.name.clone(), Root::resolve(&data_dir));
            self.remember_grants(&spec.name, &grants);
            self.host.register(PluginDef {
                launch: Launch {
                    name: spec.name.clone(),
                    command: manifest.run.command.clone(),
                    cwd: source,
                    data_dir,
                    root: project.clone(),
                    own_files: own_files.clone(),
                    granted: grants.granted.iter().copied().collect(),
                    sites,
                    service_socket,
                    sandbox: sandbox.cloned(),
                    limits: spec.limits(),
                    env: resolved.env,
                    allow_unsandboxed: spec.allow_unsandboxed,
                    unsandboxed_warning,
                    config,
                },
                activation_events: manifest.activation.events.iter().cloned().collect(),
                missing: grants.missing.iter().copied().collect(),
            });
            for filetype in &manifest.activation.filetypes {
                let plugins = self.by_filetype.entry(filetype.clone()).or_default();
                plugins.push(spec.name.clone());
            }
            self.declared
                .insert(spec.name.clone(), Declared::by(manifest));
            added.push(spec.name.clone());
        }
        if has_service {
            self.services.join();
        }
        (added, warnings)
    }

    /// Keeps the names of the plugins that are looked up by what they may do.
    fn remember_grants(&mut self, name: &str, grants: &Grants) {
        if grants.granted.contains(&Capability::ProjectRead) {
            self.project_readers.insert(name.to_owned());
        }
        if grants.granted.contains(&Capability::PullRequests) {
            self.ui.reviews.openers.plugins.insert(name.to_owned());
        }
    }

    /// Starts those of `names` that ask for it (`startup = true`), for
    /// plugins registered after startup.
    pub fn start_added(&mut self, names: &[String]) {
        for name in names {
            if self.declared.get(name).is_some_and(|d| d.startup) {
                self.host.activate(name);
            }
        }
    }

    /// Whether `plugin` is installed and registered.
    #[must_use]
    pub fn declares(&self, plugin: &str) -> bool {
        self.declared.contains_key(plugin)
    }

    /// Asks `plugin` for the home screen now, when it is registered: the
    /// background sync installed it after startup and the user has not
    /// started working yet (decision 0019). Returns whether it asked.
    pub fn show_home_late(&mut self, plugin: &str, term_size: Option<(u16, u16)>) -> bool {
        if !self.declares(plugin) {
            return false;
        }
        self.screen = term_size.or(self.screen);
        self.show_home(plugin);
        true
    }
}

/// What `config.toml` gives `spec` in the project, with the text of the files
/// that its options name (decision 0082).
fn resolve(
    spec: &PluginSpec,
    paths: &XdgPaths,
    root: Option<&ProjectRoot>,
) -> Result<ResolvedPluginSpec, FileRefused> {
    let mut resolved =
        root.map_or_else(|| spec.resolved_global(), |r| spec.resolved_for_project(r));
    let plugin_data = paths.plugin_data_root();
    let writable = [Some(plugin_data.as_path()), root.map(ProjectRoot::real)];
    let writable: Vec<_> = writable.into_iter().flatten().collect();
    let home = std::env::var_os("HOME").map(PathBuf::from);
    read_files(&mut resolved.config, home.as_deref(), &writable)?;
    Ok(resolved)
}

/// Takes the project from a plugin when it could reach the process that manages
/// services through it (decision 0067). Returns what to tell the user, after the
/// plugin's name.
fn keep_from_services(
    grants: &mut Grants,
    paths: &XdgPaths,
    root: Option<&ProjectRoot>,
) -> Option<&'static str> {
    const ON_PROJECT: [Capability; 2] = [Capability::ProjectRead, Capability::ProjectWrite];
    let has_project = ON_PROJECT.iter().any(|cap| grants.granted.contains(cap));
    if !has_project || !root.is_some_and(|root| is_reached_from(root.real(), paths)) {
        return None;
    }
    grants.granted.retain(|cap| !ON_PROJECT.contains(cap));
    Some("can't use this project: it holds the socket of `ruvi --services`")
}

/// The data directories of all plugins, also of those no longer listed. The
/// user can keep one behind a link of their own.
fn data_folders(paths: &XdgPaths) -> Vec<PathBuf> {
    folders_in(&paths.plugin_data_root()).collect()
}

/// What `dir` holds, or nothing when it can't be read.
fn folders_in(dir: &Path) -> impl Iterator<Item = PathBuf> {
    let found = std::fs::read_dir(dir).into_iter().flatten().flatten();
    found.map(|entry| entry.path())
}

/// Takes from `grants` what a plugin may not have in this project, and
/// returns what to tell the user, after the plugin's name. A project that
/// plugins may not change stays readable.
fn keep_in_project(
    grants: &mut Grants,
    root: Option<&ProjectRoot>,
    data_dir: &Path,
    own_files: &OwnFiles,
) -> Vec<String> {
    let Some(root) = root else { return Vec::new() };
    let on_project = [Capability::ProjectWrite, Capability::ProjectRead];
    if root.chosen_by_plugin() {
        let before = grants.granted.len();
        grants.granted.retain(|cap| !on_project.contains(cap));
        let lost = grants.granted.len() < before;
        let why = "can't use this project: a link in a plugin's folder leads to it";
        return lost.then(|| why.to_owned()).into_iter().collect();
    }
    let mut lost = Vec::new();
    for capability in on_project {
        if !grants.granted.contains(&capability) {
            continue;
        }
        let Err(refused) = check_grant(capability, root, data_dir, own_files) else {
            continue;
        };
        grants.granted.remove(&capability);
        lost.push(if capability == Capability::ProjectWrite {
            grants.granted.insert(Capability::ProjectRead);
            format!("can only read this project: {refused}")
        } else {
            format!("starts without {}: {refused}", capability.name())
        });
    }
    lost
}

/// Ruvi's own files that no plugin may change: they give plugins their
/// permissions, are programs that run outside the sandbox or say which ones
/// do, or are written by Ruvi itself. `plugins` are the names in
/// `config.toml`: replacing a plugin's folder would move what it may change.
pub(crate) fn own_files(paths: &XdgPaths, plugins: impl Iterator<Item = String>) -> OwnFiles {
    const KEPT: &str = "what Ruvi installed or saved";
    const PLUGIN_DATA: &str = "the folders of your plugins";
    const LOGS: &str = "Ruvi's logs";
    let mut own = OwnFiles::default();
    for (file, name) in [
        (paths.config_file(), "config.toml"),
        (paths.lock_file(), "packages.lock"),
        (paths.grammar_catalog_file(), "grammars.toml"),
        (paths.server_catalog_file(), "servers.toml"),
        (paths.log_file(), LOGS),
        (paths.plugin_data_root(), PLUGIN_DATA),
    ] {
        own.add_file(&file, name);
    }
    for name in plugins {
        own.add_file(&paths.plugin_data_dir(&name), PLUGIN_DATA);
    }
    // Everything else that Ruvi keeps is its own, so a new folder needs no
    // line here. The user can keep one of them behind a link.
    let plugin_data = paths.plugin_data_root();
    for (dir, name) in [(&paths.data_dir, KEPT), (&paths.state_dir, LOGS)] {
        own.add_folder(dir, name);
        for folder in folders_in(dir).filter(|folder| *folder != plugin_data) {
            own.add_folder(&folder, name);
        }
    }
    // It starts the sandbox.
    if let Ok(ruvi) = std::env::current_exe() {
        own.add_file(&ruvi, "the ruvi program itself");
    }
    own.add_changeable(&paths.plugin_data_root());
    for folder in folders_in(&paths.plugin_data_root()) {
        own.add_changeable(&folder);
    }
    own
}

#[cfg(test)]
#[path = "load_tests.rs"]
mod tests;
