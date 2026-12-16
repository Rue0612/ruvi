//! External plugins in the editor: finds the installed ones, binds their
//! commands and keys, and connects them to the supervisor
//! ([`ruvi_protocols::plugin_host`]).
//!
//! Nothing here runs a plugin at startup. [`Externals::load`] only reads the
//! manifests of the plugins listed in `config.toml`; a plugin starts when
//! one of its commands or keys is used, a file of one of its filetypes is
//! opened, one of its activation events happens, or (with `startup = true`)
//! right after the first frame.
//!
//! Calls a plugin makes (`ui/*`, `editor/*`, `packages/*`) arrive in
//! [`Externals::poll`] and are served by [`Externals::serve`]; adding a
//! method means adding an arm there. The submodules hold what serves those
//! calls: [`editor`] (`editor/*`), [`stream`] (`editor/stream/*`),
//! [`packages`] (`packages/*`), [`views`] (`ui/*`), and `host_ui`
//! (`ui/confirm`, `ui/flow/*`, `review/*`, `tab/open`, `editor/open`).

pub(crate) mod confirm;
mod dispatch;
pub mod editor;
pub(crate) mod flow;
pub(crate) mod home;
mod host_ui;
mod keybind;
pub(crate) mod open;
pub mod packages;
pub(crate) mod review;
mod review_keys;
pub mod stream;
pub(crate) mod tabs;
mod ui_loop;
mod view_style;
pub mod views;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ruvi_core::editor::EditorState;
use ruvi_core::packages::plugin_manifest::PluginManifestFile;
use ruvi_core::packages::plugins;
use ruvi_core::plugin_api::{Grants, STATE_EVENT_NAMES};
use ruvi_core::sandbox::{SandboxLauncher, Unsandboxed};
use ruvi_core::statusline::guess_filetype;
use ruvi_modal::{CommandId, KeyPress, ModalEngine};
#[cfg(all(test, unix))]
use ruvi_protocols::jsonrpc::error_codes;
use ruvi_protocols::plugin::{CommandRunParams, StreamRef, ViewRef, methods};
use ruvi_protocols::plugin_host::{
    HostCall, HostEvent, Launch, PluginDef, PluginHost, PluginState,
};

pub use self::host_ui::PluginUi;
pub use self::keybind::{COMMAND_PREFIX, command_id, split_command_id};
use self::packages::{OnChanged, PackageBridge};
pub(crate) use self::review_keys::ReviewKeyOutcome;
use self::stream::Streams;
pub use self::ui_loop::UiFlush;
use self::views::{Outgoing, PluginViews};

use crate::config::{RuviConfig, XdgPaths};
use crate::plugin::PluginEvent;

/// What [`Externals::poll`] asks the editor to do.
#[derive(Debug, Default)]
pub struct Update {
    /// Messages for the command line, oldest first.
    pub messages: Vec<String>,
    /// `ui/*` and `command/register` calls. They need the view host and the
    /// command table, so the event loop serves them with
    /// [`Externals::serve_ui`].
    pub ui_calls: Vec<HostCall>,
}

/// What the manifest of one plugin declares about when it starts.
#[derive(Debug)]
struct Declared {
    commands: Vec<ruvi_core::packages::plugin_manifest::CommandDecl>,
    keys: Vec<ruvi_core::packages::plugin_manifest::KeyDecl>,
    filetypes: BTreeSet<String>,
    startup: bool,
}

/// The installed external plugins and the supervisor that runs them.
#[derive(Debug)]
pub struct Externals {
    host: PluginHost,
    declared: BTreeMap<String, Declared>,
    /// Filetype -> plugins that start on it.
    by_filetype: BTreeMap<String, Vec<String>>,
    /// Editor state at the last screen update, for the state events.
    watched: Option<editor::Watched>,
    /// Real-time text streams (`editor/stream/*`).
    streams: Streams,
    /// `editor/stream/write` calls answered at the next flush.
    writes: Vec<(HostCall, StreamRef)>,
    /// Ex commands plugins added while running (`command/register`).
    registered: BTreeSet<(String, String)>,
    /// `packages/list` and `packages/run`.
    packages: PackageBridge,
    /// Root `editor/open`, `review/propose` and `tab/open` resolve against.
    project_root: PathBuf,
    /// Private data directory of each plugin.
    data_dirs: BTreeMap<String, PathBuf>,
    /// Dialogs, flows, reviews and tabs the plugins opened.
    ui: PluginUi,
}

