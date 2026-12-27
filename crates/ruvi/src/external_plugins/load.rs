//! Finding the installed plugins `config.toml` lists and registering them
//! with the supervisor.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use ruvi_core::packages::plugin_manifest::PluginManifestFile;
use ruvi_core::packages::plugins;
use ruvi_core::packages::services::services_root;
use ruvi_core::plugin_api::{Capability, Grants};
use ruvi_core::sandbox::{SandboxLauncher, Unsandboxed, refuse_sites};
use ruvi_protocols::plugin_host::{Launch, PluginDef, PluginHost};

use super::packages::{OnChanged, PackageBridge};
use super::service::ServiceBridge;
use super::stream::Streams;
use super::{Declared, Externals, PluginUi};
use crate::config::{RuviConfig, XdgPaths};
use crate::service::Services;
use crate::services_process::{ServicesProcess, is_reached_from};

impl Externals {
    /// Reads the manifests of the installed plugins that `config` lists.
    /// Returns `None` when there is nothing to run. Problems with one plugin
    /// (no manifest, invalid manifest) are returned as messages, and the
    /// plugin is skipped. Plugins are started through `sandbox` (see
    /// [`sandbox_launcher`](super::sandbox_launcher)); `None` runs them without a sandbox.
    pub fn load(
        config: &RuviConfig,
        paths: &XdgPaths,
        root: Option<&Path>,
        sandbox: Option<&SandboxLauncher>,
        wake: Arc<dyn Fn() + Send + Sync>,
        on_packages_changed: OnChanged,
    ) -> (Option<Self>, Vec<String>) {
        let packages = PackageBridge::new(
            paths.clone(),
            crate::packages::wanted(config),
            Arc::clone(&wake),
            on_packages_changed,
        );
        let services = ServiceBridge::new(
            Services::new(paths.clone()),
            ServicesProcess::new(paths.clone(), root.map(Path::to_path_buf)),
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
            project_root: root.map(Path::to_path_buf),
            data_dirs: BTreeMap::new(),
            project_readers: BTreeSet::new(),
            sites: BTreeMap::new(),
            site_tables: None,
            ui: PluginUi::default(),
            home_viewport: None,
        };
        externals.apply_config(config);
        let (_, warnings) = externals.add_installed(config, paths, root, sandbox, None);
        if externals.declared.is_empty() {
            return (None, warnings);
        }
        (Some(externals), warnings)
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
        root: Option<&Path>,
        sandbox: Option<&SandboxLauncher>,
        only: Option<&[String]>,
    ) -> (Vec<String>, Vec<String>) {
        let mut added = Vec::new();
        let mut warnings = Vec::new();
        let mut has_service = false;
        let plugins_dir = paths.plugins_dir();
        for spec in &config.plugin_specs() {
            if self.declared.contains_key(&spec.name)
                || only.is_some_and(|names| !names.contains(&spec.name))
            {
                continue;
            }
            if plugins::read_manifest(&plugins_dir, &spec.name).is_none() {
                tracing::debug!(plugin = %spec.name, "plugin is not installed; run `ruvi --sync`");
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
            let resolved =
                root.map_or_else(|| spec.resolved_global(), |r| spec.resolved_for_project(r));
            let mut grants = Grants::resolve(&manifest.permissions.request, &resolved.allow);
            if let Some(held) = keep_own_files_read_only(&mut grants, paths, root) {
                warnings.push(format!(
                    "Plugin {} can only read this project: it holds {held}, which no plugin may change",
                    spec.name
                ));
            }
            let lost = keep_from_services(&mut grants, paths, root);
            warnings.extend(lost.map(|why| format!("Plugin {} {why}", spec.name)));
            has_service |= grants.granted.contains(&Capability::Service);
            let sites = self.list_sites(spec, &manifest.permissions.sites, root);
            let config = serde_json::to_value(&resolved.config)
                .unwrap_or_else(|_| serde_json::Value::Object(serde_json::Map::new()));
            self.services.set_env(&spec.name, spec.env.clone());
            self.data_dirs
                .insert(spec.name.clone(), paths.plugin_data_dir(&spec.name));
            if grants.granted.contains(&Capability::ProjectRead) {
                self.project_readers.insert(spec.name.clone());
            }
            self.host.register(PluginDef {
                launch: Launch {
                    name: spec.name.clone(),
                    command: manifest.run.command.clone(),
                    cwd: source,
                    data_dir: paths.plugin_data_dir(&spec.name),
                    root: root.map(Path::to_path_buf),
                    granted: grants.granted.iter().copied().collect(),
                    sites,
                    sandbox: sandbox.cloned(),
                    env: resolved.env,
                    allow_unsandboxed: spec.allow_unsandboxed,
                    unsandboxed_warning,
                    config,
                },
                activation_events: manifest.activation.events.iter().cloned().collect(),
                missing: grants.missing.iter().copied().collect(),
            });
            for filetype in &manifest.activation.filetypes {
                self.by_filetype
                    .entry(filetype.clone())
                    .or_default()
                    .push(spec.name.clone());
            }
            self.declared.insert(
                spec.name.clone(),
                Declared {
                    commands: manifest.activation.commands.clone(),
                    keys: manifest.activation.keys.clone(),
                    filetypes: manifest.activation.filetypes.iter().cloned().collect(),
                    startup: manifest.activation.startup,
                },
            );
            added.push(spec.name.clone());
        }
        if has_service {
            self.services.join();
        }
        (added, warnings)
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
        if let Some((cols, rows)) = term_size {
            self.home_viewport = Some(super::home::editor_area(cols, rows));
        }
        self.show_home(plugin);
        true
    }
}

/// Turns `project-write` into `project-read` when the project at `root` holds
/// files that decide what plugins may do: a plugin that could write
/// `config.toml` would give itself permissions and sites, and one that could
/// write a service would run anything outside its sandbox. Ruvi writes its
/// logs outside the sandbox too, so a link in their place would point it to
/// another file. Returns what the project holds.
fn keep_own_files_read_only(
    grants: &mut Grants,
    paths: &XdgPaths,
    root: Option<&Path>,
) -> Option<&'static str> {
    if !grants.granted.contains(&Capability::ProjectWrite) {
        return None;
    }
    let plugins = paths.plugins_dir();
    let programs = [services_root(&plugins), plugins];
    let held = if holds(root, &paths.config_file()) {
        "config.toml"
    } else if programs
        .iter()
        .any(|dir| holds(root, dir) || is_in(root, dir))
    {
        "programs that Ruvi installed"
    } else if holds(root, &paths.log_file()) || is_in(root, &paths.state_dir) {
        "Ruvi's logs"
    } else {
        return None;
    };
    grants.granted.remove(&Capability::ProjectWrite);
    grants.granted.insert(Capability::ProjectRead);
    Some(held)
}

