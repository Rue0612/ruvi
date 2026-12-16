//! Finding the installed plugins `config.toml` lists and registering them
//! with the supervisor.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use ruvi_core::packages::plugin_manifest::PluginManifestFile;
use ruvi_core::packages::plugins;
use ruvi_core::plugin_api::Grants;
use ruvi_core::sandbox::{SandboxLauncher, Unsandboxed};
use ruvi_protocols::plugin_host::{Launch, PluginDef, PluginHost};

use super::packages::{OnChanged, PackageBridge};
use super::stream::Streams;
use super::{Declared, Externals, PluginUi};
use crate::config::{RuviConfig, XdgPaths};

impl Externals {
    /// Reads the manifests of the installed plugins that `config` lists.
    /// Returns `None` when there is nothing to run. Problems with one plugin
    /// (no manifest, invalid manifest) are returned as messages, and the
    /// plugin is skipped. Plugins are started through `sandbox` (see
    /// [`sandbox_launcher`]); `None` runs them without a sandbox.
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
        let mut host = PluginHost::new(config.plugin_host.host_options(), wake);
        let mut declared = BTreeMap::new();
        let mut by_filetype: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut warnings = Vec::new();
        let mut data_dirs = BTreeMap::new();
        let plugins_dir = paths.plugins_dir();
        for spec in &config.plugin_specs() {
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
            // No sandbox on this system: start with a warning, or not at
            // all on Windows without the opt-in (decision 0006).
            let unsandboxed = sandbox.is_none().then(Unsandboxed::current).flatten();
            let unsandboxed_warning = match unsandboxed.map(|os| os.check(spec.allow_unsandboxed)) {
                None => None,
                Some(Ok(warning)) => Some(warning),
                Some(Err(refused)) => {
                    warnings.push(format!("Plugin {} {refused}", spec.name));
                    continue;
                }
            };
            let resolved =
                root.map_or_else(|| spec.resolved_global(), |r| spec.resolved_for_project(r));
            let grants = Grants::resolve(&manifest.permissions.request, &resolved.allow);
            let config = serde_json::to_value(&resolved.config)
                .unwrap_or_else(|_| serde_json::Value::Object(serde_json::Map::new()));
            data_dirs.insert(spec.name.clone(), paths.plugin_data_dir(&spec.name));
            host.register(PluginDef {
                launch: Launch {
                    name: spec.name.clone(),
                    command: manifest.run.command.clone(),
                    cwd: source,
                    data_dir: paths.plugin_data_dir(&spec.name),
                    root: root.map(Path::to_path_buf),
                    granted: grants.granted.iter().copied().collect(),
                    sandbox: sandbox.cloned(),
                    env: resolved.env,
                    unsandboxed_warning,
                    config,
                },
                activation_events: manifest.activation.events.iter().cloned().collect(),
                missing: grants.missing.iter().copied().collect(),
            });
            for filetype in &manifest.activation.filetypes {
                by_filetype
                    .entry(filetype.clone())
                    .or_default()
                    .push(spec.name.clone());
            }
            declared.insert(
                spec.name.clone(),
                Declared {
                    commands: manifest.activation.commands.clone(),
                    keys: manifest.activation.keys.clone(),
                    filetypes: manifest.activation.filetypes.iter().cloned().collect(),
                    startup: manifest.activation.startup,
                },
            );
        }
        if declared.is_empty() {
            return (None, warnings);
        }
        let externals = Self {
            host,
            declared,
            by_filetype,
            watched: None,
            streams: Streams::default(),
            writes: Vec::new(),
            registered: BTreeSet::new(),
            packages,
            project_root: root.map_or_else(
                || std::env::current_dir().unwrap_or_default(),
                Path::to_path_buf,
            ),
            data_dirs,
            ui: PluginUi::default(),
        };
        (Some(externals), warnings)
    }
}