/// How plugins are started in their sandbox: through this very binary
/// (`ruvi --sandbox-exec`) on Linux, where the Landlock sandbox exists, and
/// inside bubblewrap when it is on `$PATH`. `None` elsewhere for now: there
/// plugins run unsandboxed with a warning, and on Windows only with
/// `allow_unsandboxed` (`:help plugin-sandbox`).
///
/// # Errors
///
/// On Linux, when the path of the running binary cannot be found.
pub fn sandbox_launcher() -> Result<Option<SandboxLauncher>, String> {
    if cfg!(target_os = "linux") {
        let trampoline = std::env::current_exe()
            .map_err(|err| format!("cannot find the ruvi binary for the plugin sandbox: {err}"))?;
        let path_var = std::env::var_os("PATH");
        Ok(Some(SandboxLauncher::new(trampoline, path_var.as_deref())))
    } else {
        Ok(None)
    }
}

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
        let mut host = PluginHost::new(config.plugins.host_options(), wake);
        let mut declared = BTreeMap::new();
        let mut by_filetype: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut warnings = Vec::from_iter(crate::packages::deprecated_form_warning(config));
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

    /// Adds the plugins' Ex commands and keys to the editor. Returns
    /// warnings for names and keys that were already taken.
    ///
    /// Call it after the user's `[keymaps]` are applied: a plugin key never
    /// replaces a key that already does something (a default, the user's
    /// `[keymaps]`, a built-in Vim key or an earlier plugin's key), so the
    /// user always wins (`:help plugin-keys`).
    pub fn bind(&self, modal: &mut ModalEngine) -> Vec<String> {
        let mut warnings = Vec::new();
        for (plugin, declared) in &self.declared {
            for command in &declared.commands {
                let id = command_id(plugin, &command.name);
                if !modal.register_user_command(&command.name, id, &command.desc) {
                    warnings.push(format!(
                        "Plugin {plugin}: :{} is already a command; use its key or another name",
                        command.name
                    ));
                }
            }
            for key in &declared.keys {
                if let Err(warning) = keybind::bind_key(modal, plugin, key) {
                    warnings.push(warning);
                }
            }
        }
        warnings
    }

    /// Whether `id` is the id of a command some plugin declares in its
    /// manifest, so `[keymaps]` may bind a key to it.
    #[must_use]
    pub fn knows_command(&self, id: &str) -> bool {
        split_command_id(id).is_some_and(|(plugin, command)| {
            self.declared
                .get(plugin)
                .is_some_and(|d| d.commands.iter().any(|c| c.name == command))
        })
    }

    /// Starts the plugins that ask for it (`startup = true`). Call after the
    /// first frame.
    pub fn start_startup_plugins(&mut self, home: Option<&str>) {
        let names: Vec<String> = self
            .declared
            .iter()
            .filter(|(_, d)| d.startup)
            .map(|(name, _)| name.clone())
            .collect();
        for name in names {
            self.host.activate(&name);
        }
        if let Some(home) = home {
            self.show_home(home);
        }
    }

    /// Starts the plugin `home` names and asks it to show the home screen
    /// (`home/show`). Ruvi already drew Frame 1, so the home never delays
    /// it. A plugin that is not declared and installed is skipped.
    fn show_home(&mut self, plugin: &str) {
        if !self.declared.contains_key(plugin) {
            tracing::warn!(target: "ruvi::plugin", "home plugin `{plugin}` is not installed");
            return;
        }
        self.ui.home.expect(plugin);
        self.host.activate(plugin);
        self.host.notify(
            plugin,
            methods::HOME_SHOW,
            serde_json::Value::Object(serde_json::Map::new()),
        );
    }

    /// Runs the plugin command `id` (`plugin.<name>.<Command>`). Returns
    /// `false` when `id` is not a plugin command.
    pub fn run_command(&mut self, id: &CommandId, args: String) -> bool {
        let Some((plugin, command)) = split_command_id(id.as_str()) else {
            return false;
        };
        if !self.declared.contains_key(plugin) {
            return false;
        }
        let (plugin, command) = (plugin.to_owned(), command.to_owned());
        self.host.run_command(
            &plugin,
            CommandRunParams {
                name: command,
                args,
                range: None,
            },
        );
        true
    }

    /// A file was opened: starts the plugins that handle its filetype.
    pub fn file_opened(&mut self, path: &Path) {
        if self.by_filetype.is_empty() {
            return;
        }
        let Some(filetype) = guess_filetype(path) else {
            return;
        };
        let names = self.by_filetype.get(&filetype).cloned().unwrap_or_default();
        for name in names {
            self.host.activate(&name);
        }
    }

    /// Passes an editor event on to the plugins that want it.
    pub fn on_event(&mut self, event: &PluginEvent) {
        let Some((name, params)) = dispatch::event_params(event) else {
            return;
        };
        if self.host.wants_event(name) {
            let value = serde_json::to_value(&params).unwrap_or_default();
            self.host.emit(name, value);
        }
    }

    /// Sends `TextChanged`, `CursorMoved` and `ModeChanged` for what changed
    /// since the last call. Call once per screen update: each event goes out
    /// at most once per call, however many keys were typed in between.
    pub fn watch(&mut self, editor: &mut EditorState, modal: &ModalEngine) {
        if !self.streams.is_empty() {
            let status = self.host.status();
            self.streams.retain(editor, |plugin| {
                status
                    .get(plugin)
                    .is_some_and(|s| s.state == PluginState::Running)
            });
        }
        let wanted: Vec<&str> = STATE_EVENT_NAMES
            .iter()
            .copied()
            .filter(|name| self.host.wants_event(name))
            .collect();
        if wanted.is_empty() {
            // Forget the state, so a later subscriber does not get a change
            // that happened before it asked.
            self.watched = None;
            return;
        }
        let now = editor::Watched::take(editor, modal);
        let events = self
            .watched
            .as_ref()
            .map(|before| editor::state_events(before, &now))
            .unwrap_or_default();
        self.watched = Some(now);
        for params in events {
            if wanted.contains(&params.event.as_str()) {
                let name = params.event.clone();
                let value = serde_json::to_value(&params).unwrap_or_default();
                self.host.emit(&name, value);
            }
        }
    }

    /// Collects what the plugins did since the last call: messages for the
    /// user, and calls to serve.
    pub fn poll(&mut self, editor: &mut EditorState, modal: &ModalEngine) -> Update {
        let mut update = Update::default();
        for event in self.host.poll() {
            match event {
                HostEvent::Notice { message, .. } => update.messages.push(message),
                HostEvent::CommandFinished { result, .. } => {
                    if let Err(message) = result {
                        update.messages.push(message);
                    }
                }
                HostEvent::Call(call) if dispatch::is_ui_method(&call.method) => {
                    update.ui_calls.push(call);
                }
                HostEvent::Call(call) => self.serve(call, editor, modal),
            }
        }
        self.flush_streams(editor);
        update
    }

    /// Sends what the views queued (`ui/key`, `ui/closed`) to the plugins, and
    /// closes the views of plugins that are no longer running. Returns `true`
    /// when a view was closed, so the screen needs a redraw.
    pub fn flush_views(&mut self, views: &mut PluginViews) -> bool {
        let status = self.host.status();
        let gone: Vec<String> = views
            .owners()
            .into_iter()
            .filter(|owner| {
                status
                    .get(*owner)
                    .is_none_or(|s| s.state != PluginState::Running)
            })
            .map(str::to_owned)
            .collect();
        let closed = !gone.is_empty();
        for owner in gone {
            views.close_all_of(&owner);
        }
        for outgoing in views.take_outgoing() {
            match outgoing {
                Outgoing::Key { plugin, params } => {
                    self.host
                        .notify(&plugin, methods::UI_KEY, dispatch::to_value(&params));
                }
                Outgoing::Closed { plugin, view } => {
                    self.host.notify(
                        &plugin,
                        methods::UI_CLOSED,
                        dispatch::to_value(&ViewRef { view }),
                    );
                }
            }
        }
        closed
    }

    /// The question to show the user now when a plugin asked for a package
    /// change that needs their yes (once; `None` when nothing is new).
    pub fn take_package_prompt(&mut self) -> Option<String> {
        self.packages.take_prompt()
    }

    /// Feeds a key to that question. See [`PackageBridge::prompt_key`].
    pub fn package_key(&mut self, key: KeyPress) -> Option<String> {
        self.packages.prompt_key(key)
    }

    /// Whether any plugin is registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.declared.is_empty()
    }

    /// Stops the plugins. Call when Ruvi quits.
    pub fn shutdown(&mut self) {
        self.host.shutdown();
    }

    /// Filetypes plugins start on (for tests and docs).
    #[must_use]
    pub fn filetypes(&self) -> BTreeSet<&str> {
        self.declared
            .values()
            .flat_map(|d| d.filetypes.iter().map(String::as_str))
            .collect()
    }
}

#[cfg(all(test, unix))]
mod home_e2e_tests;
#[cfg(all(test, unix))]
mod integration_tests;
#[cfg(all(test, unix))]
mod packages_tests;
#[cfg(all(test, unix))]
mod plugin_ui_tests;
#[cfg(test)]
mod tests;
#[cfg(all(test, unix))]
mod views_tests;