/// Takes the project from a plugin when it could reach the process that manages
/// services through it (decision 0067). Returns what to tell the user, after the
/// plugin's name.
fn keep_from_services(
    grants: &mut Grants,
    paths: &XdgPaths,
    root: Option<&Path>,
) -> Option<&'static str> {
    const ON_PROJECT: [Capability; 3] = [
        Capability::ProjectRead,
        Capability::ProjectWrite,
        Capability::GitWrite,
    ];
    let has_project = ON_PROJECT.iter().any(|cap| grants.granted.contains(cap));
    if !has_project || !root.is_some_and(|root| is_reached_from(root, paths)) {
        return None;
    }
    grants.granted.retain(|cap| !ON_PROJECT.contains(cap));
    Some("can't use this project: it holds the socket of `ruvi --services`")
}

/// Whether `root` is `dir` or a folder in it.
fn is_in(root: Option<&Path>, dir: &Path) -> bool {
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    root.is_some_and(|root| real(root).starts_with(real(dir)))
}

/// Whether `file`, its folder or what either links to is inside `root`.
fn holds(root: Option<&Path>, file: &Path) -> bool {
    let Some(root) = root else { return false };
    let real = |path: &Path| path.canonicalize().ok();
    let folder = file.parent();
    let places = [
        Some(file.to_path_buf()),
        real(file),
        folder.map(Path::to_path_buf),
        folder.and_then(real),
    ];
    let real_root = real(root);
    places.iter().flatten().any(|place| {
        place.starts_with(root) || real_root.as_ref().is_some_and(|r| place.starts_with(r))
    })
}

#[cfg(test)]
#[path = "load_tests.rs"]
mod tests;
